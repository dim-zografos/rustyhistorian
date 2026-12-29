// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::Path,
};

use arrow_array::{Array, Float64Array, StringArray, TimestampNanosecondArray};
use parquet::{
    arrow::arrow_reader::ParquetRecordBatchReaderBuilder,
    basic::{Compression, Encoding},
};
use rustyhistorian::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, SourceId, SourceTime,
    TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const SOURCE: SourceId = SourceId(1);
const ANALOG: TagId = TagId(1);
const TEXT: TagId = TagId(2);
const ALL_TIME: TimeRange = TimeRange {
    start_ns: i64::MIN,
    end_ns: None,
};

fn fixture(root: &Path) -> Engine {
    let mut engine = Engine::initialize(root, Limits::default()).unwrap();
    engine.register_source(SOURCE, 1).unwrap();
    for (id, kind) in [(ANALOG, ValueKind::Float), (TEXT, ValueKind::Text)] {
        engine
            .register_tag(TagDefinition {
                id,
                source: SOURCE,
                kind,
            })
            .unwrap();
    }
    let input = [
        (ANALOG, 1, Some(Value::Float(-0.0))),
        (ANALOG, -1, Some(Value::Float(10.0))),
        (TEXT, -2, Some(Value::Text("alarm λ".into()))),
        (ANALOG, 1, None),
    ];
    engine
        .import_original(Batch {
            source: SOURCE,
            epoch: 1,
            events: input
                .into_iter()
                .enumerate()
                .map(|(index, (tag, time, value))| NewEvent {
                    tag,
                    event_id: format!("input-{index}"),
                    event_time: SourceTime {
                        unix_nanos: time,
                        precision: 9,
                        offset_minutes: None,
                    },
                    quality: Quality {
                        class: if value.is_some() {
                            QualityClass::Good
                        } else {
                            QualityClass::Bad
                        },
                        original: None,
                    },
                    value,
                })
                .collect(),
        })
        .unwrap();
    engine
}

#[test]
fn publishes_a_complete_commit_to_typed_lossless_parquet_and_reopens() {
    let temp = tempfile::tempdir().unwrap();
    let mut engine = fixture(temp.path());
    let before = engine.raw(ANALOG, ALL_TIME, 10).unwrap();
    let flush = engine.flush().unwrap();
    assert_eq!(flush.persisted_sequence, 1);
    assert_eq!(flush.rows, 4);
    assert_eq!(flush.segments, 3);
    assert_eq!(engine.flush().unwrap().rows, 0);

    let files = fs::read_dir(temp.path().join("catalogue/segments")).unwrap();
    let mut values = Vec::new();
    let mut text = None;
    for file in files {
        let reader =
            ParquetRecordBatchReaderBuilder::try_new(fs::File::open(file.unwrap().path()).unwrap())
                .unwrap();
        assert!(matches!(
            reader.metadata().row_group(0).column(0).compression(),
            Compression::ZSTD(_)
        ));
        let timestamp = reader
            .metadata()
            .file_metadata()
            .schema_descr()
            .columns()
            .iter()
            .position(|column| column.name() == "event_ns")
            .unwrap();
        assert!(
            reader
                .metadata()
                .row_group(0)
                .column(timestamp)
                .encodings()
                .any(|encoding| encoding == Encoding::DELTA_BINARY_PACKED)
        );
        let group = reader.metadata().row_group(0);
        for (field, encoding) in [
            ("event_id", Encoding::DELTA_BYTE_ARRAY),
            ("sequence", Encoding::DELTA_BINARY_PACKED),
            ("row_index", Encoding::DELTA_BINARY_PACKED),
        ] {
            let index = reader.schema().index_of(field).unwrap();
            assert!(
                group.column(index).encodings().any(|e| e == encoding),
                "{field}"
            );
        }
        let value = reader.schema().index_of("value").unwrap();
        if group.column(value).column_type() == parquet::basic::Type::DOUBLE {
            assert!(
                group
                    .column(value)
                    .encodings()
                    .any(|e| e == Encoding::BYTE_STREAM_SPLIT)
            );
        }
        for batch in reader.build().unwrap() {
            let batch = batch.unwrap();
            let times = batch
                .column_by_name("event_ns")
                .unwrap()
                .as_any()
                .downcast_ref::<TimestampNanosecondArray>()
                .unwrap();
            let data = batch.column_by_name("value").unwrap();
            if let Some(data) = data.as_any().downcast_ref::<Float64Array>() {
                for index in 0..data.len() {
                    values.push((
                        times.value(index),
                        (!data.is_null(index)).then(|| data.value(index).to_bits()),
                    ));
                }
            } else {
                let data = data.as_any().downcast_ref::<StringArray>().unwrap();
                text = Some(data.value(0).to_owned());
            }
        }
    }
    values.sort_unstable();
    assert_eq!(
        values,
        [
            (-1, Some(10.0_f64.to_bits())),
            (1, None),
            (1, Some((-0.0_f64).to_bits()))
        ]
    );
    assert_eq!(text.as_deref(), Some("alarm λ"));
    drop(engine);

    let mut reopened = Engine::open(temp.path(), Limits::default()).unwrap();
    assert_eq!(reopened.raw(ANALOG, ALL_TIME, 10).unwrap(), before);
    assert_eq!(reopened.flush().unwrap().persisted_sequence, 1);
}

