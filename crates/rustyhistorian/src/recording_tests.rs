// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::*;

fn setup(root: &std::path::Path) -> Engine {
    let mut e = Engine::initialize(root, Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Unsigned,
    })
    .unwrap();
    e
}
fn sample(number: i64, ms: i64, n: u64) -> LiveSample {
    LiveSample {
        source: SourceId(1),
        epoch: 1,
        number,
        force: false,
        reconnected: false,
        event: NewEvent {
            tag: TagId(1),
            event_id: format!("event-{number}"),
            event_time: SourceTime {
                unix_nanos: ms * 1_000_000,
                precision: 3,
                offset_minutes: None,
            },
            value: Some(Value::Unsigned(n)),
            quality: Quality {
                class: QualityClass::Good,
                original: None,
            },
        },
    }
}
fn policy(rule: RecordingRule) -> RecordingPolicy {
    RecordingPolicy {
        rule,
        heartbeat_ms: None,
    }
}
#[test]
fn recording_durable_filter_retries_revision_and_lossless_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = setup(dir.path());
    let tag = TagId(1);
    let p = policy(RecordingRule::OnChange);
    let rev = e.set_recording(tag, 1, p).unwrap();
    assert_eq!(rev.revision, 2);
    assert_eq!(
        e.recording(tag, Some(1)).unwrap(),
        RecordingPolicy::default()
    );
    assert_eq!(e.recording(tag, None).unwrap(), p);
    assert!(matches!(
        e.set_recording(tag, 1, p),
        Err(Error::TagRevisionConflict { .. })
    ));
    let first = e.ingest_live(sample(1, 1, 7)).unwrap().unwrap();
    assert!(!first.replayed);
    assert!(e.ingest_live(sample(2, 2, 7)).unwrap().is_none());
    e.flush().unwrap();
    drop(e);
    let mut e = Engine::open(dir.path(), Limits::default()).unwrap();
    assert!(e.ingest_live(sample(2, 2, 7)).unwrap().is_none());
    assert!(e.ingest_live(sample(2, 2, 8)).is_err());
    assert!(e.ingest_live(sample(1, 1, 7)).is_err());
    assert!(e.ingest_live(sample(4, 4, 7)).is_err());
    assert!(e.ingest_live(sample(3, 3, 7)).unwrap().is_none());
    e.set_recording(tag, 2, policy(RecordingRule::Cyclic { interval_ms: 1000 }))
        .unwrap();
    assert!(e.ingest_live(sample(3, 3, 7)).unwrap().is_none());
    assert!(e.ingest_live(sample(4, 4, 7)).unwrap().is_some());
    let late = sample(5, 2, 7);
    assert!(e.ingest_live(late.clone()).unwrap().unwrap().position > first.position);
    assert!(e.ingest_live(late).unwrap().unwrap().replayed);
    let b = Batch {
        source: SourceId(1),
        epoch: 1,
        events: vec![sample(6, 5, 7).event],
    };
    assert!(!e.ingest(b.clone()).unwrap()[0].replayed);
    assert!(e.ingest(b).unwrap()[0].replayed);
    assert_eq!(e.committed_sequence(), 4);
}

#[test]
fn recording_delta_heartbeat_force_reconnect_status_null_and_validation() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = setup(dir.path());
    let n = u64::MAX;
    let tag = TagId(1);
    assert!(
        e.set_recording(
            tag,
            1,
            policy(RecordingRule::PercentageDelta {
                percent: 1.,
                low: 1.,
                high: 1.
            })
        )
        .is_err()
    );
    e.set_recording(
        tag,
        1,
        RecordingPolicy {
            rule: RecordingRule::AbsoluteDelta { threshold: 1. },
            heartbeat_ms: Some(10),
        },
    )
    .unwrap();
    for (number, ms, v, record) in [
        (1, 1, n, true),
        (2, 2, n - 1, false),
        (3, 3, n - 2, true),
        (4, 12, n - 2, false),
        (5, 13, n - 2, true),
    ] {
        assert_eq!(
            e.ingest_live(sample(number, ms, v)).unwrap().is_some(),
            record
        );
    }
    for i in 6..=11 {
        let mut s = sample(i, i + 8, n - 2);
        s.force = i == 6;
        s.reconnected = i == 7;
        if i >= 8 {
            s.event.quality.class = QualityClass::Bad;
        }
        if i >= 9 {
            s.event.quality.original = Some(SourceStatus {
                scheme: "opc".into(),
                code: 2,
                mapping_revision: 1,
            });
        }
        if i == 10 {
            s.event.value = None;
        }
        assert!(e.ingest_live(s).unwrap().is_some());
    }
    let mut wrong = sample(12, 21, 0);
    wrong.event.value = Some(Value::Boolean(true));
    assert!(e.ingest_live(wrong).is_err());
    assert!(e.ingest_live(sample(12, 19, 0)).is_err());
}

#[test]
fn recording_utc_windows_backup_retention_and_policy_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = setup(&dir.path().join("state"));
    let tag = TagId(1);
    e.set_recording(tag, 1, policy(RecordingRule::Cyclic { interval_ms: 1000 }))
        .unwrap();
    for (number, ms, yes) in [
        (1, -2, true),
        (2, -1, false),
        (3, 0, true),
        (4, 999, false),
        (5, 1000, true),
    ] {
        assert_eq!(
            e.ingest_live(sample(number, ms, number as u64))
                .unwrap()
                .is_some(),
            yes
        );
    }
    let backup = dir.path().join("backup");
    e.capture_backup(&backup).unwrap().complete().unwrap();
    let copy = dir.path().join("copy");
    Engine::restore(&backup, &copy, Limits::default()).unwrap();
    let mut e = Engine::open(&copy, Limits::default()).unwrap();
    assert!(e.ingest_live(sample(5, 1000, 5)).unwrap().unwrap().replayed);
    assert!(e.ingest_live(sample(6, 1001, 8)).unwrap().is_none());
    e.advance_retention(1_002_000_000).unwrap();
    assert!(matches!(
        e.ingest_live(sample(6, 1001, 8)),
        Err(Error::OutsideRetention(_))
    ));
    assert!(e.ingest_live(sample(7, 1002, 8)).unwrap().is_some());
    e.set_recording(
        tag,
        2,
        policy(RecordingRule::PercentageDelta {
            percent: 5.,
            low: -20.,
            high: 80.,
        }),
    )
    .unwrap();
    assert!(e.ingest_live(sample(8, 1003, 8)).unwrap().is_some());
    assert!(e.ingest_live(sample(9, 1004, 13)).unwrap().is_none());
    assert!(e.ingest_live(sample(10, 1005, 14)).unwrap().is_some());
    let slots = e
        .connection
        .query_one("SELECT COUNT(*) FROM recording_cursors_v1", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap();
    assert_eq!(slots, 1);
}
