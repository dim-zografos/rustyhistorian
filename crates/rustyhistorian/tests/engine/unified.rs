// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};

use rustyhistorian::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, QueryControl, SourceId,
    SourceStatus, SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const SOURCE: SourceId = SourceId(1);
const TAG: TagId = TagId(2);
const RANGE: TimeRange = TimeRange {
    start_ns: -10,
    end_ns: Some(11),
};

fn sample(id: &str, time: i64, value: Option<u64>) -> NewEvent {
    NewEvent {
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
                QualityClass::Bad
            },
            original: Some(SourceStatus {
                scheme: "synthetic".into(),
                code: 123,
                mapping_revision: 3,
            }),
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

#[test]
fn datafusion_snapshot_keeps_a_consistent_recent_and_historical_cut_during_publication() {
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("RustyHistorian λ store");
    let mut engine = setup(&state);
    let old = sample("cold", 10, Some(u64::MAX));
    let excluded = sample("upper-bound", 11, Some(99));
    write(&mut engine, vec![old.clone(), excluded]);
    engine.flush().unwrap();
    let late = sample("recent-late", -1, None);
    let equal = sample("recent-equal", 10, Some(42));
    write(&mut engine, vec![late.clone(), equal.clone()]);
    let snapshot = engine.raw_snapshot(TAG, RANGE, 10).unwrap();
    let barrier = Barrier::new(2);
    let next = sample("next", -2, Some(5));

    thread::scope(|scope| {
        let query = scope.spawn(|| {
            barrier.wait();
            snapshot.execute().unwrap()
        });
        barrier.wait();
        write(&mut engine, vec![next.clone()]);
        engine.flush().unwrap();
        let observed = query.join().unwrap();
        assert_eq!(
            observed.into_iter().map(|r| r.event).collect::<Vec<_>>(),
            [late.clone(), old.clone(), equal.clone()],
        );
    });

    let current = engine.raw(TAG, RANGE, 10).unwrap();
    let expected = [next, late, old, equal];
    assert_eq!(
        current.iter().map(|r| r.event.clone()).collect::<Vec<_>>(),
        expected
    );
    assert!(matches!(engine.raw(TAG, RANGE, 3), Err(Error::Capacity(_))));
    drop(engine);
    let reopened = Engine::open(&state, Limits::default()).unwrap();
    assert_eq!(reopened.raw(TAG, RANGE, 10).unwrap(), current);
}

#[test]
fn snapshot_budget_releases_when_snapshot_completes_or_is_dropped() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    write(&mut engine, vec![sample("recent", 1, Some(4))]);
    let mut held = (0..4)
        .map(|_| engine.raw_snapshot(TAG, RANGE, 10).unwrap())
        .collect::<Vec<_>>();
    assert!(matches!(
        engine.raw_snapshot(TAG, RANGE, 10),
        Err(Error::Capacity(_))
    ));
    assert_eq!(held.pop().unwrap().execute().unwrap().len(), 1);
    assert!(engine.raw_snapshot(TAG, RANGE, 10).is_ok());
    drop(held);
    assert!(engine.raw_snapshot(TAG, RANGE, 10).is_ok());
}

#[test]
fn expired_or_cancelled_history_releases_the_snapshot_budget() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    write(&mut engine, vec![sample("archive", 1, Some(4))]);
    engine.flush().unwrap();
    let _held: Vec<_> = (0..3)
        .map(|_| engine.raw_snapshot(TAG, RANGE, 10).unwrap())
        .collect();
    let pending = engine.raw_page_snapshot(TAG, RANGE, 10, None).unwrap();
    assert!(matches!(
        engine.raw_snapshot(TAG, RANGE, 10),
        Err(Error::Capacity(_))
    ));
    let (cancel, signal) = tokio::sync::watch::channel(false);
    assert!(matches!(
        pending.execute_with(QueryControl::until(Instant::now(), signal.clone())),
        Err(Error::QueryTimeout)
    ));

    let pending = engine.aggregate_snapshot(TAG, RANGE, 10).unwrap();
    cancel.send(true).unwrap();
    assert!(matches!(
        pending.execute_with(QueryControl::until(
            Instant::now() + Duration::from_secs(10),
            signal
        )),
        Err(Error::QueryCancelled)
    ));
    assert_eq!(engine.raw(TAG, RANGE, 10).unwrap().len(), 1);
}

#[test]
fn prepared_archive_keeps_new_commits_visible_until_the_prefix_is_published() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let archived = sample("archive-prefix", 8, Some(u64::MAX));
    write(&mut engine, vec![archived.clone()]);
    let plan = engine.plan_archive().unwrap().unwrap();
    assert!(matches!(engine.plan_archive(), Err(Error::Busy)));
    let encoder = thread::spawn(move || plan.prepare().unwrap());

    let late = sample("late-tail", -1, None);
    write(&mut engine, vec![late.clone()]);
    let snapshot = engine.raw_snapshot(TAG, RANGE, 10).unwrap();
    let prepared = encoder.join().unwrap();
    assert!(matches!(engine.flush(), Err(Error::Busy)));
    let report = engine.publish_archive(prepared).unwrap();
    assert_eq!((report.persisted_sequence, report.rows), (1, 1));
    let collected = snapshot.execute().unwrap();
    assert_eq!(collected[0].event, late);
    assert_eq!(collected[1].event, archived);
    assert_eq!(engine.raw(TAG, RANGE, 10).unwrap(), collected);
    assert_eq!(engine.flush().unwrap().persisted_sequence, 2);
    drop(engine);
    let reopened = Engine::open(directory.path(), Limits::default()).unwrap();
    assert_eq!(reopened.raw(TAG, RANGE, 10).unwrap(), collected);
}

