// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use rustyhistorian::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, Receipt, SourceId, SourceStatus,
    SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const SOURCE: SourceId = SourceId(1);
const TAG: TagId = TagId(2);
const ALL: TimeRange = TimeRange {
    start_ns: 0,
    end_ns: Some(20),
};
const RETAINED: TimeRange = TimeRange {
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

fn sample(id: &str, time: i64, reading: Option<u64>) -> NewEvent {
    NewEvent {
        tag: TAG,
        event_id: id.into(),
        event_time: SourceTime {
            unix_nanos: time,
            precision: 9,
            offset_minutes: Some(-60),
        },
        value: reading.map(Value::Unsigned),
        quality: Quality {
            class: if reading.is_some() {
                QualityClass::Good
            } else {
                QualityClass::Bad
            },
            original: Some(SourceStatus {
                scheme: "fixture".into(),
                code: 123,
                mapping_revision: 2,
            }),
        },
    }
}

fn ingest(engine: &mut Engine, events: Vec<NewEvent>) -> Result<Vec<Receipt>, Error> {
    engine.import_original(Batch {
        source: SOURCE,
        epoch: 1,
        events,
    })
}

#[test]
fn background_expiry_handles_three_full_checkpoints_while_a_reader_pins_old_files() {
    let lab = tempfile::tempdir().unwrap();
    let mut engine = setup(lab.path());
    let group = rustyhistorian::MAX_BATCH_ROWS as i64;
    for start in [0, group, group * 2, group * 3] {
        let rows = (start..start + group)
            .map(|n| sample(&format!("row-{n}"), n, Some(n as u64)))
            .collect();
        ingest(&mut engine, rows).unwrap();
        engine.flush().unwrap();
    }
    let cut = engine.raw_snapshot(TAG, ALL, 20).unwrap();
    let fence = 4 * group;
    ingest(&mut engine, vec![sample("kept", fence, Some(99))]).unwrap();
    engine.flush().unwrap();
    engine.advance_retention(fence).unwrap();
    let report = engine.reclaim_background().unwrap();
    assert_eq!(report.expired_rows, 3 * group as usize);
    assert_eq!(report.retired_segments, 3);
    assert_eq!(engine.pending_expiration().unwrap(), group);
    assert_eq!(engine.collect_retired().unwrap(), 0);
    assert_eq!(cut.execute().unwrap().len(), 20);
    assert_eq!(engine.collect_retired().unwrap(), 3);
    drop(engine);
    let mut engine = Engine::open(lab.path(), Limits::default()).unwrap();
    assert_eq!(
        engine.reclaim_background().unwrap().expired_rows,
        group as usize
    );
    assert_eq!(engine.pending_expiration().unwrap(), 0);
    assert!(ingest(&mut engine, vec![sample("kept", fence, Some(99))]).unwrap()[0].replayed);
}

#[test]
fn retention_reclaims_a_complete_segment_before_rewriting_an_overlap() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let overlap = sample("overlap-kept", 8, Some(11));
    ingest(
        &mut engine,
        vec![sample("overlap-expired", 0, Some(8)), overlap.clone()],
    )
    .unwrap();
    engine.flush().unwrap();
    let fully_expired = sample("wholly-expired", 2, Some(2));
    let _receipt = ingest(
        &mut engine,
        vec![fully_expired.clone(), sample("also-expired", 3, Some(3))],
    )
    .unwrap()
    .remove(0);
    engine.flush().unwrap();
    engine.advance_retention(4).unwrap();
    assert_eq!(engine.pending_expiration().unwrap(), 3);
    let first = engine.reclaim_expired().unwrap();
    assert_eq!((first.retired_segments, first.expired_rows), (1, 2));
    assert_eq!(engine.pending_expiration().unwrap(), 1);
    assert!(matches!(
        ingest(&mut engine, vec![fully_expired]),
        Err(Error::OutsideRetention(4))
    ));
    assert_eq!(
        engine.raw(TAG, RETAINED, 10).unwrap().remove(0).event,
        overlap
    );
}

