// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use rustyhistorian::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, SourceId, SourceStatus,
    SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const SOURCE: SourceId = SourceId(1);
const EPOCH: i64 = 1;
const TAG: TagId = TagId(9);

fn event(id: &str, time: i64, value: u64) -> NewEvent {
    NewEvent {
        tag: TAG,
        event_id: id.into(),
        event_time: SourceTime {
            unix_nanos: time,
            precision: 9,
            offset_minutes: Some(-180),
        },
        value: Some(Value::Unsigned(value)),
        quality: Quality {
            class: QualityClass::Good,
            original: Some(SourceStatus {
                scheme: "synthetic".into(),
                code: u32::MAX,
                mapping_revision: 1,
            }),
        },
    }
}

fn batch(events: Vec<NewEvent>) -> Batch {
    Batch {
        source: SOURCE,
        epoch: EPOCH,
        events,
    }
}

fn initialize(path: &std::path::Path, limits: Limits) -> Engine {
    let mut engine = Engine::initialize(path, limits).unwrap();
    engine.register_source(SOURCE, EPOCH).unwrap();
    engine
        .register_tag(TagDefinition {
            id: TAG,
            source: SOURCE,
            kind: ValueKind::Unsigned,
        })
        .unwrap();
    engine
}

#[test]
fn receipt_survives_reopen_and_history_keeps_equal_times_and_exact_unsigned_values() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = initialize(root.path(), Limits::default());
    let late = event("late", -1, u64::MAX);
    let receipt = engine
        .ingest(batch(vec![event("first", 10, 7), late.clone()]))
        .unwrap();
    engine
        .import_original(batch(vec![event("equal", 10, 8)]))
        .unwrap();

    let view = TimeRange {
        start_ns: -1,
        end_ns: Some(11),
    };
    let visible = engine.raw(TAG, view, 20).unwrap();
    assert_eq!(
        visible
            .iter()
            .map(|row| row.event.event_id.as_str())
            .collect::<Vec<_>>(),
        ["late", "first", "equal"],
    );
    assert_eq!(visible[0].event, late);
    drop(engine);

    let mut recovered = Engine::open(root.path(), Limits::default()).unwrap();
    assert_eq!(recovered.raw(TAG, view, 20).unwrap(), visible);
    let replay = recovered.ingest(batch(vec![late])).unwrap();
    assert!(replay[0].replayed);
    assert_eq!(replay[0].position, receipt[1].position);
    assert_eq!(replay[0].received_ns, receipt[1].received_ns);
    assert_eq!(recovered.raw(TAG, view, 20).unwrap().len(), 3);
}

#[test]
fn group_commit_preserves_batch_atomicity_receipts_and_history() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = initialize(root.path(), Limits::default());
    let first = event("first", 10, 7);
    let late = event("late", -1, u64::MAX);
    let rejected = event("tentative", 9, 8);
    let mut results = engine
        .ingest_group(vec![
            batch(vec![first.clone()]),
            batch(vec![rejected, event("first", 10, 9)]),
            batch(vec![late.clone(), first.clone()]),
        ])
        .unwrap()
        .into_iter();
    let first_receipt = results.next().unwrap().unwrap().pop().unwrap();
    assert!(matches!(
        results.next().unwrap(),
        Err(Error::Conflict { .. })
    ));
    let third = results.next().unwrap().unwrap();
    assert_eq!(
        first_receipt.position.sequence + 1,
        third[0].position.sequence
    );
    assert_eq!(first_receipt.position, third[1].position);
    assert_eq!(first_receipt.received_ns, third[1].received_ns);
    assert!(third[1].replayed);

    let range = TimeRange {
        start_ns: -1,
        end_ns: None,
    };
    let immediately_visible = engine.raw(TAG, range, 20).unwrap();
    assert_eq!(
        immediately_visible
            .iter()
            .map(|row| &row.event)
            .collect::<Vec<_>>(),
        [&late, &first]
    );
    drop(engine);
    let mut recovered = Engine::open(root.path(), Limits::default()).unwrap();
    assert_eq!(recovered.raw(TAG, range, 20).unwrap(), immediately_visible);
    let retry = recovered.ingest(batch(vec![first, late])).unwrap();
    assert!(retry.iter().all(|receipt| receipt.replayed));
    assert_eq!(retry[0].position, first_receipt.position);
    assert_eq!(retry[1].position, third[0].position);
}

#[test]
fn conflicting_event_rolls_back_every_new_row_and_capacity_still_allows_retry() {
    let root = tempfile::tempdir().unwrap();
    let limits = Limits {
        max_journal_events: 2,
        ..Limits::default()
    };
    let mut engine = initialize(root.path(), limits);
    let first = event("first", 0, 7);
    engine.ingest(batch(vec![first.clone()])).unwrap();
    assert!(matches!(
        engine.ingest(batch(vec![event("other", 1, 8), event("first", 0, 9)])),
        Err(Error::Conflict { .. }),
    ));

    engine.ingest(batch(vec![event("new", 1, 8)])).unwrap();
    assert!(matches!(
        engine.ingest(batch(vec![event("over-budget", 2, 8)])),
        Err(Error::Capacity(_)),
    ));
    assert!(engine.ingest(batch(vec![first])).unwrap()[0].replayed);
    assert_eq!(
        engine
            .raw(
                TAG,
                TimeRange {
                    start_ns: 0,
                    end_ns: None,
                },
                20,
            )
            .unwrap()
            .iter()
            .map(|row| row.event.event_id.as_str())
            .collect::<Vec<_>>(),
        ["first", "new"]
    );
}

