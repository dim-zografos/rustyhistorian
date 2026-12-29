// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use rustyhistorian::{
    Batch, Correction, Engine, Error, HistoryVersion, Limits, NewEvent, Quality, QualityClass,
    SourceId, SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};
use std::path::Path;

const TAG: TagId = TagId(1);
const ALL: TimeRange = TimeRange {
    start_ns: 0,
    end_ns: None,
};
fn create(root: &Path) -> Engine {
    let mut engine = Engine::initialize(root, Limits::default()).unwrap();
    engine.register_source(SourceId(1), 1).unwrap();
    engine
        .register_tag(TagDefinition {
            id: TAG,
            source: SourceId(1),
            kind: ValueKind::Float,
        })
        .unwrap();
    engine
}
fn point(ns: i64, x: f64, id: &str) -> Batch {
    Batch {
        source: SourceId(1),
        epoch: 1,
        events: vec![NewEvent {
            tag: TAG,
            event_id: id.to_owned(),
            event_time: SourceTime {
                unix_nanos: ns,
                precision: 9,
                offset_minutes: None,
            },
            value: Some(Value::Float(x)),
            quality: Quality {
                class: QualityClass::Good,
                original: None,
            },
        }],
    }
}

#[test]
fn process_identity_survives_restart_archive_compaction_and_expires_at_the_cut() {
    let lab = tempfile::tempdir().unwrap();
    let mut e = create(lab.path());
    let first = e.ingest(point(10, 5.2, "first")).unwrap().remove(0);
    assert!(!first.replayed);
    let retry = point(10, 5.2, "another_transport_id");
    assert!(e.ingest(retry.clone()).unwrap()[0].replayed);
    drop(e);
    let mut e = Engine::open(lab.path(), Limits::default()).unwrap();
    assert!(e.ingest(retry.clone()).unwrap()[0].replayed);
    e.flush().unwrap();
    e.ingest(point(5, -0.0, "backfill")).unwrap();
    e.flush().unwrap();
    assert!(e.compact_segments().unwrap().is_some());
    drop(e);
    let mut e = Engine::open(lab.path(), Limits::default()).unwrap();
    let replay = e.ingest(retry.clone()).unwrap().remove(0);
    assert!(replay.replayed);
    assert_eq!(replay.position, first.position);
    assert!(matches!(
        e.ingest(point(5, 0.0, "same")),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(e.raw(TAG, ALL, 8).unwrap().len(), 2);
    e.advance_retention(10).unwrap();
    e.reclaim_expired().unwrap();
    assert!(e.ingest(retry.clone()).unwrap()[0].replayed);
    e.advance_retention(11).unwrap();
    assert_eq!(e.pending_expiration().unwrap(), 1);
    e.reclaim_expired().unwrap();
    drop(e);
    let mut e = Engine::open(lab.path(), Limits::default()).unwrap();
    assert!(matches!(e.ingest(retry), Err(Error::OutsideRetention(11))));
    assert_eq!(e.storage_status().unwrap().expired_identities, 2);
}

fn edit(expected: i64, end_ns: Option<i64>) -> Correction {
    Correction {
        expected_sequence: expected,
        end_ns,
        actor: "operator".into(),
        reason: "calibration".into(),
    }
}

#[test]
fn ambiguous_original_after_two_revisions_replays_without_undoing_either() {
    let lab = tempfile::tempdir().unwrap();
    let mut e = create(lab.path());
    let original = point(10, 5.2, "source");
    let r = e.ingest(original.clone()).unwrap();
    e.flush().unwrap();
    let first = point(10, 5.8, "fix1");
    let revised = e.correct(first.clone(), edit(1, None)).unwrap();
    e.flush().unwrap();
    e.correct(point(10, 5.9, "fix2"), edit(2, None)).unwrap();
    let replay = e.correct(first.clone(), edit(1, None)).unwrap();
    assert!(replay[0].replayed);
    assert_eq!(replay[0].position, revised[0].position);
    e.flush().unwrap();
    drop(e);
    let mut e = Engine::open(lab.path(), Limits::default()).unwrap();
    assert!(e.correct(point(10, 1.0, "stale"), edit(1, None)).is_err());
    let duplicate = e.ingest(original).unwrap();
    assert!(duplicate[0].replayed);
    assert_eq!(duplicate[0].position, r[0].position);
    assert_eq!(
        e.raw(TAG, ALL, 1).unwrap()[0].event.value,
        Some(Value::Float(5.9))
    );
    assert_eq!(
        e.raw_version(TAG, ALL, 1, HistoryVersion::Original)
            .unwrap()[0]
            .event
            .value,
        Some(Value::Float(5.2))
    );
    assert_eq!(e.storage_status().unwrap().committed_sequence, 3);
}

#[test]
fn overlapping_replacements_clip_at_retention_and_survive_a_live_backup() {
    let lab = tempfile::tempdir().unwrap();
    let mut e = create(&lab.path().join("live"));
    for n in 1..=6 {
        e.ingest(point(n, n as f64, "read")).unwrap();
        if n % 2 == 0 {
            e.flush().unwrap();
        }
    }
    let before = e.raw_snapshot(TAG, ALL, 6).unwrap();
    let mut range = point(2, 20.0, "start");
    range.events.extend(point(4, 40.0, "step").events);
    e.correct(range.clone(), edit(6, Some(6))).unwrap();
    e.flush().unwrap();
    let mut null = point(3, 30.0, "quality");
    null.events[0].value = None;
    null.events[0].quality.class = QualityClass::Bad;
    e.correct(null, edit(7, Some(5))).unwrap();
    assert!(
        e.correct(range, edit(6, Some(6)))
            .unwrap()
            .iter()
            .all(|r| r.replayed)
    );
    assert_eq!(before.execute().unwrap().len(), 6);
    let effective = e.raw(TAG, ALL, 4).unwrap();
    assert_eq!(
        effective
            .iter()
            .map(|m| m.event.event_time.unix_nanos)
            .collect::<Vec<_>>(),
        [1, 2, 3, 6]
    );
    assert!(effective[2].event.value.is_none());
    assert_eq!(e.aggregate(TAG, ALL, 4).unwrap().eligible, 3);
    assert_eq!(
        e.aggregate_version_snapshot(TAG, ALL, 6, HistoryVersion::Original)
            .unwrap()
            .execute()
            .unwrap()
            .eligible,
        6
    );
    let package = lab.path().join("backup");
    let plan = e.capture_backup(&package).unwrap();
    e.flush().unwrap();
    e.advance_retention(5).unwrap();
    while e.reclaim_expired().unwrap().expired_rows > 0 {}
    plan.complete().unwrap();
    let restored = lab.path().join("restored");
    Engine::restore(&package, &restored, Limits::default()).unwrap();
    let copy = Engine::open(&restored, Limits::default()).unwrap();
    assert_eq!(copy.raw(TAG, ALL, 4).unwrap(), effective);
    assert_eq!(
        copy.raw_version(TAG, ALL, 6, HistoryVersion::Original)
            .unwrap()
            .len(),
        6
    );
    drop(e);
    let reopened = Engine::open(&lab.path().join("live"), Limits::default()).unwrap();
    let retained = TimeRange {
        start_ns: 5,
        end_ns: None,
    };
    assert_eq!(
        reopened.raw(TAG, retained, 1).unwrap()[0]
            .event
            .event_time
            .unix_nanos,
        6
    );
    assert_eq!(
        reopened
            .raw_version(TAG, retained, 2, HistoryVersion::Original)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn sender_restart_and_lost_ack_keep_the_same_pending_original() {
    use rustyhistorian::outbox::Outbox;
    let lab = tempfile::tempdir().unwrap();
    let dir = lab.path().join("collector");
    let mut store = create(&lab.path().join("historian"));
    let batch = point(12, 5.2, "acquired");
    let mut sender = Outbox::create(&dir, 1024).unwrap();
    sender.enqueue(&batch).unwrap();
    assert!(Outbox::open(&dir, 1024).is_err());
    assert!(
        sender
            .forward_one(|b| {
                store.ingest(b)?;
                Err(Error::Busy)
            })
            .is_err()
    );
    assert_eq!(sender.pending(), 1);
    drop(sender);
    let mut sender = Outbox::open(&dir, 1024).unwrap();
    assert!(sender.forward_one(|_| Ok(vec![])).is_err());
    assert_eq!(sender.pending(), 1);
    assert!(
        sender
            .forward_one(|b| {
                let receipts = store.ingest(b)?;
                assert!(receipts[0].replayed);
                Ok(receipts)
            })
            .unwrap()
    );
    assert_eq!(sender.pending(), 0);
    assert_eq!(store.raw(TAG, ALL, 1).unwrap().len(), 1);
    drop(sender);
    assert_eq!(Outbox::open(&dir, 1024).unwrap().pending(), 0);
}

#[test]
fn sender_capacity_and_corruption_are_explicit() {
    use rustyhistorian::outbox::Outbox;
    let lab = tempfile::tempdir().unwrap();
    let dir = lab.path().join("collector");
    let mut sender = Outbox::create(&dir, 384).unwrap();
    let b = point(5, 1.0, "immutable");
    sender.enqueue(&b).unwrap();
    assert!(matches!(sender.enqueue(&b), Err(Error::Capacity(_))));
    assert_eq!(sender.pending(), 1);
    drop(sender);
    let path = std::fs::read_dir(&dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "pending"))
        .unwrap();
    let mut data = std::fs::read(&path).unwrap();
    data[8] ^= 1;
    std::fs::write(path, data).unwrap();
    assert!(matches!(Outbox::open(&dir, 384), Err(Error::Integrity(_))));
}

#[test]
fn sender_process_stop_between_commit_and_confirmation_is_retryable() {
    use rustyhistorian::outbox::Outbox;
    const CHILD: &str = "RUSTYHISTORIAN_OUTBOX_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = Path::new(&dir);
        let mut sender = Outbox::open(&dir.join("sender"), 4096).unwrap();
        let mut e = Engine::open(&dir.join("server"), Limits::default()).unwrap();
        sender
            .forward_one(|b| {
                e.ingest(b)?;
                std::process::exit(42);
            })
            .unwrap();
        panic!("no pending input");
    }
    let lab = tempfile::tempdir().unwrap();
    let dir = lab.path();
    drop(create(&dir.join("server")));
    let mut sender = Outbox::create(&dir.join("sender"), 4096).unwrap();
    sender.enqueue(&point(12, -0.0, "source")).unwrap();
    drop(sender);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "sender_process_stop_between_commit_and_confirmation_is_retryable",
        ])
        .env(CHILD, dir)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));
    let mut sender = Outbox::open(&dir.join("sender"), 4096).unwrap();
    let mut e = Engine::open(&dir.join("server"), Limits::default()).unwrap();
    assert_eq!(sender.pending(), 1);
    sender
        .forward_one(|b| {
            let receipts = e.ingest(b)?;
            assert!(receipts[0].replayed);
            Ok(receipts)
        })
        .unwrap();
    assert_eq!(sender.pending(), 0);
    assert_eq!(
        e.raw(TAG, ALL, 1).unwrap()[0].event.value,
        Some(Value::Float(-0.0))
    );
}