#[test]
fn missing_catalogued_segment_fails_open_with_integrity_error() {
    let temp = tempfile::tempdir().unwrap();
    let mut engine = fixture(temp.path());
    engine.flush().unwrap();
    drop(engine);
    let file = fs::read_dir(temp.path().join("catalogue/segments"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    fs::remove_file(file.path()).unwrap();
    assert!(matches!(
        Engine::open(temp.path(), Limits::default()),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn modified_segment_bytes_fail_integrity_even_when_length_is_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let mut engine = fixture(temp.path());
    engine.flush().unwrap();
    drop(engine);
    let path = fs::read_dir(temp.path().join("catalogue/segments"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.write_all(b"X").unwrap();
    drop(file);
    assert!(matches!(
        Engine::open(temp.path(), Limits::default()),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn a_prefix_limit_never_splits_a_commit() {
    let temp = tempfile::tempdir().unwrap();
    let mut engine = fixture(temp.path());
    let receipt = engine
        .ingest(Batch {
            source: SOURCE,
            epoch: 1,
            events: (0..4096)
                .map(|row| NewEvent {
                    tag: ANALOG,
                    event_id: format!("second-{row}"),
                    event_time: SourceTime {
                        unix_nanos: row,
                        precision: 9,
                        offset_minutes: None,
                    },
                    value: Some(Value::Float(1.0)),
                    quality: Quality {
                        class: QualityClass::Good,
                        original: None,
                    },
                })
                .collect(),
        })
        .unwrap();
    assert_eq!(receipt[0].position.sequence, 2);
    assert_eq!(engine.flush().unwrap().rows, 4);
    let second = engine.flush().unwrap();
    assert_eq!(second.persisted_sequence, 2);
    assert_eq!(second.rows, 4096);
    assert_eq!(engine.flush().unwrap().rows, 0);
}

#[test]
fn rejects_obsolete_catalogues_without_migration() {
    for old in 1..=6 {
        let temp = tempfile::tempdir().unwrap();
        drop(fixture(temp.path()));
        let path = temp.path().join("catalogue/forgehistorian.sqlite3");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.pragma_update(None, "user_version", old).unwrap();
        drop(db);
        let before = fs::read(&path).unwrap();
        assert!(
            matches!(Engine::open(temp.path(),Limits::default()),Err(Error::UnsupportedStore(v)) if v==old)
        );
        assert_eq!(before, fs::read(path).unwrap());
    }
}
