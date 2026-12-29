// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{fs, path::Path};

use rustyhistorian::{
    Batch, Engine, Limits, NewEvent, Quality, QualityClass, Receipt, SourceId, SourceStatus,
    SourceTime, TagDefinition, TagId, TagMetadata, TimeRange, Value, ValueKind,
};

const SOURCE: SourceId = SourceId(3);
const TAG: TagId = TagId(9);
const RANGE: TimeRange = TimeRange {
    start_ns: 4,
    end_ns: Some(20),
};

fn setup(root: &Path) -> Engine {
    let mut engine = Engine::initialize(root, Limits::default()).unwrap();
    engine.register_source(SOURCE, 1).unwrap();
    engine
        .register_tag(TagDefinition {
            id: TAG,
            source: SOURCE,
            kind: ValueKind::Unsigned,
        })
        .unwrap();
    engine
}

fn observation(id: &str, time: i64, value: Option<u64>) -> Batch {
    Batch {
        source: SOURCE,
        epoch: 1,
        events: vec![NewEvent {
            tag: TAG,
            event_id: id.into(),
            event_time: SourceTime {
                unix_nanos: time,
                precision: 9,
                offset_minutes: Some(-90),
            },
            value: value.map(Value::Unsigned),
            quality: Quality {
                class: if value.is_some() {
                    QualityClass::Good
                } else {
                    QualityClass::Uncertain
                },
                original: Some(SourceStatus {
                    scheme: "fixture".into(),
                    code: 4_000_000_000,
                    mapping_revision: 3,
                }),
            },
        }],
    }
}

fn take_receipt(engine: &mut Engine, batch: Batch) -> Receipt {
    engine.ingest(batch).unwrap().remove(0)
}

#[test]
fn live_backup_restores_one_cut_with_metadata_history_and_receipts() {
    let lab = tempfile::tempdir().unwrap();
    let source = lab.path().join("source");
    let backup = lab.path().join("backup");
    let restored = lab.path().join("restored");
    let mut engine = setup(&source);
    let expired = observation("old", 2, Some(99));
    let expired_receipt = take_receipt(&mut engine, expired.clone());
    take_receipt(&mut engine, observation("archived", 4, Some(u64::MAX)));
    engine.flush().unwrap();
    engine.advance_retention(4).unwrap();
    engine.reclaim_expired().unwrap();
    engine.collect_retired().unwrap();
    let tag = engine
        .update_tag(
            TAG,
            1,
            TagMetadata {
                name: "motor/rpm".into(),
                description: Some("Shaft speed".into()),
                engineering_unit: Some("rpm".into()),
            },
        )
        .unwrap();
    let recent = observation("recent", 6, None);
    let recent_receipt = take_receipt(&mut engine, recent.clone());
    let history = engine.raw(TAG, RANGE, 10).unwrap();

    let plan = engine.capture_backup(&backup).unwrap();
    assert!(Engine::restore(&backup, &restored, Limits::default()).is_err());
    assert!(!restored.exists());
    engine.flush().unwrap();
    take_receipt(&mut engine, observation("after-cut", 7, Some(7)));
    engine.advance_retention(5).unwrap();
    engine.reclaim_expired().unwrap();
    assert_eq!(engine.collect_retired().unwrap(), 0);

    let report = plan.complete().unwrap();
    assert_eq!(
        report.storage.committed_sequence,
        recent_receipt.position.sequence
    );
    assert_eq!(report.storage.archived_sequence, 2);
    assert_eq!(engine.collect_retired().unwrap(), 1);
    assert_eq!(
        Engine::restore(&backup, &restored, Limits::default()).unwrap(),
        report
    );
    assert!(Engine::restore(&backup, &restored, Limits::default()).is_err());
    let mut copy = Engine::open(&restored, Limits::default()).unwrap();
    assert_eq!(copy.raw(TAG, RANGE, 10).unwrap(), history);
    assert_eq!(copy.tag(TAG, None).unwrap(), tag);
    assert_eq!(copy.tag(TAG, Some(1)).unwrap().metadata.name, "tag-9");
    assert!(copy.event(SOURCE, 1, "after-cut").unwrap().is_none());
    assert_eq!(expired_receipt.event_id, expired.events[0].event_id);
    assert!(matches!(
        copy.ingest(expired),
        Err(rustyhistorian::Error::OutsideRetention(4))
    ));
    assert_eq!(
        take_receipt(&mut copy, recent),
        Receipt {
            replayed: true,
            ..recent_receipt
        }
    );
}

#[test]
fn restore_rejects_bad_archive_bytes_and_protects_existing_state() {
    let lab = tempfile::tempdir().unwrap();
    let source = lab.path().join("source");
    let backup = lab.path().join("backup");
    let rejected = lab.path().join("rejected");
    let mut engine = setup(&source);
    take_receipt(&mut engine, observation("archived", 4, Some(8)));
    engine.flush().unwrap();
    assert!(engine.capture_backup(&source).is_err());
    engine.capture_backup(&backup).unwrap().complete().unwrap();
    let file = fs::read_dir(backup.join("segments"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut data = fs::read(&file).unwrap();
    data[8] ^= 0x80;
    fs::write(file, data).unwrap();

    assert!(Engine::restore(&backup, &rejected, Limits::default()).is_err());
    assert!(Engine::open(&rejected, Limits::default()).is_err());
    assert!(Engine::initialize(&rejected, Limits::default()).is_err());
    assert_eq!(engine.raw(TAG, RANGE, 10).unwrap().len(), 1);
}