#[test]
fn warm_index_never_authorizes_a_replay_from_damaged_history() {
    let lab = tempfile::tempdir().unwrap();
    let mut store = create(lab.path());
    let original = point(7, 1.0, "source");
    store.ingest(original.clone()).unwrap();
    store.flush().unwrap();
    assert!(store.ingest(original.clone()).unwrap()[0].replayed);
    let path = std::fs::read_dir(lab.path().join("catalogue/segments"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "parquet"))
        .unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0] ^= 1;
    std::fs::write(path, bytes).unwrap();
    assert!(matches!(store.ingest(original), Err(Error::Integrity(_))));
}

#[test]
fn multi_tag_versions_share_a_cut_across_late_ingestion_and_revisions() {
    let lab = tempfile::tempdir().unwrap();
    let mut store = create(lab.path());
    let other = TagId(2);
    store
        .register_tag(TagDefinition {
            id: other,
            source: SourceId(1),
            kind: ValueKind::Float,
        })
        .unwrap();
    let mut both = point(7, 1.0, "source");
    let mut extra = point(8, 2.0, "second").events.remove(0);
    extra.tag = other;
    both.events.push(extra);
    store.ingest(both).unwrap();
    store.flush().unwrap();
    store.correct(point(7, 3.0, "fix"), edit(1, None)).unwrap();
    let tags = [other, TAG];
    let snapshot = store
        .multi_raw_snapshot(&tags, ALL, 2, HistoryVersion::Latest)
        .unwrap();
    store.ingest(point(6, 0.0, "backfill")).unwrap();
    store.flush().unwrap();
    let data = snapshot.execute().unwrap();
    assert_eq!(data.len(), 2);
    assert_eq!(data[0][0].event.tag, other);
    assert_eq!(data[1].len(), 1);
    assert_eq!(data[1][0].event.value, Some(Value::Float(3.0)));
    let original = store
        .multi_raw_snapshot(&tags, ALL, 2, HistoryVersion::Original)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(original[1].len(), 2);
    assert_eq!(original[1][1].event.value, Some(Value::Float(1.0)));
    assert!(
        store
            .multi_raw_snapshot(&[TAG, TAG], ALL, 2, HistoryVersion::Latest)
            .is_err()
    );
    assert!(
        store
            .multi_raw_snapshot(&tags, ALL, 4096, HistoryVersion::Latest)
            .is_err()
    );
}