#[test]
fn all_prototype_types_quality_and_time_endpoints_round_trip() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = initialize(root.path(), Limits::default());
    let samples = [
        (
            ValueKind::Float,
            Some(Value::Float(-0.0)),
            QualityClass::Good,
        ),
        (
            ValueKind::Signed,
            Some(Value::Signed(i64::MIN)),
            QualityClass::Good,
        ),
        (
            ValueKind::Boolean,
            Some(Value::Boolean(true)),
            QualityClass::Uncertain,
        ),
        (
            ValueKind::Text,
            Some(Value::Text("sensor λ\0".into())),
            QualityClass::Bad,
        ),
        (ValueKind::Boolean, None, QualityClass::Unknown),
    ];
    let mut events = Vec::new();
    for (index, (kind, value, quality)) in samples.into_iter().enumerate() {
        let tag = TagId(TAG.0 + 1 + index as i64);
        engine
            .register_tag(TagDefinition {
                id: tag,
                source: SOURCE,
                kind,
            })
            .unwrap();
        let mut sample = event(&format!("mixed-{index}"), i64::MAX, 0);
        sample.tag = tag;
        sample.value = value;
        sample.quality.class = quality;
        events.push(sample);
    }
    let receipts = engine.ingest(batch(events.clone())).unwrap();
    assert!(matches!(
        engine.ingest(batch(vec![NewEvent {
            value: Some(Value::Float(0.0)),
            ..events[0].clone()
        }])),
        Err(Error::Conflict { .. }),
    ));
    drop(engine);

    let engine = Engine::open(root.path(), Limits::default()).unwrap();
    for (expected, receipt) in events.into_iter().zip(receipts) {
        let history = engine
            .raw(
                expected.tag,
                TimeRange {
                    start_ns: i64::MIN,
                    end_ns: None,
                },
                1,
            )
            .unwrap();
        assert_eq!(history[0].event, expected);
        assert_eq!(history[0].position, receipt.position);
        assert_eq!(history[0].received_ns, receipt.received_ns);
        assert!(
            engine
                .raw(
                    expected.tag,
                    TimeRange {
                        start_ns: i64::MIN,
                        end_ns: Some(i64::MAX)
                    },
                    1
                )
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn identifies_original_quality_on_replay_and_rejects_out_of_scope_or_invalid_events() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = initialize(root.path(), Limits::default());
    let input = event("first", 10, 4);
    let first = engine
        .ingest(batch(vec![input.clone(), input.clone()]))
        .unwrap();
    assert!(first[1].replayed);
    assert_eq!(first[0].position, first[1].position);
    let revised = NewEvent {
        quality: Quality {
            class: QualityClass::Uncertain,
            original: Some(SourceStatus {
                mapping_revision: 2,
                ..input.quality.original.clone().unwrap()
            }),
        },
        ..input
    };
    assert!(matches!(
        engine.ingest(batch(vec![revised])),
        Err(Error::Conflict { .. })
    ));

    engine.register_source(SourceId(2), EPOCH).unwrap();
    assert!(matches!(
        engine.ingest(Batch {
            source: SourceId(2),
            ..batch(vec![event("wrong-source", 10, 0)])
        }),
        Err(Error::SourceScope(TAG)),
    ));
    let mut invalid = event("bad-precision", 1, 0);
    invalid.event_time.precision = 8;
    assert!(matches!(
        engine.ingest(batch(vec![invalid])),
        Err(Error::Invalid(_))
    ));
    let mut invalid = event("missing-good-value", 1, 0);
    invalid.value = None;
    assert!(matches!(
        engine.ingest(batch(vec![invalid])),
        Err(Error::Invalid(_))
    ));

    let history = engine
        .raw(
            TAG,
            TimeRange {
                start_ns: 0,
                end_ns: None,
            },
            1,
        )
        .unwrap();
    assert_eq!(history[0].event.quality.class, QualityClass::Good);
    assert_eq!(
        history[0]
            .event
            .quality
            .original
            .as_ref()
            .unwrap()
            .mapping_revision,
        1
    );
}

#[test]
fn metadata_can_grow_beyond_a_small_wal_budget() {
    let root = tempfile::tempdir().unwrap();
    let limits = Limits {
        max_database_pages: 32,
        ..Limits::default()
    };
    let mut store = initialize(root.path(), limits);
    for id in 100..1100 {
        store
            .register_tag(TagDefinition {
                id: TagId(id),
                source: SOURCE,
                kind: ValueKind::Signed,
            })
            .unwrap();
    }
    drop(store);
    let store = Engine::open(root.path(), limits).unwrap();
    assert_eq!(store.native_wal_usage().1, 32 * 4096);
    assert_eq!(
        store.tag(TagId(1099), None).unwrap().definition.kind,
        ValueKind::Signed
    );
}

#[test]
fn native_wal_limits_do_not_damage_earlier_receipts() {
    let root = tempfile::tempdir().unwrap();
    let limits = Limits {
        max_database_pages: 32,
        ..Limits::default()
    };
    let mut engine = initialize(root.path(), limits);
    let first = event("first", 1, 42);
    let receipt = engine.ingest(batch(vec![first.clone()])).unwrap();
    let text_tag = TagId(10);
    engine
        .register_tag(TagDefinition {
            id: text_tag,
            source: SOURCE,
            kind: ValueKind::Text,
        })
        .unwrap();
    let oversized_commit: Vec<_> = (0..32)
        .map(|id| NewEvent {
            tag: text_tag,
            value: Some(Value::Text("X".repeat(16_384))),
            ..event(&format!("text-{id}"), id, 0)
        })
        .collect();
    assert!(matches!(
        engine.ingest(batch(oversized_commit.clone())),
        Err(Error::Capacity(_))
    ));
    let tentative = event("tentative-group-member", 0, 3);
    assert!(matches!(
        engine.ingest_group(vec![
            batch(vec![tentative.clone()]),
            batch(oversized_commit)
        ]),
        Err(Error::Capacity(_))
    ));
    drop(engine);

    let mut recovered = Engine::open(root.path(), limits).unwrap();
    assert!(
        recovered
            .raw(
                text_tag,
                TimeRange {
                    start_ns: 0,
                    end_ns: None
                },
                100
            )
            .unwrap()
            .is_empty()
    );
    let retry = recovered.ingest(batch(vec![first])).unwrap();
    assert!(retry[0].replayed);
    assert_eq!(retry[0].position, receipt[0].position);
    assert_eq!(retry[0].received_ns, receipt[0].received_ns);
    assert!(!recovered.ingest(batch(vec![tentative])).unwrap()[0].replayed);
}

#[test]
fn history_streams_513_utc_days_at_one_cut() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = initialize(root.path(), Limits::default());
    let day = 86_400_000_000_000_i64;
    let events: Vec<_> = (0..513)
        .rev()
        .map(|n| event(&n.to_string(), n * day, n as u64))
        .collect();
    engine.ingest(batch(events.clone())).unwrap();
    engine.flush().unwrap();
    assert_eq!(engine.storage_status().unwrap().active_segments, 513);
    let range = TimeRange {
        start_ns: 0,
        end_ns: None,
    };
    let saved = engine.raw_snapshot(TAG, range, 513).unwrap();
    let first = engine.raw_page(TAG, range, 7, None).unwrap();
    assert_eq!(first.rows.len(), 7);
    assert!(first.next.is_some());
    let replay = engine.ingest(batch(events)).unwrap();
    assert!(replay.iter().all(|r| r.replayed));
    engine
        .ingest(batch(vec![event("late", day * 9 + 1, 1000)]))
        .unwrap();
    engine.flush().unwrap();
    let rest = engine.raw_page(TAG, range, 506, first.next).unwrap();
    assert!(rest.next.is_none());
    let captured = saved.execute().unwrap();
    assert_eq!(captured.len(), 513);
    for (n, row) in captured.iter().enumerate() {
        assert_eq!(row.event.value, Some(Value::Unsigned(n as u64)));
    }
    assert_eq!([first.rows, rest.rows].concat(), captured);
    assert_eq!(engine.first(TAG, range).unwrap().unwrap(), captured[0]);
    assert_eq!(engine.latest(TAG, range).unwrap().unwrap(), captured[512]);
    assert_eq!(engine.raw(TAG, range, 514).unwrap().len(), 514);
}

