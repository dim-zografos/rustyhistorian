// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, fs, path::Path, time::Instant};

use arrow_array::{Float64Array, Int64Array, RecordBatch, TimestampNanosecondArray, UInt32Array};
use datafusion::arrow::compute::{concat_batches, take};
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    basic::{Compression, Encoding, ZstdLevel},
    file::properties::WriterProperties,
    schema::types::ColumnPath,
};
use serde_json::{Value as Json, json};

use super::{ROWS, Result};

fn ordered(rows: &RecordBatch, by_tag: bool) -> Result<RecordBatch> {
    let get64 = |name| {
        rows.column_by_name(name)
            .unwrap()
            .as_any()
            .downcast_ref::<Int64Array>()
            .unwrap()
    };
    let tag = get64("tag_id");
    let sequence = get64("sequence");
    let time = rows
        .column_by_name("event_ns")
        .unwrap()
        .as_any()
        .downcast_ref::<TimestampNanosecondArray>()
        .unwrap();
    let row = rows
        .column_by_name("row_index")
        .unwrap()
        .as_any()
        .downcast_ref::<UInt32Array>()
        .unwrap();
    let mut ids = (0..rows.num_rows()).collect::<Vec<_>>();
    ids.sort_unstable_by_key(|&i| {
        let prefix = if by_tag {
            (tag.value(i), time.value(i))
        } else {
            (0, 0)
        };
        (prefix, sequence.value(i), row.value(i))
    });
    let order = UInt32Array::from_iter_values(ids.iter().map(|&i| i as u32));
    let arrays = rows
        .columns()
        .iter()
        .map(|col| take(col.as_ref(), &order, None))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(RecordBatch::try_new(rows.schema(), arrays)?)
}

fn properties(name: &str) -> Result<WriterProperties> {
    let compression = match name {
        "uncompressed" => Compression::UNCOMPRESSED,
        "zstd6" | "denseZstd6" => Compression::ZSTD(ZstdLevel::try_new(6)?),
        _ => Compression::ZSTD(Default::default()),
    };
    let mut builder = WriterProperties::builder().set_compression(compression);
    if name != "dictionaryTime" {
        let column = ColumnPath::from("event_ns");
        builder = builder
            .set_column_dictionary_enabled(column.clone(), false)
            .set_column_encoding(column, Encoding::DELTA_BINARY_PACKED);
    }
    if name == "noDictionary" {
        builder = builder.set_dictionary_enabled(false);
    }
    if name == "plainQuality" {
        for field in [
            "quality",
            "status_code",
            "status_scheme",
            "mapping_revision",
        ] {
            builder = builder.set_column_dictionary_enabled(field.into(), false);
        }
    }
    if name == "smallGroups" {
        builder = builder.set_max_row_group_row_count(Some(512));
    }
    if name == "plainId" {
        builder = builder.set_column_dictionary_enabled("event_id".into(), false);
    }
    if matches!(
        name,
        "deltaId" | "packed" | "split" | "dense" | "denseZstd6"
    ) {
        builder = builder
            .set_column_dictionary_enabled("event_id".into(), false)
            .set_column_encoding("event_id".into(), Encoding::DELTA_BYTE_ARRAY);
    }
    if matches!(
        name,
        "positions" | "packed" | "split" | "dense" | "denseZstd6"
    ) {
        for field in ["sequence", "row_index"] {
            builder = builder
                .set_column_dictionary_enabled(field.into(), false)
                .set_column_encoding(field.into(), Encoding::DELTA_BINARY_PACKED);
        }
    }
    if name == "split" {
        builder = builder
            .set_column_dictionary_enabled("value".into(), false)
            .set_column_encoding("value".into(), Encoding::BYTE_STREAM_SPLIT);
    }
    Ok(builder.build())
}