#[test]
fn calculations_use_the_same_effective_anchors_before_and_after_correction() {
    use rustyhistorian::{AggregateStatus as Status, HistoryVersion::*};
    let lab = tempfile::tempdir().unwrap();
    let mut store = create(lab.path());
    for (time, n) in [(0, 10.0), (4, 14.0), (6, 92.0), (8, 18.0)] {
        let mut b = point(time, n, "acquired");
        if time == 6 {
            b.events[0].quality.class = QualityClass::Bad;
        }
        store.ingest(b).unwrap();
    }
    store.flush().unwrap();
    let range = TimeRange {
        start_ns: 2,
        end_ns: Some(8),
    };
    let captured = store
        .time_weighted_snapshot(TAG, range, 10, 8, Latest)
        .unwrap();
    store
        .correct(point(4, 22.0, "calibration"), edit(4, None))
        .unwrap();
    store.flush().unwrap();
    let before = captured.execute().unwrap();
    assert_eq!(before.status, Status::Partial);
    assert_eq!(
        (before.covered_ns, before.invalid_ns, before.missing_ns),
        (4, 2, 0)
    );
    assert_eq!(before.average, Some(12.0));
    let means = |version| {
        store
            .time_weighted_snapshot(TAG, range, 10, 8, version)
            .unwrap()
            .execute()
            .unwrap()
    };
    assert_eq!(means(Original).average, Some(12.0));
    assert_eq!(means(Latest).average, Some(16.0));
    let interpolate = |at, gap, version| {
        store
            .interpolated_snapshot(TAG, at, gap, 8, version)
            .unwrap()
            .execute()
            .unwrap()
    };
    assert_eq!(interpolate(2, 4, Original).value, Some(12.0));
    assert_eq!(interpolate(2, 4, Latest).value, Some(16.0));
    assert_eq!(interpolate(2, 3, Latest).status, Status::Missing);
    assert_eq!(interpolate(5, 5, Latest).status, Status::Invalid);
    let at_bad = interpolate(6, 5, Latest);
    assert_eq!(at_bad.status, Status::Invalid);
    assert_eq!(
        at_bad.observed.unwrap().event.quality.class,
        QualityClass::Bad
    );
    assert_eq!(interpolate(9, 4, Original).status, Status::Missing);
    assert!(
        store
            .time_weighted_snapshot(TAG, range, 0, 8, Latest)
            .is_err()
    );
    assert!(
        store
            .time_weighted_snapshot(TAG, ALL, 1, 8, Latest)
            .is_err()
    );
    assert!(
        store
            .interpolated_snapshot(TAG, 2, 4, 1, Latest)
            .and_then(|s| s.execute())
            .is_err()
    );
}

