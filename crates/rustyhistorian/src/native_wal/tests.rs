// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    io::{Seek, SeekFrom, Write},
    path::Path,
};

use super::WAL;
use crate::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, Receipt, SourceId, SourceTime,
    TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const RANGE: TimeRange = TimeRange {
    start_ns: 0,
    end_ns: Some(4),
};
const SEGMENT: &str = "00000000000000000001.rhw";

fn batch(id: &str, tag: i64, instant: i64, value: Value) -> Batch {
    Batch {
        source: SourceId(1),
        epoch: 1,
        events: vec![NewEvent {
            tag: TagId(tag),
            event_id: id.into(),
            value: Some(value),
            event_time: SourceTime {
                unix_nanos: instant,
                precision: 9,
                offset_minutes: None,
            },
            quality: Quality {
                class: QualityClass::Good,
                original: None,
            },
        }],
    }
}

fn setup(root: &Path, limits: Limits) -> Engine {
    let mut store = Engine::initialize(root, limits).unwrap();
    store.register_source(SourceId(1), 1).unwrap();
    for (index, kind) in [
        ValueKind::Unsigned,
        ValueKind::Signed,
        ValueKind::Float,
        ValueKind::Boolean,
        ValueKind::Text,
    ]
    .into_iter()
    .enumerate()
    {
        store
            .register_tag(TagDefinition {
                id: TagId(index as i64 + 1),
                source: SourceId(1),
                kind,
            })
            .unwrap();
    }
    store
}

fn append(store: &mut Engine, batch: Batch) -> Receipt {
    store
        .ingest_group(vec![batch])
        .unwrap()
        .remove(0)
        .unwrap()
        .remove(0)
}

#[test]
fn incomplete_data_and_witness_tails_are_resolved_without_losing_receipts() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("candidate");
    let limits = Limits::default();
    let mut store = setup(&state, limits);
    let one = batch("first", 1, 1, Value::Unsigned(u64::MAX));
    let first = append(&mut store, one.clone());
    drop(store);

    let segment = state.join(WAL).join(SEGMENT);
    let length = fs::metadata(&segment).unwrap().len();
    fs::OpenOptions::new()
        .append(true)
        .open(&segment)
        .unwrap()
        .write_all(b"RHW2\x80\x00\x00\x00\x01")
        .unwrap();
    let mut store = Engine::open(&state, limits).unwrap();
    assert_eq!(fs::metadata(segment).unwrap().len(), length);
    assert_eq!(append(&mut store, one).position, first.position);
    let two = batch("second", 1, 2, Value::Unsigned(1));
    let second = append(&mut store, two.clone());
    drop(store);

    let witness = state.join(WAL).join("commits.rhi");
    let original = fs::read(&witness).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&witness)
        .unwrap()
        .set_len(original.len() as u64 - 17)
        .unwrap();
    let mut store = Engine::open(&state, limits).unwrap();
    assert_eq!(fs::read(witness).unwrap(), original);
    assert_eq!(store.raw(TagId(1), RANGE, 4).unwrap().len(), 2);
    assert_eq!(
        append(&mut store, two),
        Receipt {
            replayed: true,
            ..second
        }
    );
}

#[test]
fn acknowledged_frame_corruption_truncation_and_missing_files_are_explicit_errors() {
    for (name, offset) in [
        (SEGMENT, Some(0)),
        (SEGMENT, Some(56)),
        (SEGMENT, None),
        ("commits.rhi", Some(77)),
        ("commits.rhi", None),
    ] {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("candidate");
        let mut store = setup(&state, Limits::default());
        append(&mut store, batch("first", 1, 1, Value::Unsigned(7)));
        drop(store);
        let path = state.join(WAL).join(name);
        if let Some(offset) = offset {
            let current = fs::read(&path).unwrap()[offset as usize];
            let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.seek(SeekFrom::Start(offset)).unwrap();
            file.write_all(&[current ^ 0x40]).unwrap();
        } else if name == SEGMENT {
            let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_len(file.metadata().unwrap().len() - 1).unwrap();
        } else {
            fs::rename(&path, path.with_extension("withheld")).unwrap();
        }
        assert!(matches!(
            Engine::open(&state, Limits::default()),
            Err(Error::Integrity(_))
        ));
    }
}

