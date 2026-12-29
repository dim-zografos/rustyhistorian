// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use rustyhistorian::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, SourceId, SourceTime,
    TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const TAG: TagId = TagId(2);
const SOURCE: SourceId = SourceId(1);
const ALL: TimeRange = TimeRange {
    start_ns: i64::MIN,
    end_ns: None,
};

fn setup(path: &std::path::Path) -> Engine {
    let mut engine = Engine::initialize(path, Limits::default()).unwrap();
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

fn sample(id: &str, time: i64, measurement: Option<u64>) -> NewEvent {
    NewEvent {
        tag: TAG,
        event_id: id.into(),
        event_time: SourceTime {
            unix_nanos: time,
            precision: 9,
            offset_minutes: None,
        },
        value: measurement.map(Value::Unsigned),
        quality: Quality {
            class: if measurement.is_some() {
                QualityClass::Good
            } else {
                QualityClass::Bad
            },
            original: None,
        },
    }
}

fn write(engine: &mut Engine, events: Vec<NewEvent>) {
    engine
        .import_original(Batch {
            source: SOURCE,
            epoch: 1,
            events,
        })
        .unwrap();
}

#[test]
fn endpoints_select_the_observed_rows_across_recent_and_archived_history() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let original = sample("archived-latest", 5, Some(u64::MAX));
    let older = sample("archived-first", 0, Some(0));
    write(&mut engine, vec![original.clone(), older.clone()]);
    engine.flush().unwrap();
    let late = sample("recent-late", 1, Some(7));
    write(&mut engine, vec![late.clone()]);
    assert_eq!(engine.latest(TAG, ALL).unwrap().unwrap().event, original);

    let equal_time_bad = sample("recent-bad", 5, None);
    write(&mut engine, vec![equal_time_bad.clone()]);
    assert_eq!(
        engine.latest(TAG, ALL).unwrap().unwrap().event,
        equal_time_bad
    );
    assert_eq!(engine.first(TAG, ALL).unwrap().unwrap().event, older);
    assert_eq!(
        engine
            .latest(
                TAG,
                TimeRange {
                    start_ns: 0,
                    end_ns: Some(5)
                }
            )
            .unwrap()
            .unwrap()
            .event,
        late,
    );
    assert!(
        engine
            .latest(
                TAG,
                TimeRange {
                    start_ns: 6,
                    end_ns: Some(7)
                }
            )
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        engine.first(TagId(99), ALL),
        Err(Error::UnknownTag(TagId(99)))
    ));

    engine.flush().unwrap();
    drop(engine);
    let reopened = Engine::open(directory.path(), Limits::default()).unwrap();
    assert_eq!(
        reopened.latest(TAG, ALL).unwrap().unwrap().event,
        equal_time_bad
    );
}

#[test]
fn endpoint_and_receipt_lookup_remain_available_in_an_over_budget_raw_range() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let samples = (0..4096)
        .map(|row| sample(&format!("value-{row}"), 1, Some(row)))
        .collect::<Vec<_>>();
    let first = samples[0].clone();
    write(&mut engine, samples);
    let last = sample("last", 1, None);
    write(&mut engine, vec![last.clone()]);

    assert!(matches!(
        engine.raw(TAG, ALL, 4096),
        Err(Error::Capacity(_))
    ));
    assert_eq!(engine.first(TAG, ALL).unwrap().unwrap().event, first);
    assert_eq!(engine.latest(TAG, ALL).unwrap().unwrap().event, last);
    assert_eq!(
        engine
            .event(SOURCE, 1, "value-2048")
            .unwrap()
            .unwrap()
            .event
            .value,
        Some(Value::Unsigned(2048))
    );
    assert!(engine.event(SOURCE, 1, "unknown").unwrap().is_none());
}

#[test]
fn raw_pages_keep_equal_times_and_the_original_cut_after_ingestion_flush_and_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    write(
        &mut engine,
        vec![sample("a", 1, Some(1)), sample("b", 1, Some(2))],
    );
    engine.flush().unwrap();
    write(
        &mut engine,
        vec![
            sample("c", 1, Some(3)),
            sample("d", 1, None),
            sample("e", 2, Some(4)),
        ],
    );
    let first = engine.raw_page(TAG, ALL, 2, None).unwrap();
    let continuation = first.next.unwrap();
    assert_eq!(
        first
            .rows
            .iter()
            .map(|r| r.event.event_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"],
    );
    write(
        &mut engine,
        vec![
            sample("new-late", 0, Some(9)),
            sample("new-tie", 1, Some(10)),
        ],
    );
    engine.flush().unwrap();
    drop(engine);

    let engine = Engine::open(directory.path(), Limits::default()).unwrap();
    let range = TimeRange {
        start_ns: 1,
        end_ns: Some(2),
    };
    assert!(matches!(
        engine.raw_page(TAG, range, 2, Some(continuation)),
        Err(Error::Invalid(_))
    ));
    let second = engine.raw_page(TAG, ALL, 2, Some(continuation)).unwrap();
    assert_eq!(
        second
            .rows
            .iter()
            .map(|r| r.event.event_id.as_str())
            .collect::<Vec<_>>(),
        ["c", "d"]
    );
    assert_eq!(second.rows[1].event.quality.class, QualityClass::Bad);
    let end = engine.raw_page(TAG, ALL, 2, second.next).unwrap();
    assert_eq!(end.rows[0].event.event_id, "e");
    assert!(end.next.is_none());
    assert_eq!(
        engine.raw_page(TAG, ALL, 2, None).unwrap().rows[0]
            .event
            .event_id,
        "new-late"
    );
}
