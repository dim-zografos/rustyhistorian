// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use rustyhistorian::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, SourceId, SourceStatus,
    SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const SOURCE: SourceId = SourceId(1);
const RANGE: TimeRange = TimeRange {
    start_ns: -10,
    end_ns: Some(11),
};

fn event(id: &str, instant: i64, payload: Option<u64>) -> NewEvent {
    NewEvent {
        tag: TagId(1),
        event_id: id.into(),
        event_time: SourceTime {
            unix_nanos: instant,
            precision: 9,
            offset_minutes: Some(-180),
        },
        value: payload.map(Value::Unsigned),
        quality: Quality {
            class: if payload.is_some() {
                QualityClass::Good
            } else {
                QualityClass::Bad
            },
            original: Some(SourceStatus {
                scheme: "synthetic".into(),
                code: u32::MAX,
                mapping_revision: 3,
            }),
        },
    }
}

fn batch(events: Vec<NewEvent>) -> Batch {
    Batch {
        source: SOURCE,
        epoch: 1,
        events,
    }
}

#[test]
fn grouped_admission_survives_partial_rejection_capacity_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("candidate");
    let limits = Limits {
        max_journal_events: 3,
        ..Limits::default()
    };
    let mut journal = Engine::initialize(&state, limits).unwrap();
    journal.register_source(SOURCE, 1).unwrap();
    journal
        .register_tag(TagDefinition {
            id: TagId(1),
            source: SOURCE,
            kind: ValueKind::Unsigned,
        })
        .unwrap();
    let earlier = event("earlier", 3, Some(u64::MAX));
    let rejected = event("tentative", 9, Some(99));
    let late = event("late", -1, None);
    let equal = event("next", 4, Some(4));
    let mut result = journal
        .ingest_group(vec![
            batch(vec![earlier.clone()]),
            batch(vec![rejected, event("earlier", 3, Some(1))]),
            batch(vec![late.clone(), equal.clone(), earlier.clone()]),
        ])
        .unwrap()
        .into_iter();
    let first = result.next().unwrap().unwrap().remove(0);
    assert!(matches!(
        result.next().unwrap(),
        Err(Error::Conflict { .. })
    ));
    let third = result.next().unwrap().unwrap();
    assert!(third[2].replayed);
    assert_eq!(third[2].position, first.position);
    assert_eq!(third[2].received_ns, first.received_ns);
    assert_eq!(third[0].position.sequence, first.position.sequence + 1);
    assert!(matches!(
        journal
            .ingest_group(vec![batch(vec![event("overflow", 1, Some(9))])])
            .unwrap()
            .remove(0),
        Err(Error::Capacity(_))
    ));
    let visible = journal.raw(TagId(1), RANGE, 10).unwrap();
    assert_eq!(
        visible.iter().map(|value| &value.event).collect::<Vec<_>>(),
        [&late, &earlier, &equal]
    );
    let stats = journal.journal_stats().unwrap();
    assert_eq!((stats.committed_sequence, stats.observations), (2, 3));
    assert!(stats.bytes > 0);
    drop(journal);
    let mut journal = Engine::open(&state, limits).unwrap();
    assert_eq!(journal.raw(TagId(1), RANGE, 10).unwrap(), visible);
    let replay = journal
        .ingest_group(vec![batch(vec![earlier, late, equal])])
        .unwrap()
        .remove(0)
        .unwrap();
    assert_eq!(replay[0].position, first.position);
    assert_eq!(replay[1].position, third[0].position);
    assert_eq!(replay[2].position, third[1].position);
    assert!(replay.iter().all(|receipt| receipt.replayed));
}