#[test]
fn storage_limit_rejects_the_whole_group_before_appending() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("candidate");
    let limits = Limits {
        max_database_pages: 32,
        ..Limits::default()
    };
    let mut store = setup(&state, limits);
    let first = batch("first", 1, 1, Value::Unsigned(7));
    let receipt = append(&mut store, first.clone());
    let stats = store.journal_stats().unwrap();
    let mut large = batch("large", 5, 2, Value::Text("x".repeat(16_384)));
    let example = large.events[0].clone();
    large.events = (0..32)
        .map(|id| NewEvent {
            event_id: format!("large-{id}"),
            event_time: SourceTime {
                unix_nanos: id + 2,
                ..example.event_time
            },
            ..example.clone()
        })
        .collect();
    assert!(matches!(
        store.ingest_group(vec![batch("tentative", 1, 2, Value::Unsigned(1)), large]),
        Err(Error::Capacity(_))
    ));
    assert_eq!(store.journal_stats().unwrap().bytes, stats.bytes);
    assert_eq!(
        append(&mut store, first),
        Receipt {
            replayed: true,
            ..receipt
        }
    );
    assert_eq!(store.raw(TagId(1), RANGE, 4).unwrap().len(), 1);
}

#[test]
fn native_wal_recovers_all_wire_value_kinds_exactly() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("candidate");
    let limits = Limits::default();
    let mut store = setup(&state, limits);
    let values = [
        Value::Unsigned(u64::MAX),
        Value::Signed(i64::MIN),
        Value::Float(-0.0),
        Value::Boolean(true),
        Value::Text("contact λ\0closed".into()),
    ];
    for (index, value) in values.iter().enumerate() {
        append(
            &mut store,
            batch(
                &format!("sample-{index}"),
                index as i64 + 1,
                2,
                value.clone(),
            ),
        );
    }
    drop(store);
    let store = Engine::open(&state, limits).unwrap();
    for (index, value) in values.into_iter().enumerate() {
        let read = store
            .raw(TagId(index as i64 + 1), RANGE, 4)
            .unwrap()
            .remove(0);
        assert_eq!(read.event.value, Some(value));
    }
}

#[test]
fn shared_engine_keeps_a_disjoint_snapshot_and_retries_across_native_publication() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("native");
    drop(setup(&state, Limits::default()));
    let mut engine = Engine::open(&state, Limits::default()).unwrap();
    let first = batch("stored", 1, 2, Value::Unsigned(9));
    let original = engine.ingest(first.clone()).unwrap().remove(0);
    let read = engine.raw_snapshot(TagId(1), RANGE, 4).unwrap();
    let archive = engine.plan_archive().unwrap().unwrap().prepare().unwrap();
    engine
        .ingest(batch("late", 1, 0, Value::Unsigned(8)))
        .unwrap();
    assert_eq!(engine.publish_archive(archive).unwrap().rows, 1);
    let cut = read.execute().unwrap();
    assert_eq!(cut.len(), 1);
    assert_eq!(cut[0].position, original.position);
    let expected = engine.raw(TagId(1), RANGE, 4).unwrap();
    assert_eq!(expected.len(), 2);
    assert_eq!(expected[0].event.event_id, "late");
    assert_eq!(
        engine.event(SourceId(1), 1, "stored").unwrap(),
        Some(cut[0].clone())
    );
    drop(engine);
    let mut engine = Engine::open(&state, Limits::default()).unwrap();
    assert_eq!(engine.raw(TagId(1), RANGE, 4).unwrap(), expected);
    assert_eq!(
        engine.ingest(first).unwrap()[0],
        Receipt {
            replayed: true,
            ..original
        }
    );
    assert_eq!(engine.storage_status().unwrap().journal_events, 2);
}