#[test]
fn calculations_bound_holds_and_do_not_leap_over_equal_time_bad_quality() {
    use rustyhistorian::{AggregateStatus as Status, HistoryVersion::*};
    let lab = tempfile::tempdir().unwrap();
    let mut store = create(lab.path());
    store.ingest(point(1, 1.0, "a")).unwrap();
    store.ingest(point(5, 5.0, "b")).unwrap();
    let mut bad = point(5, 0.0, "import");
    bad.events[0].quality.class = QualityClass::Uncertain;
    bad.events[0].value = None;
    store.import_original(bad).unwrap();
    let range = TimeRange {
        start_ns: 1,
        end_ns: Some(9),
    };
    let result = store
        .time_weighted_snapshot(TAG, range, 2, 3, Original)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(
        (result.covered_ns, result.invalid_ns, result.missing_ns),
        (2, 2, 4)
    );
    assert_eq!(result.average, Some(1.0));
    let invalid = store
        .interpolated_snapshot(TAG, 3, 4, 3, Original)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(invalid.status, Status::Invalid);
    store.advance_retention(3).unwrap();
    let left = store
        .interpolated_snapshot(TAG, 3, 4, 3, Original)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(left.status, Status::Missing);
    assert!(matches!(
        store.interpolated_snapshot(TAG, 2, 4, 3, Original),
        Err(Error::OutsideRetention(3))
    ));
}

