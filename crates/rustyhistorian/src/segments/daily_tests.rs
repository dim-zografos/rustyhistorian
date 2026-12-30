// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{
    Batch, Engine, Limits, NewEvent, Quality, QualityClass, SourceId, SourceTime, TagDefinition,
    TagId, TimeRange, Value, ValueKind,
};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use std::fs::File;
fn batch(start: i64, n: i64) -> Batch {
    Batch {
        source: SourceId(1),
        epoch: 1,
        events: (start..start + n)
            .map(|time| NewEvent {
                tag: TagId(1),
                event_id: format!("reading-{time}"),
                event_time: SourceTime {
                    unix_nanos: time,
                    precision: 9,
                    offset_minutes: None,
                },
                value: Some(Value::Unsigned(time as u64)),
                quality: Quality {
                    class: QualityClass::Good,
                    original: None,
                },
            })
            .collect(),
    }
}
#[test]
fn daily_consolidation_streams_past_batch_limit_and_preserves_cuts() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("store");
    let relative = "archive/1970/01/1970-01-01-unsigned.parquet";
    let path = state.join(relative);
    let mut e = Engine::initialize(&state, Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Unsigned,
    })
    .unwrap();
    for start in [1, 4097, 8193] {
        e.ingest(batch(start, 4096)).unwrap();
        e.flush().unwrap();
    }
    let cut = TimeRange {
        start_ns: 0,
        end_ns: Some(3),
    };
    let pinned = e.raw_snapshot(TagId(1), cut, 3).unwrap();
    assert_eq!(e.compact_segments().unwrap().unwrap().rows, 12288);
    assert_eq!(e.storage_status().unwrap().active_segments, 1);
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(&path).unwrap()).unwrap();
    assert!(reader.metadata().num_row_groups() > 1);
    drop(reader);
    let backup = lab.path().join("snapshot");
    let plan = e.capture_backup(&backup).unwrap();
    e.ingest(batch(0, 1)).unwrap();
    e.flush().unwrap();
    assert_eq!(e.compact_segments().unwrap().unwrap().rows, 12289);
    assert_eq!(pinned.execute().unwrap().len(), 2);
    plan.complete().unwrap();
    let restored = lab.path().join("restore");
    Engine::restore(&backup, &restored, Limits::default()).unwrap();
    assert!(restored.join(relative).is_file());
    assert_eq!(
        Engine::open(&restored, Limits::default())
            .unwrap()
            .raw(TagId(1), cut, 3)
            .unwrap()
            .len(),
        2
    );
    drop(e);
    let mut e = Engine::open(&state, Limits::default()).unwrap();
    assert!(e.ingest(batch(12000, 1)).unwrap()[0].replayed);
    assert_eq!(e.raw(TagId(1), cut, 3).unwrap().len(), 3);
    e.advance_retention(5000).unwrap();
    assert_eq!(e.pending_expiration().unwrap(), 5000);
    assert_eq!(e.reclaim_expired().unwrap().expired_rows, 5000);
    assert_eq!(e.pending_expiration().unwrap(), 0);
    assert!(e.ingest(batch(12000, 1)).unwrap()[0].replayed);
    e.advance_retention(13000).unwrap();
    assert_eq!(e.reclaim_background().unwrap().expired_rows, 7289);
    assert!(!path.exists());
}

#[test]
fn daily_point_checks_skip_unrelated_bytes_and_refuse_selected_corruption() {
    use std::io::{Seek, SeekFrom, Write};
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::initialize(dir.path(), Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Unsigned,
    })
    .unwrap();
    for start in [1, 4097, 8193] {
        e.ingest(batch(start, 4096)).unwrap();
        e.flush().unwrap();
    }
    let plan = e.plan_consolidation().unwrap().unwrap();
    e.ingest(batch(15000, 1)).unwrap();
    let prepared = plan.prepare().unwrap();
    e.ingest(batch(16000, 1)).unwrap();
    e.publish_consolidation(prepared).unwrap();
    let path = dir
        .path()
        .join("archive/1970/01/1970-01-01-unsigned.parquet");
    let mut file = File::options().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(4)).unwrap();
    file.write_all(&[0xAA, 0xBB, 0xCC]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert!(e.ingest(batch(11000, 1)).unwrap()[0].replayed);
    assert!(matches!(
        e.ingest(batch(1, 1)),
        Err(crate::Error::Integrity(
            "daily Parquet range checksum differs"
        ))
    ));
    drop(e);
    assert!(matches!(
        Engine::open(dir.path(), Limits::default()),
        Err(crate::Error::Integrity(_))
    ));
}

#[test]
fn daily_calendar_separates_types_and_utc_days() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::initialize(dir.path(), Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    let mut mixed = batch(0, 5);
    for (row, v) in mixed.events.iter_mut().zip([
        Value::Float(-0.0),
        Value::Signed(i64::MIN),
        Value::Unsigned(u64::MAX),
        Value::Boolean(true),
        Value::Text("Ω".into()),
    ]) {
        row.tag = TagId(row.event_time.unix_nanos + 1);
        row.event_time.unix_nanos = -1;
        e.register_tag(TagDefinition {
            id: row.tag,
            source: SourceId(1),
            kind: v.kind(),
        })
        .unwrap();
        row.value = Some(v);
    }
    e.ingest(mixed.clone()).unwrap();
    e.flush().unwrap();
    for _ in 0..5 {
        assert!(e.compact_segments().unwrap().is_some());
    }
    assert!(e.compact_segments().unwrap().is_none());
    for name in ["float", "signed", "unsigned", "boolean", "text"] {
        assert!(
            dir.path()
                .join(format!("archive/1969/12/1969-12-31-{name}.parquet"))
                .is_file()
        );
    }
    assert!(!dir.path().join("archive/1970").exists());
    assert!(e.ingest(mixed).unwrap().iter().all(|r| r.replayed));
}
