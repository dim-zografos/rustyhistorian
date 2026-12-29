// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{env, fs, path::PathBuf, time::Instant};

use arrow_array::{RecordBatch, TimestampNanosecondArray};
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    basic::{Compression, Encoding, ZstdLevel},
    file::{properties::WriterProperties, statistics::Statistics},
    schema::types::ColumnPath,
};
use serde::Serialize;
use serde_json::json;

struct Layout {
    name: &'static str,
    codec: Compression,
    row_group_rows: Option<usize>,
    delta_time: bool,
    dictionary: bool,
}

#[derive(Default, Serialize)]
struct Measurements {
    bytes: usize,
    row_groups: usize,
    point_candidate_rows: u64,
    encode_ms: f64,
    decode_ms: f64,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let Some(state) = args.next().filter(|_| args.next().is_none()) else {
        return Err("Usage: archive-layout <synthetic-state>".into());
    };
    let segments = PathBuf::from(state).join("segments");
    let mut files = fs::read_dir(segments)?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter_map(|entry| {
            entry.file_type().ok().filter(|kind| kind.is_file())?;
            let path = entry.path();
            (path.extension().is_some_and(|ext| ext == "parquet")).then_some(path)
        })
        .collect::<Vec<_>>();
    files.sort_unstable();
    if files.is_empty() {
        return Err("No archived segments in the synthetic state".into());
    }

    let baseline = Layout {
        name: "production",
        codec: Compression::ZSTD(ZstdLevel::default()),
        row_group_rows: None,
        delta_time: false,
        dictionary: true,
    };
    let cases = [
        Layout {
            name: "uncompressed",
            codec: Compression::UNCOMPRESSED,
            ..baseline
        },
        Layout {
            name: "zstd-1",
            codec: Compression::ZSTD(ZstdLevel::try_new(1)?),
            ..baseline
        },
        Layout {
            name: "zstd-6",
            codec: Compression::ZSTD(ZstdLevel::try_new(6)?),
            ..baseline
        },
        Layout {
            name: "no-dictionary",
            dictionary: false,
            ..baseline
        },
        Layout {
            name: "delta-time",
            delta_time: true,
            ..baseline
        },
        Layout {
            name: "row-group-128",
            row_group_rows: Some(128),
            ..baseline
        },
        Layout {
            name: "row-group-512",
            row_group_rows: Some(512),
            ..baseline
        },
        baseline,
    ];
    let mut totals: Vec<_> = (0..cases.len()).map(|_| Measurements::default()).collect();
    let sampled = files.len().min(32);
    let mut archive_bytes = 0;
    let mut arrow_bytes = 0;
    let mut rows = 0;
    for index in 0..sampled {
        let path = &files[index * files.len() / sampled];
        archive_bytes += fs::metadata(path)?.len();
        let mut reader = ParquetRecordBatchReaderBuilder::try_new(fs::File::open(path)?)?
            .with_batch_size(4096)
            .build()?;
        let batch = reader.next().transpose()?.ok_or("Archive is empty")?;
        assert!(
            reader.next().is_none(),
            "This probe expects bounded RustyHistorian segments"
        );
        arrow_bytes += batch.get_array_memory_size();
        rows += batch.num_rows();
        for (case, summary) in cases.iter().zip(&mut totals) {
            measure(case, &batch, summary)?;
        }
    }
    let results: Vec<_> = cases.iter().zip(totals).map(|(layout, measurements)| {
        json!({
            "layout": layout.name, "codec": format!("{:?}", layout.codec),
            "row_group_rows": layout.row_group_rows, "delta_time": layout.delta_time,
            "dictionary": layout.dictionary, "bytes_per_row": measurements.bytes as f64 / rows as f64,
            "measurements": measurements,
        })
    }).collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "available_files": files.len(), "samples": sampled, "rows": rows,
            "archive_file_bytes": archive_bytes, "logical_arrow_buffer_bytes": arrow_bytes,
            "results": results,
        }))?
    );
    Ok(())
}

fn measure(
    layout: &Layout,
    expected: &RecordBatch,
    summary: &mut Measurements,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut properties = WriterProperties::builder()
        .set_dictionary_enabled(layout.dictionary)
        .set_compression(layout.codec);
    if let Some(size) = layout.row_group_rows {
        properties = properties.set_max_row_group_row_count(Some(size));
    }
    if layout.delta_time {
        let event_ns = ColumnPath::from("event_ns");
        properties = properties
            .set_column_dictionary_enabled(event_ns.clone(), false)
            .set_column_encoding(event_ns, Encoding::DELTA_BINARY_PACKED);
    }
    let mut output = tempfile::tempfile()?;
    let encode = Instant::now();
    let mut writer =
        ArrowWriter::try_new(&mut output, expected.schema(), Some(properties.build()))?;
    writer.write(expected)?;
    writer.close()?;
    summary.encode_ms += encode.elapsed().as_secs_f64() * 1000.0;
    summary.bytes += usize::try_from(output.metadata()?.len())?;

    let time_column = expected.schema().index_of("event_ns")?;
    let time = expected
        .column(time_column)
        .as_any()
        .downcast_ref::<TimestampNanosecondArray>()
        .ok_or("Wrong timestamp column type")?
        .value(expected.num_rows() / 2);
    let decode = Instant::now();
    let reader = ParquetRecordBatchReaderBuilder::try_new(output)?;
    for group in reader.metadata().row_groups() {
        summary.row_groups += 1;
        if let Some(Statistics::Int64(stats)) = group.column(time_column).statistics()
            && let (Some(minimum), Some(maximum)) = (stats.min_opt(), stats.max_opt())
            && (time < *minimum || time > *maximum)
        {
            continue;
        }
        summary.point_candidate_rows += group.num_rows() as u64;
    }
    let mut offset = 0;
    for decoded in reader.with_batch_size(4096).build()? {
        let decoded = decoded?;
        assert_eq!(decoded, expected.slice(offset, decoded.num_rows()));
        offset += decoded.num_rows();
    }
    assert_eq!(offset, expected.num_rows());
    summary.decode_ms += decode.elapsed().as_secs_f64() * 1000.0;
    Ok(())
}