#[test]
fn native_online_backup_owns_a_cut_across_archive_reclaim_and_new_writes() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("state");
    let backup = lab.path().join("backup");
    let copy = lab.path().join("restored");
    let limits = Limits::default();
    drop(setup(&state, limits));
    let mut engine = Engine::open_native(&state, limits, 1, false).unwrap();
    let first = batch("old", 1, 0, Value::Unsigned(33));
    let receipt = engine.ingest(first.clone()).unwrap().remove(0);
    engine.flush().unwrap();
    engine
        .ingest(batch("live", 1, 2, Value::Unsigned(7)))
        .unwrap();
    let expected = engine.raw(TagId(1), RANGE, 4).unwrap();
    let cut = engine.storage_status().unwrap();
    let plan = engine.capture_backup(&backup).unwrap();
    engine
        .ingest(batch("later", 1, 3, Value::Unsigned(5)))
        .unwrap();
    engine.flush().unwrap();
    engine.advance_retention(1).unwrap();
    assert_eq!(engine.reclaim_expired().unwrap().expired_rows, 1);
    assert_eq!(engine.collect_retired().unwrap(), 0);
    let report = plan.complete().unwrap();
    assert_eq!(report.storage, cut);
    assert_eq!(Engine::restore(&backup, &copy, limits).unwrap(), report);
    let mut restored = Engine::open(&copy, limits).unwrap();
    assert_eq!(restored.backend(), crate::MeasurementBackend::Native);
    assert_eq!(restored.raw(TagId(1), RANGE, 4).unwrap(), expected);
    assert_eq!(
        restored.ingest(first.clone()).unwrap()[0],
        Receipt {
            replayed: true,
            ..receipt.clone()
        }
    );
    drop(engine);
    let mut reopened = Engine::open(&state, limits).unwrap();
    assert!(matches!(
        reopened.ingest(first),
        Err(Error::OutsideRetention(_))
    ));
    assert_eq!(reopened.storage_status().unwrap().expired_identities, 1);
    assert_eq!(
        reopened
            .latest(
                TagId(1),
                TimeRange {
                    start_ns: 1,
                    ..RANGE
                }
            )
            .unwrap()
            .unwrap()
            .event
            .event_id,
        "later"
    );
}

#[test]
fn damaged_prepared_archive_cannot_retire_the_only_wal_copy() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let mut store = setup(&state, Limits::default());
    append(&mut store, batch("observed", 1, 2, Value::Unsigned(9)));
    let engine = &mut store;
    let prepared = engine.plan_archive().unwrap().unwrap().prepare().unwrap();
    let dir = state.join(super::CATALOGUE).join("segments");
    let file = fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
    fs::write(file, b"damaged").unwrap();
    assert!(matches!(
        engine.publish_archive(prepared),
        Err(Error::Integrity(_))
    ));
    assert_eq!(engine.storage_status().unwrap().archived_sequence, 0);
    drop(store);
    let mut reopened = Engine::open(&state, Limits::default()).unwrap();
    assert_eq!(reopened.raw(TagId(1), RANGE, 2).unwrap().len(), 1);
    reopened.flush().unwrap();
    assert!(!state.join(WAL).join(SEGMENT).exists());
}

#[test]
fn native_compaction_and_expiry_keep_pinned_cuts_and_revision_aware_retries() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let mut store = setup(&state, Limits::default());
    let engine = &mut store;
    let old = batch("expired", 1, 0, Value::Unsigned(88));
    let live = batch("live", 1, 2, Value::Unsigned(22));
    let _receipt = engine.ingest(old.clone()).unwrap().remove(0);
    engine.flush().unwrap();
    engine
        .update_tag(
            TagId(1),
            1,
            crate::TagMetadata {
                name: "west".into(),
                description: None,
                engineering_unit: None,
            },
        )
        .unwrap();
    engine.ingest(live.clone()).unwrap();
    let page = engine.raw_page(TagId(1), RANGE, 1, None).unwrap();
    engine.flush().unwrap();
    let pinned = engine.raw_snapshot(TagId(1), RANGE, 5).unwrap();
    assert_eq!(engine.compact_segments().unwrap().unwrap().rows, 2);
    engine
        .ingest(batch("late", 1, 1, Value::Unsigned(9)))
        .unwrap();
    let next = engine
        .raw_page(TagId(1), RANGE, 1, Some(page.next.unwrap()))
        .unwrap();
    assert_eq!(next.rows[0].event.event_id, "live");
    assert_eq!(next.rows[0].metadata_revision, 2);
    engine.advance_retention(1).unwrap();
    assert_eq!(engine.reclaim_expired().unwrap().expired_rows, 1);
    assert_eq!(engine.collect_retired().unwrap(), 0);
    assert_eq!(pinned.execute().unwrap().len(), 2);
    assert_eq!(engine.collect_retired().unwrap(), 3);
    engine.retire_tag(TagId(1), 2).unwrap();
    assert!(matches!(
        engine.ingest(batch("retired", 1, 3, Value::Unsigned(9))),
        Err(Error::TagRetired(_))
    ));
    drop(store);
    let mut engine = Engine::open(&state, Limits::default()).unwrap();
    assert!(matches!(
        engine.ingest(old),
        Err(Error::OutsideRetention(_))
    ));
    assert!(engine.ingest(live).unwrap()[0].replayed);
    let range = TimeRange {
        start_ns: 1,
        ..RANGE
    };
    assert_eq!(engine.raw(TagId(1), range, 3).unwrap().len(), 2);
    assert_eq!(
        engine
            .first(TagId(1), range)
            .unwrap()
            .unwrap()
            .event
            .event_id,
        "late"
    );
}