#[test]
fn retention_rewrites_only_expired_history_and_rejects_stale_retries() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let old = sample("old-archive", 1, Some(u64::MAX));
    let retained = sample("retention-edge", 4, None);
    let _original = ingest(&mut engine, vec![old.clone(), retained.clone()])
        .unwrap()
        .remove(0);
    engine.flush().unwrap();
    let recent = sample("old-tail", 2, Some(99));
    ingest(&mut engine, vec![recent.clone()]).unwrap();
    let pinned = engine.raw_snapshot(TAG, ALL, 10).unwrap();
    let page = engine.raw_page(TAG, ALL, 1, None).unwrap();

    assert_eq!(engine.advance_retention(4).unwrap(), 4);
    assert_eq!(engine.advance_retention(3).unwrap(), 4);
    assert_eq!(engine.pending_expiration().unwrap(), 2);
    assert!(matches!(
        engine.raw(TAG, ALL, 10),
        Err(Error::OutsideRetention(4))
    ));
    assert!(matches!(
        engine.raw_page(TAG, ALL, 1, page.next),
        Err(Error::OutsideRetention(4))
    ));
    assert!(engine.event(SOURCE, 1, "old-archive").unwrap().is_none());
    let new = sample("newer", 5, Some(5));
    let too_old = sample("new-but-expired", 3, Some(6));
    assert!(matches!(
        ingest(&mut engine, vec![new.clone(), too_old]),
        Err(Error::OutsideRetention(4))
    ));
    assert!(engine.event(SOURCE, 1, "newer").unwrap().is_none());

    let archived_expiration = engine.reclaim_expired().unwrap();
    assert_eq!(
        (
            archived_expiration.expired_rows,
            archived_expiration.retired_segments
        ),
        (1, 1)
    );
    engine.flush().unwrap();
    let recent_expiration = engine.reclaim_expired().unwrap();
    assert_eq!(
        (
            recent_expiration.expired_rows,
            recent_expiration.retired_segments
        ),
        (1, 1)
    );
    assert_eq!(engine.reclaim_expired().unwrap().expired_rows, 0);
    assert_eq!(engine.pending_expiration().unwrap(), 0);
    assert_eq!(engine.collect_retired().unwrap(), 0);
    assert_eq!(
        pinned
            .execute()
            .unwrap()
            .into_iter()
            .map(|row| row.event)
            .collect::<Vec<_>>(),
        [old.clone(), recent, retained.clone()],
    );
    assert_eq!(engine.collect_retired().unwrap(), 2);
    assert_eq!(engine.raw(TAG, RETAINED, 10).unwrap()[0].event, retained);
    drop(engine);

    let mut engine = Engine::open(directory.path(), Limits::default()).unwrap();
    assert!(matches!(
        ingest(&mut engine, vec![old]),
        Err(Error::OutsideRetention(4))
    ));
    let accepted = ingest(&mut engine, vec![new.clone()]).unwrap().remove(0);
    assert_eq!(accepted.position.sequence, 3);
    engine.flush().unwrap();
    let history = engine.raw(TAG, RETAINED, 10).unwrap();
    assert_eq!(
        history.into_iter().map(|row| row.event).collect::<Vec<_>>(),
        [retained, new]
    );
}

#[test]
fn compaction_preserves_tied_observations_and_pinned_file_generations() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let first = sample("first-tie", 5, Some(u64::MAX));
    ingest(&mut engine, vec![first.clone()]).unwrap();
    engine.flush().unwrap();
    let second = sample("second-tie", 5, None);
    ingest(&mut engine, vec![second.clone()]).unwrap();
    engine.flush().unwrap();
    let pinned = engine.raw_snapshot(TAG, ALL, 10).unwrap();
    let late = sample("late", 2, Some(7));
    ingest(&mut engine, vec![late.clone()]).unwrap();

    let compacted = engine.compact_segments().unwrap().unwrap();
    assert_eq!((compacted.rows, compacted.retired_segments), (2, 2));
    assert_eq!(engine.collect_retired().unwrap(), 0);
    let before = pinned.execute().unwrap();
    assert_eq!(before[0].event, first);
    assert_eq!(before[1].event, second);
    assert_eq!(engine.collect_retired().unwrap(), 2);
    let current = engine.raw(TAG, ALL, 10).unwrap();
    assert_eq!(current[0].event, late);
    assert_eq!(&current[1..], before);
    drop(engine);
    let reopened = Engine::open(directory.path(), Limits::default()).unwrap();
    assert_eq!(reopened.raw(TAG, ALL, 10).unwrap(), current);
}
