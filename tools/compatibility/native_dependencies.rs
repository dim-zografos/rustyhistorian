// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{error::Error, fs::File, io, sync::Arc};

use arrow::array::{ArrayRef, Int64Array, RecordBatch, TimestampNanosecondArray};
use datafusion::prelude::{ParquetReadOptions, SessionContext};
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    basic::Compression,
    file::properties::WriterProperties,
};

#[tokio::test]
async fn arrow_parquet_and_datafusion_agree_for_enabled_codecs() -> Result<(), Box<dyn Error>> {
    let temp_dir = tempfile::Builder::new()
        .prefix("historian compatibility ")
        .tempdir()?;
    let timestamp = 1_767_225_600_000_000_001_i64;
    let samples = RecordBatch::try_from_iter(vec![
        (
            "recorded_at",
            Arc::new(
                TimestampNanosecondArray::from(vec![
                    timestamp,
                    timestamp + 1,
                    timestamp + 2,
                    timestamp + 3,
                ])
                .with_timezone("UTC"),
            ) as ArrayRef,
        ),
        (
            "value",
            Arc::new(Int64Array::from(vec![Some(-2), None, Some(7), Some(11)])) as ArrayRef,
        ),
    ])?;

    let codecs = [
        ("snappy", Compression::SNAPPY),
        ("zstd", Compression::ZSTD(Default::default())),
        ("lz4", Compression::LZ4_RAW),
        ("gzip", Compression::GZIP(Default::default())),
        ("brotli", Compression::BROTLI(Default::default())),
    ];
    for (name, codec) in codecs {
        let path = temp_dir.path().join(format!("{name}.parquet"));
        let properties = WriterProperties::builder().set_compression(codec).build();
        let mut writer =
            ArrowWriter::try_new(File::create(&path)?, samples.schema(), Some(properties))?;
        writer.write(&samples)?;
        writer.close()?;

        let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(&path)?)?;
        assert_eq!(
            reader.metadata().row_group(0).column(1).compression(),
            codec,
            "{name}"
        );
        let read_back = reader.build()?.collect::<Result<Vec<_>, _>>()?;
        assert_eq!(
            read_back.as_slice(),
            std::slice::from_ref(&samples),
            "{name}"
        );

        let session = SessionContext::new();
        let path_str = path
            .to_str()
            .ok_or_else(|| io::Error::other("probe path is not UTF-8"))?;
        session
            .register_parquet("samples", path_str, ParquetReadOptions::default())
            .await?;
        let result = session
            .sql("SELECT COUNT(*) AS sample_count, COUNT(value) AS valid_count, SUM(value) AS total FROM samples")
            .await?
            .collect()
            .await?;
        assert_eq!(result.len(), 1, "{name}");
        let expected = RecordBatch::try_from_iter(vec![
            (
                "sample_count",
                Arc::new(Int64Array::from(vec![4])) as ArrayRef,
            ),
            (
                "valid_count",
                Arc::new(Int64Array::from(vec![3])) as ArrayRef,
            ),
            ("total", Arc::new(Int64Array::from(vec![16])) as ArrayRef),
        ])?;
        assert_eq!(result[0].columns(), expected.columns(), "{name}");
    }
    Ok(())
}