#[test]
fn checkpoint_in_the_middle_of_a_group_replays_only_uncovered_positions() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let mut store = setup(&state, Limits::default());
    let mut prefix = batch("first", 1, 1, Value::Unsigned(9));
    let event = prefix.events[0].clone();
    prefix.events = (0..crate::MAX_BATCH_ROWS)
        .map(|id| NewEvent {
            event_id: format!("prefix-{id}"),
            event_time: SourceTime {
                unix_nanos: 10 + id as i64,
                ..event.event_time
            },
            ..event.clone()
        })
        .collect();
    let suffix = batch("suffix", 1, 2, Value::Unsigned(5));
    let receipts = store
        .ingest_group(vec![prefix.clone(), suffix.clone()])
        .unwrap();
    assert_eq!(store.flush().unwrap().rows, crate::MAX_BATCH_ROWS);
    drop(store);
    let mut engine = Engine::open(&state, Limits::default()).unwrap();
    let status = engine.storage_status().unwrap();
    assert_eq!(
        (
            status.archived_sequence,
            status.committed_sequence,
            status.journal_events
        ),
        (1, 2, 4097)
    );
    assert_eq!(
        engine
            .latest(TagId(1), RANGE)
            .unwrap()
            .unwrap()
            .event
            .event_id,
        "suffix"
    );
    for (batch, expected) in [prefix, suffix].into_iter().zip(receipts) {
        let got = engine.ingest(batch).unwrap();
        let mut expected = expected.unwrap();
        for row in &mut expected {
            row.replayed = true;
        }
        assert_eq!(got, expected);
    }
    assert_eq!(engine.flush().unwrap().rows, 1);
}

#[test]
fn a_corrupt_native_wal_cannot_be_published_as_a_successful_backup() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let mut store = setup(&state, Limits::default());
    append(&mut store, batch("one", 1, 1, Value::Unsigned(1)));
    let segment = state.join(WAL).join(SEGMENT);
    let mut bytes = fs::read(&segment).unwrap();
    bytes[70] ^= 1;
    let mut file = fs::OpenOptions::new().write(true).open(segment).unwrap();
    file.write_all(&bytes).unwrap();
    file.sync_all().unwrap();
    let backup = lab.path().join("backup");
    let result = store
        .capture_backup(&backup)
        .and_then(|plan| plan.complete());
    assert!(matches!(result, Err(Error::Integrity(_))));
    assert!(!backup.join("manifest.json").exists());
}