#[test]
fn weighted_arithmetic_handles_overflowing_time_and_float_differences() {
    let lab = tempfile::tempdir().unwrap();
    let mut store = create(lab.path());
    for (time, n) in [
        (i64::MIN, 1.0),
        (-2, -f64::MAX),
        (0, f64::MAX),
        (i64::MAX, 2.0),
    ] {
        store.ingest(point(time, n, "edge")).unwrap();
    }
    let v = HistoryVersion::Original;
    let midpoint = store
        .interpolated_snapshot(TAG, -1, 2, 4, v)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(midpoint.value, Some(0.0));
    let end = store
        .interpolated_snapshot(TAG, i64::MAX, 1, 4, v)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(end.value, Some(2.0));
    let full = TimeRange {
        start_ns: i64::MIN,
        end_ns: Some(i64::MAX),
    };
    let result = store
        .time_weighted_snapshot(TAG, full, i64::MAX, 4, v)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(result.covered_ns, u64::MAX);
    assert!(result.average.unwrap().is_finite());
}

#[test]
fn quality_only_revision_and_late_original_never_change_each_others_identity() {
    let lab = tempfile::tempdir().unwrap();
    let mut store = create(lab.path());
    let mut acquired = point(10, 5.2, "initial");
    acquired.events[0].quality.original = Some(rustyhistorian::SourceStatus {
        scheme: "scada".into(),
        code: 192,
        mapping_revision: 1,
    });
    let receipt = store.ingest(acquired.clone()).unwrap().remove(0);
    store.flush().unwrap();
    let mut correction = acquired.clone();
    correction.events[0].quality.class = QualityClass::Uncertain;
    correction.events[0].quality.original.as_mut().unwrap().code = 64;
    assert!(matches!(
        store.ingest(correction.clone()),
        Err(Error::Conflict { .. })
    ));
    store
        .correct(correction.clone(), edit(1, Some(20)))
        .unwrap();
    let before = store.comparison_snapshot(TAG, ALL, 8).unwrap();
    store.ingest(point(19, 3.0, "late")).unwrap();
    store.ingest(point(20, 4.0, "end")).unwrap();
    store.flush().unwrap();
    let old = before.execute().unwrap();
    assert_eq!(old[0].len(), 1);
    assert_eq!(old[1].len(), 1);
    assert_eq!(old[1][0].event, correction.events[0]);
    let again = store.ingest(acquired.clone()).unwrap();
    assert_eq!(again[0].position, receipt.position);
    assert!(again[0].replayed);
    let mut different = acquired.clone();
    different.events[0]
        .quality
        .original
        .as_mut()
        .unwrap()
        .mapping_revision += 1;
    assert!(matches!(
        store.ingest(different),
        Err(Error::Conflict { .. })
    ));
    let views = store
        .comparison_snapshot(TAG, ALL, 8)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(views[0].len(), 3);
    assert_eq!(views[1].len(), 2);
    assert_eq!(views[0][0].event, acquired.events[0]);
    assert_eq!(views[1][0].event, correction.events[0]);
    assert_eq!(views[1][1].event.event_time.unix_nanos, 20);
    assert_eq!(store.aggregate(TAG, ALL, 8).unwrap().eligible, 1);
    store.advance_retention(20).unwrap();
    drop(store);
    assert_eq!(
        Engine::open(lab.path(), Limits::default())
            .unwrap()
            .raw(
                TAG,
                TimeRange {
                    start_ns: 20,
                    end_ns: None
                },
                1
            )
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn dense_edits_share_one_cut_across_files_tail_and_reopen() {
    let lab = tempfile::tempdir().unwrap();
    let mut e = create(lab.path());
    e.ingest(point(31, -1.0, "sensor")).unwrap();
    e.flush().unwrap();
    // Five dense ranges across the immutable archive and live WAL.
    for i in 0..5_i64 {
        let start = 64 * i;
        let mut batch = point(start, start as f64, "edit");
        for n in start + 1..start + 64 {
            batch.events.extend(point(n, n as f64, "edit").events);
        }
        e.correct(batch, edit(i + 1, Some(start + 64))).unwrap();
        if i == 3 {
            e.flush().unwrap();
        }
    }
    let cut = e.raw_snapshot(TAG, ALL, 320).unwrap();
    e.correct(point(30, 88.0, "replacement"), edit(6, Some(319)))
        .unwrap();
    e.ingest(point(318, -2.0, "late")).unwrap();
    assert_eq!(cut.execute().unwrap().len(), 320);
    let check = |e: &Engine| {
        let latest = e.raw(TAG, ALL, 32).unwrap();
        assert_eq!(latest.len(), 32);
        assert_eq!(latest[30].event.value, Some(Value::Float(88.0)));
        assert_eq!(latest[31].event.value, Some(Value::Float(319.0)));
        assert_eq!(
            e.raw_version(TAG, ALL, 2, HistoryVersion::Original)
                .unwrap()
                .len(),
            2
        );
    };
    check(&e);
    e.flush().unwrap();
    drop(e);
    check(&Engine::open(lab.path(), Limits::default()).unwrap());
}

#[test]
fn repeated_point_edits_at_max_time_do_not_exhaust_the_query_plan() {
    let lab = tempfile::tempdir().unwrap();
    let mut e = create(lab.path());
    e.ingest(point(i64::MAX, -1.0, "sensor")).unwrap();
    for i in 1..=257_i64 {
        e.correct(point(i64::MAX, i as f64, "fix"), edit(i, None))
            .unwrap();
    }
    let cut = e.raw_snapshot(TAG, ALL, 1).unwrap();
    e.flush().unwrap();
    e.correct(point(i64::MAX, 258.0, "more"), edit(258, None))
        .unwrap();
    assert_eq!(
        cut.execute().unwrap()[0].event.value,
        Some(Value::Float(257.0))
    );
    assert_eq!(
        e.raw(TAG, ALL, 1).unwrap()[0].event.value,
        Some(Value::Float(258.0))
    );
    assert_eq!(
        e.raw_version(TAG, ALL, 1, HistoryVersion::Original)
            .unwrap()[0]
            .event
            .value,
        Some(Value::Float(-1.0))
    );
}

#[test]
fn sender_rejects_malformed_and_oversized_v2_confirmations_and_retries_original_label_alias() {
    use rustyhistorian::{
        ingest_v2::{MAX_JSON_BYTES, WriteRequest, WriteResponse},
        outbox::Outbox,
    };
    use serde_json::json;
    let lab = tempfile::tempdir().unwrap();
    let mut sender = Outbox::create(&lab.path().join("sender"), 8192).unwrap();
    let mut engine = create(&lab.path().join("server"));
    engine.ingest(point(-11, -0.0, "source")).unwrap();
    sender.enqueue(&point(-11, -0.0, "alias")).unwrap();
    let valid = json!({"event_id":"source", "position":{"sequence":"1","row":0},"received_ns":"10","replayed":true});
    for (field, invalid) in [
        ("event_id", json!("")),
        ("received_ns", json!(10)),
        ("received_ns", json!("010")),
        ("position", json!({"sequence":"1","row":4096})),
        ("position", json!({"sequence":"0","row":0})),
        ("replayed", json!(false)),
    ] {
        let mut bad = valid.clone();
        bad[field] = invalid;
        let malformed = json!({"receipts":[bad]}).to_string();
        assert!(
            sender
                .forward_v2(|_| Ok((200, malformed.into_bytes())))
                .is_err()
        );
    }
    let many = json!({"receipts":vec![valid;4097]}).to_string();
    assert!(sender.forward_v2(|_| Ok((200, many.into_bytes()))).is_err());
    assert!(matches!(
        sender.forward_v2(|_| Ok((200, vec![b' '; MAX_JSON_BYTES + 1]))),
        Err(Error::Capacity(_))
    ));
    assert!(matches!(
        sender.forward_v2(|_| Ok((410, vec![]))),
        Err(Error::DeliveryStatus(410))
    ));
    assert_eq!(sender.pending(), 1);
    sender
        .forward_v2(|bytes| {
            let batch = serde_json::from_slice::<WriteRequest>(bytes).unwrap();
            let reply = engine.ingest(batch.into())?;
            assert!(reply[0].replayed);
            assert_eq!(reply[0].event_id, "source");
            Ok((
                200,
                serde_json::to_vec(&WriteResponse {
                    receipts: reply.into_iter().map(Into::into).collect(),
                })
                .unwrap(),
            ))
        })
        .unwrap();
    assert_eq!(sender.pending(), 0);
}

#[test]
fn expiration_telemetry_pins_a_single_cut_even_when_files_are_replaced() {
    let lab = tempfile::tempdir().unwrap();
    let mut engine = create(lab.path());
    for i in 0..5 {
        engine.ingest(point(i, i as f64, "sensor")).unwrap();
        if i == 1 || i == 4 {
            engine.flush().unwrap();
        }
    }
    engine.ingest(point(1, 1.0, "retry")).unwrap();
    engine.ingest(point(-1, -1.0, "late")).unwrap();
    engine.advance_retention(3).unwrap();
    let snapshot = engine.expiration_snapshot().unwrap();
    // Two fully expired, one from an overlapping segment, one from the WAL.
    assert_eq!(engine.pending_expiration().unwrap(), 4);
    engine.advance_retention(4).unwrap();
    engine.flush().unwrap();
    while engine.reclaim_expired().unwrap().expired_rows > 0 {}
    assert_eq!(engine.pending_expiration().unwrap(), 0);
    assert_eq!(engine.collect_retired().unwrap(), 0);
    drop(engine);
    assert!(Engine::open(lab.path(), Limits::default()).is_err());
    assert_eq!(snapshot.count().unwrap(), 4);
    let mut engine = Engine::open(lab.path(), Limits::default()).unwrap();
    assert!(engine.collect_retired().unwrap() > 0);
    assert_eq!(
        engine
            .raw(
                TAG,
                TimeRange {
                    start_ns: 4,
                    end_ns: None
                },
                1
            )
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn repeated_ranges_over_4096_preserve_late_originals_and_newest_position_after_expiry() {
    let lab = tempfile::tempdir().unwrap();
    let mut store = create(lab.path());
    let mut replacements = point(0, 0.0, "replace");
    for i in 1..64 {
        replacements
            .events
            .extend(point(i * 2, i as f64, "replace").events);
    }
    for i in 0..65 {
        store
            .correct(replacements.clone(), edit(i, Some(128)))
            .unwrap();
        if i == 63 {
            store.flush().unwrap();
        }
    }
    let cut = store.raw_snapshot(TAG, ALL, 64).unwrap();
    store.ingest(point(1, -1.0, "late")).unwrap();
    let final_point = point(2, 100.0, "calibration");
    store.correct(final_point, edit(66, None)).unwrap();
    let pinned = cut.execute().unwrap();
    assert_eq!(pinned.len(), 64);
    assert!(pinned.iter().all(|m| m.position.sequence == 65));
    store.flush().unwrap();
    store.advance_retention(1).unwrap();
    while store.reclaim_expired().unwrap().expired_rows > 0 {}
    drop(store);
    let mut store = Engine::open(lab.path(), Limits::default()).unwrap();
    let range = TimeRange {
        start_ns: 1,
        end_ns: Some(128),
    };
    let latest = store.raw(TAG, range, 64).unwrap();
    assert_eq!(latest.len(), 63);
    assert_eq!(latest[0].position.sequence, 67);
    assert_eq!(latest[1].position.sequence, 65);
    let original = store
        .raw_version(TAG, range, 1, HistoryVersion::Original)
        .unwrap();
    assert_eq!(original[0].event.value, Some(Value::Float(-1.0)));
    assert!(store.ingest(point(1, -1.0, "retry")).unwrap()[0].replayed);
}