fn measure(name: &str, data: &RecordBatch, file_rows: usize) -> Result<Json> {
    let mut bytes = 0;
    let mut groups = 0;
    let mut encode_us = 0;
    let mut decode_us = 0;
    let mut columns = BTreeMap::<String, i64>::new();
    let mut quality_encodings = Vec::new();
    for start in (0..ROWS).step_by(file_rows) {
        let rows = data.slice(start, file_rows);
        let mut file = tempfile::tempfile()?;
        let options = properties(name)?;
        let clock = Instant::now();
        let mut writer = ArrowWriter::try_new(&mut file, rows.schema(), Some(options))?;
        writer.write(&rows)?;
        writer.close()?;
        encode_us += clock.elapsed().as_micros() as u64;
        bytes += file.metadata()?.len();
        let clock = Instant::now();
        let reader = ParquetRecordBatchReaderBuilder::try_new(file)?;
        for group in reader.metadata().row_groups() {
            groups += 1;
            for column in group.columns() {
                let key = column.column_path().string();
                if key == "quality" && quality_encodings.is_empty() {
                    quality_encodings = column.encodings().map(|e| format!("{e:?}")).collect();
                }
                *columns.entry(key).or_default() += column.compressed_size();
            }
        }
        let mut offset = 0;
        for batch in reader.with_batch_size(4096).build()? {
            let actual = batch?;
            let expected = rows.slice(offset, actual.num_rows());
            assert_eq!(actual, expected);
            for (a, b) in doubles(&actual).iter().zip(doubles(&expected)) {
                assert_eq!(a.to_bits(), b.to_bits());
            }
            offset += actual.num_rows();
        }
        assert_eq!(offset, rows.num_rows());
        decode_us += clock.elapsed().as_micros() as u64;
    }
    Ok(json!({
        "name": name, "fileRows": file_rows, "groups": groups, "bytes": bytes,
        "bytesPerRow": bytes as f64 / ROWS as f64,
        "framingAndIndexes": bytes as i64 - columns.values().sum::<i64>(),
        "columns": columns, "qualityEncodings": quality_encodings,
        "encodeUs": encode_us, "decodeAndVerifyUs": decode_us
    }))
}

fn doubles(batch: &RecordBatch) -> &[f64] {
    batch
        .column_by_name("value")
        .unwrap()
        .as_any()
        .downcast_ref::<Float64Array>()
        .unwrap()
        .values()
}

pub(super) fn compare(dir: &Path) -> Result<Vec<Json>> {
    let mut batches = Vec::new();
    for entry in fs::read_dir(dir)? {
        let reader = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(entry?.path())?)?;
        for batch in reader.with_batch_size(4096).build()? {
            batches.push(batch?);
        }
    }
    let inputs = concat_batches(&batches[0].schema(), &batches)?;
    assert_eq!(inputs.num_rows(), ROWS);
    let clustered = ordered(&inputs, true)?;
    let commit = ordered(&inputs, false)?;
    let mut reports = Vec::new();
    for name in [
        "baseline",
        "dictionaryTime",
        "plainId",
        "deltaId",
        "positions",
        "packed",
        "split",
        "noDictionary",
        "plainQuality",
        "uncompressed",
        "zstd6",
        "smallGroups",
        "shortFiles",
        "byCommit",
        "dense",
        "denseZstd6",
    ] {
        let size = match name {
            "shortFiles" => 512,
            "dense" | "denseZstd6" => ROWS,
            _ => 4096,
        };
        // Sort within a file's commit prefix only. Do not mix the boundaries
        // of a 512-row and a 4,096-row file when measuring a single variable.
        let rows = if name == "byCommit" {
            commit.clone()
        } else if size == ROWS {
            clustered.clone()
        } else {
            let parts = (0..ROWS)
                .step_by(size)
                .map(|i| ordered(&commit.slice(i, size), true))
                .collect::<Result<Vec<_>>>()?;
            concat_batches(&inputs.schema(), &parts)?
        };
        reports.push(measure(name, &rows, size)?);
    }
    Ok(reports)
}