#[test]
fn archive_has_no_receipt_btrees_and_rejects_damaged_row_accounting() {
    let lab = tempfile::tempdir().unwrap();
    let mut store = setup(lab.path(), Limits::default());
    append(&mut store, batch("archived", 1, 1, Value::Unsigned(1)));
    let e = &mut store;
    e.flush().unwrap();
    let tables: i64 = e
        .connection
        .query_one(
            "SELECT count(*) FROM sqlite_schema WHERE name IN ('expired_events','journal_events')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
    e.connection
        .execute("UPDATE journal_state SET events=0", [])
        .unwrap();
    drop(store);
    assert!(matches!(
        Engine::open(lab.path(), Limits::default()),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn scheduled_expiry_batches_only_wholly_covered_files_and_rejects_stale_retries() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let mut store = setup(&state, Limits::default());
    let engine = &mut store;
    let mut original = Vec::new();
    for index in 0..5 {
        let input = batch(&format!("old-{index}"), 1, 0, Value::Unsigned(index));
        original.push((
            engine.import_original(input.clone()).unwrap().remove(0),
            input,
        ));
        engine.flush().unwrap();
    }
    engine
        .ingest(batch("keep", 1, 2, Value::Unsigned(3)))
        .unwrap();
    engine
        .ingest(batch("mixed", 1, 1, Value::Unsigned(5)))
        .unwrap();
    engine.flush().unwrap();
    engine.advance_retention(2).unwrap();
    let result = engine.reclaim_background().unwrap();
    assert_eq!((result.expired_rows, result.retired_segments), (5, 5));
    assert_eq!(engine.pending_expiration().unwrap(), 1);
    assert_eq!(engine.reclaim_background().unwrap().expired_rows, 1);
    drop(store);
    let mut engine = Engine::open(&state, Limits::default()).unwrap();
    for (_receipt, input) in original {
        assert!(matches!(
            engine.import_original(input),
            Err(Error::OutsideRetention(_))
        ));
    }
    assert!(engine.event(SourceId(1), 1, "keep").unwrap().is_some());
    assert_eq!(engine.storage_status().unwrap().expired_identities, 6);
}

#[test]
fn native_catalogue_reapplies_the_bounded_cache_target_with_full_sync_on_reopen() {
    fn check(engine: Engine) {
        let read = |key| {
            engine
                .connection
                .pragma_query_value(None, key, |r| r.get::<_, i64>(0))
                .unwrap()
        };
        assert_eq!(read("synchronous"), 2);
        assert_eq!(read("wal_autocheckpoint"), 512);
        assert_eq!(read("cache_size"), -16_384);
    }
    let dir = tempfile::tempdir().unwrap();
    check(Engine::initialize(dir.path(), Limits::default()).unwrap());
    check(Engine::open(dir.path(), Limits::default()).unwrap());
}

#[test]
fn native_backup_defers_compaction_without_pinning_the_live_sqlite_wal() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("source");
    let backup = lab.path().join("backup");
    let limits = Limits::default();
    drop(setup(&state, limits));
    let mut store = Engine::open(&state, limits).unwrap();
    store
        .ingest(batch("before", 1, 0, Value::Unsigned(4)))
        .unwrap();
    store.flush().unwrap();
    let cut = store.storage_status().unwrap();
    let plan = store.capture_backup(&backup).unwrap();
    assert!(!backup.join(crate::journal::FILE_NAME).exists());
    assert!(!backup.join("manifest.json").exists());
    store
        .ingest(batch("after", 1, 3, Value::Unsigned(7)))
        .unwrap();
    store.flush().unwrap();
    let checkpoint: i64 = store
        .connection
        .query_one("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .unwrap();
    assert_eq!(checkpoint, 0);
    assert_eq!(plan.complete().unwrap().storage, cut);
    assert!(backup.join(crate::journal::FILE_NAME).is_file());
    assert_eq!(
        Engine::restore(&backup, &lab.path().join("restore"), limits)
            .unwrap()
            .storage,
        cut
    );
}

#[test]
fn native_backup_never_exposes_uncompacted_pages_or_overwrites_a_damaged_target() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("source");
    drop(setup(&state, Limits::default()));
    let store = Engine::open(&state, Limits::default()).unwrap();
    let backup = lab.path().join("backup");
    let plan = store.capture_backup(&backup).unwrap();
    assert!(backup.join("wal").is_dir());
    assert_eq!(fs::read_dir(&backup).unwrap().count(), 1);
    let path = backup.join(crate::journal::FILE_NAME);
    fs::write(&path, b"partial").unwrap();
    assert!(plan.complete().is_err());
    assert_eq!(fs::read(path).unwrap(), b"partial");
    assert!(!backup.join("manifest.json").exists());
    let abandoned = lab.path().join("abandoned");
    drop(store.capture_backup(&abandoned).unwrap());
    assert!(!abandoned.join(crate::journal::FILE_NAME).exists());
    assert!(!abandoned.join("manifest.json").exists());
}

#[test]
fn startup_scan_tolerates_files_collected_between_bounded_passes() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let mut store = setup(&state, Limits::default());
    // One segment beyond the 32-entry startup scan budget.
    let mut receipts = Vec::new();
    for i in 0..33 {
        let input = batch(&format!("old-{i}"), 1, 0, Value::Unsigned(i));
        receipts.push((
            input.clone(),
            store.import_original(input).unwrap().remove(0),
        ));
        store.flush().unwrap();
    }
    drop(store);
    let mut engine = Engine::open(&state, Limits::default()).unwrap();
    assert_eq!(engine.storage_status().unwrap().active_segments, 33);
    assert_eq!(engine.collect_unreferenced().unwrap(), 0);
    engine.advance_retention(1).unwrap();
    for expected in [12, 12, 9] {
        assert_eq!(engine.reclaim_background().unwrap().expired_rows, expected);
    }
    assert_eq!(engine.collect_retired().unwrap(), 32);
    assert_eq!(engine.collect_retired().unwrap(), 1);
    // ReadDir may still have the deleted entry buffered. It is not an orphan.
    assert_eq!(engine.collect_unreferenced().unwrap(), 0);
    assert_eq!(engine.collect_unreferenced().unwrap(), 0);
    let storage = engine.storage_status().unwrap();
    assert_eq!(storage.expired_identities, 33);
    assert_eq!((storage.active_segments, storage.retired_segments), (0, 0));
    drop(engine);
    let mut reopened = Engine::open(&state, Limits::default()).unwrap();
    for (input, _original) in receipts {
        assert!(matches!(
            reopened.import_original(input),
            Err(Error::OutsideRetention(_))
        ));
    }
}

fn witness_len(root: &Path) -> u64 {
    fs::metadata(root.join(WAL).join("commits.rhi"))
        .unwrap()
        .len()
}

#[test]
fn bounded_witness_preserves_active_suffix_and_versioned_backups() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let limits = Limits::default();
    drop(setup(&state, limits));
    let mut store = Engine::open_native(&state, limits, 1, false).unwrap();
    let original = batch("sensor", 1, 1, Value::Unsigned(1));
    let first = append(&mut store, original.clone());
    append(&mut store, batch("late", 1, 0, Value::Unsigned(3)));
    let plan = store.plan_archive().unwrap().unwrap().prepare().unwrap();
    let correction = crate::Correction {
        expected_sequence: 2,
        actor: "editor".into(),
        reason: "test".into(),
        end_ns: Some(3),
    };
    let fix = batch("fix", 1, 1, Value::Unsigned(10));
    let revision = store
        .correct(fix.clone(), correction.clone())
        .unwrap()
        .remove(0);
    store.publish_archive(plan).unwrap();
    assert_eq!(witness_len(&state), 48 + 2 * 56);
    let package = lab.path().join("package");
    let backup = store.capture_backup(&package).unwrap();
    store.flush().unwrap();
    assert_eq!(witness_len(&state), 104);
    store.advance_retention(1).unwrap();
    while store.reclaim_expired().unwrap().expired_rows > 0 {}
    backup.complete().unwrap();
    drop(store);
    let copy = lab.path().join("restored");
    Engine::restore(&package, &copy, limits).unwrap();
    for root in [&state, &copy] {
        let mut engine = Engine::open(root, limits).unwrap();
        let range = TimeRange {
            start_ns: 1,
            end_ns: Some(3),
        };
        let retry = append(&mut engine, original.clone());
        assert_eq!(
            retry,
            Receipt {
                replayed: true,
                ..first.clone()
            }
        );
        assert_eq!(
            engine.correct(fix.clone(), correction.clone()).unwrap()[0],
            Receipt {
                replayed: true,
                ..revision.clone()
            }
        );
        assert_eq!(
            engine.raw(TagId(1), range, 2).unwrap()[0].position,
            revision.position
        );
        assert_eq!(
            engine
                .raw_version(TagId(1), range, 2, crate::HistoryVersion::Original)
                .unwrap()[0]
                .position,
            first.position
        );
        engine.flush().unwrap();
        assert_eq!(witness_len(root), 104);
    }
}