#[test]
fn ownership_and_format_checks_protect_existing_state() {
    let root = tempfile::tempdir().unwrap();
    assert!(Engine::open(root.path(), Limits::default()).is_err());
    let active = initialize(root.path(), Limits::default());
    assert!(matches!(
        Engine::open(root.path(), Limits::default()),
        Err(Error::Locked)
    ));
    drop(active);
    let path = root.path().join("catalogue/forgehistorian.sqlite3");
    let offline_database = rusqlite::Connection::open(&path).unwrap();
    offline_database
        .pragma_update(None, "user_version", 100)
        .unwrap();
    drop(offline_database);
    assert!(matches!(
        Engine::open(root.path(), Limits::default()),
        Err(Error::UnsupportedStore(100))
    ));

    let foreign = tempfile::tempdir().unwrap();
    let foreign_path = foreign.path().join("forgehistorian.sqlite3");
    let db = rusqlite::Connection::open(&foreign_path).unwrap();
    db.execute_batch(
        "CREATE TABLE unrelated (value TEXT); INSERT INTO unrelated VALUES ('preserve');",
    )
    .unwrap();
    drop(db);
    let before = std::fs::read(&foreign_path).unwrap();
    assert!(matches!(
        Engine::initialize(foreign.path(), Limits::default()),
        Err(Error::UnrecognizedStore)
    ));
    assert_eq!(std::fs::read(&foreign_path).unwrap(), before);
}