#[test]
fn archive_catchup_waits_for_a_useful_prefix_and_keeps_recent_reads_visible() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    write(&mut engine, vec![sample("initial", 2, Some(1))]);
    engine.flush().unwrap();
    let recent = sample("visible", -1, None);
    write(&mut engine, vec![recent.clone()]);
    assert!(engine.plan_archive_backlog().unwrap().is_none());
    assert_eq!(engine.raw(TAG, RANGE, 10).unwrap()[0].event, recent);

    let additional = (0..1023)
        .map(|index| sample(&format!("queued-{index}"), 100, Some(index)))
        .collect();
    write(&mut engine, additional);
    let plan = engine.plan_archive_backlog().unwrap().unwrap();
    let report = engine.publish_archive(plan.prepare().unwrap()).unwrap();
    assert_eq!((report.rows, report.persisted_sequence), (1024, 3));
    assert!(engine.plan_archive_backlog().unwrap().is_none());
    assert_eq!(engine.raw(TAG, RANGE, 10).unwrap()[0].event, recent);
}

#[test]
fn background_plans_cross_the_manual_bound_without_overfilling_a_partition() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let other = TagId(3);
    engine
        .register_tag(TagDefinition {
            id: other,
            source: SOURCE,
            kind: ValueKind::Boolean,
        })
        .unwrap();
    let numeric: Vec<_> = (0..3000)
        .map(|index| sample(&format!("numeric-{index}"), 100, Some(index)))
        .collect();
    write(&mut engine, numeric);
    let discrete: Vec<_> = (0..2900)
        .map(|index| {
            let mut point = sample(&format!("discrete-{index}"), 100, Some(index));
            point.tag = other;
            point.value = Some(Value::Boolean(true));
            point
        })
        .collect();
    write(&mut engine, discrete);
    let residual: Vec<_> = (0..1900)
        .map(|index| sample(&format!("residual-{index}"), 2, Some(index)))
        .collect();
    write(&mut engine, residual);

    let plan = engine.plan_background_archive().unwrap().unwrap();
    let report = engine.publish_archive(plan.prepare().unwrap()).unwrap();
    assert_eq!(
        (report.rows, report.segments, report.persisted_sequence),
        (5900, 2, 2)
    );
    let before = engine.raw_page(TAG, RANGE, 2, None).unwrap();
    let plan = engine.plan_archive_backlog().unwrap().unwrap();
    let report = engine.publish_archive(plan.prepare().unwrap()).unwrap();
    assert_eq!(
        (report.rows, report.segments, report.persisted_sequence),
        (1900, 1, 3)
    );
    let archived = engine.raw_page(TAG, RANGE, 2, None).unwrap();
    assert_eq!(archived.rows, before.rows);
    assert_eq!(archived.next, before.next);
    drop(engine);
    let reopened = Engine::open(directory.path(), Limits::default()).unwrap();
    let recovered = reopened.raw_page(TAG, RANGE, 2, None).unwrap();
    assert_eq!(recovered.rows, before.rows);
    assert_eq!(recovered.next, before.next);
}

#[test]
fn a_reader_keeps_the_store_owned_after_the_writer_closes() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let observation = sample("pinned-segment", 1, Some(4));
    write(&mut engine, vec![observation.clone()]);
    engine.flush().unwrap();
    let snapshot = engine.raw_snapshot(TAG, RANGE, 10).unwrap();
    drop(engine);
    assert!(matches!(
        Engine::open(directory.path(), Limits::default()),
        Err(Error::Locked)
    ));
    assert_eq!(snapshot.execute().unwrap()[0].event, observation);
    assert!(Engine::open(directory.path(), Limits::default()).is_ok());
}

#[test]
fn native_catchup_coalesces_small_partitioned_tails_until_the_next_tick() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path());
    let discrete = TagId(3);
    engine
        .register_tag(TagDefinition {
            id: discrete,
            source: SOURCE,
            kind: ValueKind::Boolean,
        })
        .unwrap();
    for block in 0..2 {
        let events = (0..2048)
            .map(|i| {
                let mut row = sample(&format!("part-{block}-{i}"), 1, Some(i));
                if i % 2 == 0 {
                    row.tag = discrete;
                    row.value = Some(Value::Boolean(true));
                }
                row
            })
            .collect();
        write(&mut engine, events);
        if block == 0 {
            assert!(engine.plan_archive_backlog().unwrap().is_none());
            assert!(engine.plan_background_archive().unwrap().is_some());
        }
    }
    let before = engine.raw(TAG, RANGE, 4096).unwrap();
    let flags = engine.raw(discrete, RANGE, 4096).unwrap();
    assert_eq!((before.len(), flags.len()), (2048, 2048));
    let plan = engine.plan_archive_backlog().unwrap().unwrap();
    let report = engine.publish_archive(plan.prepare().unwrap()).unwrap();
    assert_eq!((report.rows, report.segments), (4096, 2));
    drop(engine);
    let reopened = Engine::open(directory.path(), Limits::default()).unwrap();
    assert_eq!(reopened.raw(TAG, RANGE, 4096).unwrap(), before);
    assert_eq!(reopened.raw(discrete, RANGE, 4096).unwrap(), flags);
}