#[test]
fn bounded_witness_repeated_rotations_and_expiry_do_not_retain_old_groups() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    let limits = Limits::default();
    let mut store = setup(&state, limits);
    for pass in 0..32 {
        for n in 0..8 {
            let time = pass * 8 + n;
            append(
                &mut store,
                batch("event", 1, time, Value::Unsigned(time as u64)),
            );
        }
        store.flush().unwrap();
        store.advance_retention(pass * 8).unwrap();
        while store.reclaim_expired().unwrap().expired_rows > 0 {}
        store.collect_retired().unwrap();
        assert_eq!(witness_len(&state), 104);
        assert_eq!(store.native_wal_usage().0, 152);
        drop(store);
        store = Engine::open(&state, limits).unwrap();
        assert_eq!(store.committed_sequence(), (pass + 1) * 8);
        assert_eq!(store.storage_status().unwrap().journal_events, 8);
    }
}

#[test]
fn bounded_witness_invalid_anchor_never_promotes_a_staged_witness() {
    for length in [0, 48, 103, 104] {
        let lab = tempfile::tempdir().unwrap();
        let root = lab.path().join("live");
        let mut store = setup(&root, Limits::default());
        for i in 0..3 {
            append(
                &mut store,
                batch("reading", 1, i, Value::Unsigned(i as u64)),
            );
            store.flush().unwrap();
        }
        drop(store);
        let witness = root.join(WAL).join("commits.rhi");
        let pending = root.join(WAL).join("commits.rhi.next");
        fs::copy(&witness, &pending).unwrap();
        let mut bytes = fs::read(&witness).unwrap();
        bytes[60] ^= 1;
        bytes.truncate(length);
        fs::write(&witness, bytes).unwrap();
        assert!(matches!(
            Engine::open(&root, Limits::default()),
            Err(Error::Integrity(_))
        ));
        assert!(pending.is_file());
    }
}

#[test]
fn bounded_witness_offsets_survive_a_deferred_trim_and_multiple_sealed_segments() {
    let lab = tempfile::tempdir().unwrap();
    let root = lab.path().join("live");
    let limits = Limits::default();
    drop(setup(&root, limits));
    let mut store = Engine::open_native(&root, limits, 1, false).unwrap();
    for i in 0..2 {
        append(
            &mut store,
            batch("reading", 1, i, Value::Unsigned(i as u64)),
        );
    }
    let prefix = store.plan_archive().unwrap().unwrap().prepare().unwrap();
    for i in 2..6 {
        append(
            &mut store,
            batch("reading", 1, i, Value::Unsigned(i as u64)),
        );
    }
    store.publish_archive(prefix).unwrap();
    assert_eq!(witness_len(&root), 48 + 6 * 56);
    drop(store);
    let mut store = Engine::open_native(&root, limits, 1, false).unwrap();
    let prefix = store.plan_archive().unwrap().unwrap().prepare().unwrap();
    for i in 6..9 {
        append(
            &mut store,
            batch("reading", 1, i, Value::Unsigned(i as u64)),
        );
    }
    store.publish_archive(prefix).unwrap();
    assert_eq!(witness_len(&root), 48 + 4 * 56);
    let prefix = store.plan_archive().unwrap().unwrap().prepare().unwrap();
    append(&mut store, batch("reading", 1, 9, Value::Unsigned(9)));
    store.publish_archive(prefix).unwrap();
    assert_eq!(witness_len(&root), 160);
    drop(store);
    let mut store = Engine::open(&root, limits).unwrap();
    for i in 0..10 {
        assert!(
            append(
                &mut store,
                batch("reading", 1, i, Value::Unsigned(i as u64))
            )
            .replayed
        );
    }
    store.flush().unwrap();
    assert_eq!(witness_len(&root), 104);
}
