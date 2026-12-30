// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    env,
    io::{BufRead, BufReader, Write, stdout},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use crate::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, SourceId, SourceTime,
    TagDefinition, TagId, TagMetadata, TimeRange, Value, ValueKind,
};

const ROOT: &str = "RUSTYHISTORIAN_TEST_RECOVERY_ROOT";
const CHECKPOINT: &str = "RUSTYHISTORIAN_TEST_RECOVERY_CHECKPOINT";
const TAG: TagId = TagId(1);
const SOURCE: SourceId = SourceId(1);
const RANGE: TimeRange = TimeRange {
    start_ns: 0,
    end_ns: Some(3),
};

pub(crate) fn checkpoint(stage: &str) {
    if env::var(CHECKPOINT).as_deref() == Ok(stage) {
        let mut output = stdout().lock();
        writeln!(output, "RUSTYHISTORIAN_CHECKPOINT {stage}").unwrap();
        output.flush().unwrap();
        loop {
            thread::park();
        }
    }
}

pub(crate) fn io_fault(stage: &str, kind: std::io::ErrorKind) -> Result<(), Error> {
    if env::var(CHECKPOINT).as_deref() == Ok(stage) {
        Err(std::io::Error::new(kind, "injected filesystem I/O failure").into())
    } else {
        Ok(())
    }
}

fn batch(id: &str, time: i64) -> Batch {
    Batch {
        source: SOURCE,
        epoch: 1,
        events: vec![NewEvent {
            tag: TAG,
            event_id: id.into(),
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
        }],
    }
}

#[test]
fn worker() {
    let Some(root) = env::var_os(ROOT) else {
        return;
    };
    let root = PathBuf::from(root);
    let stage = env::var(CHECKPOINT);
    if let Ok(stage) = &stage
        && stage.starts_with("outbox_")
    {
        let mut sender = crate::outbox::Outbox::open(&root, 8192).unwrap();
        sender.enqueue(&batch("second", 2)).unwrap();
        panic!("sender missed injected interruption");
    }
    if let Ok(stage) = &stage
        && stage.starts_with("native_")
    {
        native_wal_worker(&root, stage);
        return;
    }
    if let Ok(stage) = &stage
        && stage.starts_with("witness_")
    {
        let mut engine = Engine::open_native(&root, Limits::default(), 1, false).unwrap();
        let prepared = engine.plan_archive().unwrap().unwrap().prepare().unwrap();
        engine.ingest(batch("live", 2)).unwrap();
        let failure = engine.publish_archive(prepared).unwrap_err();
        match stage.as_str() {
            "witness_stage_full" => assert!(matches!(failure, Error::DiskFull)),
            "witness_stage_sync" | "witness_directory_sync" => {
                assert!(matches!(failure, Error::Io(_)))
            }
            _ => panic!("missing replacement interruption"),
        }
        assert!(!engine.native_wal_usage().3);
        assert!(engine.ingest(batch("more", 3)).is_err());
        assert!(
            engine
                .capture_backup(&root.with_file_name("must-not-copy"))
                .is_err()
        );
        return;
    }
    if stage.as_deref() == Ok("before_restore_publication") {
        let parent = root.parent().unwrap();
        Engine::restore(
            &parent.join("backup"),
            &parent.join("restored"),
            Limits::default(),
        )
        .unwrap();
        panic!("worker did not encounter the restore checkpoint");
    }
    let mut engine = Engine::open(&root, Limits::default()).unwrap();
    match stage.as_deref() {
        Ok("live_intent" | "live_published") => {
            engine.ingest_live(live_request()).unwrap();
        }
        Ok("archive_sync_error") => {
            assert!(matches!(engine.flush(), Err(Error::Io(_))));
            return;
        }
        Ok("archive_disk_full") => {
            assert!(matches!(engine.flush(), Err(Error::DiskFull)));
            return;
        }
        Ok(
            "unpublished_segment"
            | "before_catalogue"
            | "after_catalogue"
            | "inside_native_checkpoint"
            | "before_wal_unlink"
            | "after_wal_unlink",
        ) => {
            engine.flush().unwrap();
        }
        Ok("inside_native_expiry" | "after_native_expiry") => {
            engine.reclaim_background().unwrap();
        }
        Ok("before_compact_commit" | "after_compact_commit" | "daily_staged") => {
            engine.compact_segments().unwrap();
        }
        Ok("before_tag_update") => {
            engine.update_tag(TAG, 1, revised_tag()).unwrap();
        }
        Ok("before_retention_commit" | "after_retention_commit") => {
            engine.reclaim_expired().unwrap();
        }
        Ok("retired_unlinked") => {
            engine.collect_retired().unwrap();
        }
        Ok("before_backup_manifest") => {
            engine
                .capture_backup(&root.with_file_name("interrupted-backup"))
                .unwrap()
                .complete()
                .unwrap();
        }
        Ok("before_group_commit" | "after_group_commit") => {
            engine
                .ingest_group(vec![batch("group-current", 2), batch("group-late", 0)])
                .unwrap();
        }
        _ => {
            engine.ingest(batch("interrupted", 2)).unwrap();
        }
    }
    panic!("worker did not encounter the requested checkpoint");
}

fn native_wal_worker(root: &Path, stage: &str) {
    if stage == "native_recovery_witness_error" {
        assert!(matches!(
            Engine::open(root, Limits::default()),
            Err(Error::Io(_))
        ));
        return;
    }
    let mut journal = Engine::open_native(root, Limits::default(), 1, false).unwrap();
    match env::var("RUSTYHISTORIAN_TEST_WRITE").as_deref() {
        Ok("import") => {
            journal.import_original(colliding_import()).unwrap();
            panic!("import did not reach requested checkpoint");
        }
        Ok(kind @ ("point" | "span")) => {
            let (changes, edit) = revision_request(kind);
            journal.correct(changes, edit).unwrap();
            panic!("correction did not reach requested checkpoint");
        }
        Ok("group") | Err(_) => {}
        _ => panic!("unknown recovery fixture"),
    }
    let result = journal.ingest_group(vec![batch("native-current", 2), batch("native-late", 0)]);
    match stage {
        "native_space_reserve" => {
            assert!(matches!(result, Err(Error::DiskFull)));
            assert_eq!(journal.raw(TAG, RANGE, 4).unwrap().len(), 1);
            assert!(journal.ingest(batch("observed", 1)).unwrap()[0].replayed);
            assert!(matches!(
                journal.ingest(batch("new", 2)),
                Err(Error::DiskFull)
            ));
            return;
        }
        "native_wal_error" | "native_witness_error" => assert!(matches!(result, Err(Error::Io(_)))),
        "native_wal_disk_full" => assert!(matches!(result, Err(Error::DiskFull))),
        _ => panic!("worker did not encounter the requested native journal checkpoint: {stage}"),
    }
    assert_eq!(journal.raw(TAG, RANGE, 4).unwrap().len(), 1);
    assert!(matches!(
        journal.ingest_group(vec![batch("blocked", 1)]),
        Err(Error::Integrity(_))
    ));
}

#[test]
fn native_wal_recovers_rotation_and_both_phases_of_the_commit() {
    for (stage, committed) in [
        ("native_after_rotation", false),
        ("native_after_data_sync", true),
        ("native_before_witness_sync", true),
        ("native_after_witness_sync", true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("candidate");
        let first = seed_native(&state);
        interrupt_at(&state, stage);
        let mut recovered = Engine::open(&state, Limits::default()).unwrap();
        let cut = recovered.raw(TAG, RANGE, 4).unwrap();
        assert_eq!(cut.len(), if committed { 3 } else { 1 }, "{stage}");
        assert!(
            cut.iter()
                .any(|row| row.position == first.position && row.received_ns == first.received_ns)
        );
        let results = recovered
            .ingest_group(vec![batch("native-current", 2), batch("native-late", 0)])
            .unwrap();
        for (index, result) in results.into_iter().enumerate() {
            let receipt = result.unwrap().remove(0);
            assert_eq!(receipt.replayed, committed, "{stage}");
            assert_eq!(
                receipt.position.sequence,
                first.position.sequence + index as i64 + 1
            );
        }
        drop(recovered);
        let recovered = Engine::open(&state, Limits::default()).unwrap();
        assert_eq!(recovered.raw(TAG, RANGE, 4).unwrap().len(), 3);
    }
}

#[test]
fn native_wal_does_not_publish_a_failed_sync_or_disk_full_as_success() {
    for stage in [
        "native_space_reserve",
        "native_wal_error",
        "native_wal_disk_full",
        "native_witness_error",
    ] {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("candidate");
        let first = seed_native(&state);
        let result = Command::new(env::current_exe().unwrap())
            .args(["--exact", "recovery_tests::worker", "--nocapture"])
            .env(ROOT, &state)
            .env(CHECKPOINT, stage)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
        let mut recovered = Engine::open(&state, Limits::default()).unwrap();
        let replay = recovered
            .ingest_group(vec![batch("observed", 1)])
            .unwrap()
            .remove(0)
            .unwrap()
            .remove(0);
        assert_eq!(replay.position, first.position);
        assert_eq!(replay.received_ns, first.received_ns);
        assert!(replay.replayed);
        if stage == "native_space_reserve" {
            assert_eq!(recovered.raw(TAG, RANGE, 4).unwrap().len(), 1);
            let new = recovered.ingest(batch("native-current", 2)).unwrap();
            assert!(!new[0].replayed);
            assert_eq!(new[0].position.sequence, first.position.sequence + 1);
        }
    }
}

#[test]
fn complete_witness_after_interrupted_sync_must_be_synced_before_replay() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("candidate");
    let first = seed_native(&state);
    let worker = |stage: &str| {
        let result = Command::new(env::current_exe().unwrap())
            .args(["--exact", "recovery_tests::worker", "--nocapture"])
            .env(ROOT, &state)
            .env(CHECKPOINT, stage)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{stage} failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    worker("native_witness_error");
    worker("native_recovery_witness_error");
    let mut recovered = Engine::open(&state, Limits::default()).unwrap();
    let receipts = recovered
        .ingest_group(vec![batch("native-current", 2), batch("native-late", 0)])
        .unwrap();
    for (offset, batch) in receipts.into_iter().enumerate() {
        let receipt = batch.unwrap().remove(0);
        assert!(receipt.replayed);
        assert_eq!(
            receipt.position.sequence,
            first.position.sequence + offset as i64 + 1
        );
    }
    assert_eq!(recovered.raw(TAG, RANGE, 4).unwrap().len(), 3);
}

pub(crate) fn seed_native(state: &Path) -> crate::Receipt {
    let mut journal = Engine::initialize(state, Limits::default()).unwrap();
    journal.register_source(SOURCE, 1).unwrap();
    journal
        .register_tag(TagDefinition {
            id: TAG,
            source: SOURCE,
            kind: ValueKind::Unsigned,
        })
        .unwrap();
    journal
        .ingest_group(vec![batch("observed", 1)])
        .unwrap()
        .remove(0)
        .unwrap()
        .remove(0)
}

#[test]
fn incomplete_backups_and_restores_cannot_be_opened_after_a_process_kill() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("live");
    let backup = directory.path().join("backup");
    let restored = directory.path().join("restored");
    let limits = Limits::default();
    let mut engine = Engine::initialize(&root, limits).unwrap();
    engine.register_source(SOURCE, 1).unwrap();
    engine
        .register_tag(TagDefinition {
            id: TAG,
            source: SOURCE,
            kind: ValueKind::Unsigned,
        })
        .unwrap();
    engine.ingest(batch("observed", 1)).unwrap();
    engine.flush().unwrap();
    let expected = engine.raw(TAG, RANGE, 2).unwrap();
    engine.capture_backup(&backup).unwrap().complete().unwrap();
    drop(engine);

    interrupt_at(&root, "before_backup_manifest");
    assert!(
        Engine::restore(
            &root.with_file_name("interrupted-backup"),
            &restored,
            limits
        )
        .is_err()
    );
    assert!(!restored.exists());
    interrupt_at(&root, "before_restore_publication");
    assert!(restored.join("catalogue/forgehistorian.sqlite3").is_file());
    assert!(matches!(
        Engine::open(&restored, limits),
        Err(Error::Integrity("native restore incomplete"))
    ));
    let next = restored.with_file_name("verified");
    Engine::restore(&backup, &next, limits).unwrap();
    assert_eq!(
        Engine::open(&next, limits)
            .unwrap()
            .raw(TAG, RANGE, 2)
            .unwrap(),
        expected
    );
}

#[test]
fn failed_archive_io_preserves_the_receipt_and_keeps_the_prefix_available_for_retry() {
    for fault in ["archive_sync_error", "archive_disk_full"] {
        let root = tempfile::tempdir().unwrap();
        let mut engine = Engine::initialize(root.path(), Limits::default()).unwrap();
        engine.register_source(SOURCE, 1).unwrap();
        engine
            .register_tag(TagDefinition {
                id: TAG,
                source: SOURCE,
                kind: ValueKind::Unsigned,
            })
            .unwrap();
        let prior = engine.ingest(batch("observed", 1)).unwrap().remove(0);
        drop(engine);

        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "recovery_tests::worker", "--nocapture"])
            .env(ROOT, root.path())
            .env(CHECKPOINT, fault)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{fault}: {}",
            String::from_utf8_lossy(&output.stdout)
        );

        let mut engine = Engine::open(root.path(), Limits::default()).unwrap();
        let rows = engine.raw(TAG, RANGE, 2).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].position, prior.position);
        let replay = engine.ingest(batch("observed", 1)).unwrap().remove(0);
        assert!(replay.replayed);
        assert_eq!(replay.received_ns, prior.received_ns);
        let flush = engine.flush().unwrap();
        assert_eq!((flush.rows, flush.persisted_sequence), (1, 1));
        assert_eq!(engine.raw(TAG, RANGE, 2).unwrap(), rows);
    }
}

#[test]
fn native_child_kill_resolves_the_entire_commit_group() {
    for (stage, committed) in [("before_group_commit", false), ("after_group_commit", true)] {
        let root = tempfile::tempdir().unwrap();
        let mut engine = Engine::initialize(root.path(), Limits::default()).unwrap();
        engine.register_source(SOURCE, 1).unwrap();
        engine
            .register_tag(TagDefinition {
                id: TAG,
                source: SOURCE,
                kind: ValueKind::Unsigned,
            })
            .unwrap();
        let first = engine.ingest(batch("observed", 1)).unwrap().remove(0);
        drop(engine);
        interrupt_at(root.path(), stage);

        let mut recovered = Engine::open(root.path(), Limits::default()).unwrap();
        let initial = recovered.raw(TAG, RANGE, 4).unwrap();
        assert_eq!(initial.len(), if committed { 3 } else { 1 }, "{stage}");
        assert!(initial.iter().any(|row| row.position == first.position));
        let group = recovered
            .ingest_group(vec![batch("group-current", 2), batch("group-late", 0)])
            .unwrap();
        for (index, result) in group.into_iter().enumerate() {
            let receipt = result.unwrap().remove(0);
            assert_eq!(receipt.replayed, committed, "{stage}");
            assert_eq!(
                receipt.position.sequence,
                first.position.sequence + index as i64 + 1
            );
        }
        let history = recovered.raw(TAG, RANGE, 4).unwrap();
        assert_eq!(
            history
                .iter()
                .map(|value| value.event.event_id.as_str())
                .collect::<Vec<_>>(),
            ["group-late", "observed", "group-current"]
        );
    }
}

#[test]
fn native_child_kill_resolves_commit_and_repeated_open_outcomes() {
    for (stage, committed) in [
        ("before_commit", false),
        ("after_commit", true),
        ("during_open", false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut engine = Engine::initialize(root.path(), Limits::default()).unwrap();
        engine.register_source(SOURCE, 1).unwrap();
        engine
            .register_tag(TagDefinition {
                id: TAG,
                source: SOURCE,
                kind: ValueKind::Unsigned,
            })
            .unwrap();
        let first = engine.ingest(batch("observed", 1)).unwrap().remove(0);
        drop(engine);

        interrupt_at(root.path(), stage);

        let mut recovered = Engine::open(root.path(), Limits::default()).unwrap();
        let history = recovered.raw(TAG, RANGE, 2).unwrap();
        assert_eq!(history.len(), 1 + usize::from(committed), "{stage}");
        assert_eq!(history[0].position, first.position, "{stage}");
        let retried = recovered.ingest(batch("interrupted", 2)).unwrap().remove(0);
        assert_eq!(retried.replayed, committed, "{stage}");
        assert_eq!(retried.position.sequence, first.position.sequence + 1);
        drop(recovered);

        let reopened = Engine::open(root.path(), Limits::default()).unwrap();
        let history = reopened.raw(TAG, RANGE, 2).unwrap();
        assert_eq!(
            history
                .iter()
                .map(|value| value.event.event_id.as_str())
                .collect::<Vec<_>>(),
            ["observed", "interrupted"]
        );
    }
}

#[test]
fn native_child_kill_around_segment_publication_keeps_one_catalogue_cut() {
    for (stage, published) in [
        ("unpublished_segment", false),
        ("before_catalogue", false),
        ("after_catalogue", true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut engine = Engine::initialize(root.path(), Limits::default()).unwrap();
        engine.register_source(SOURCE, 1).unwrap();
        engine
            .register_tag(TagDefinition {
                id: TAG,
                source: SOURCE,
                kind: ValueKind::Unsigned,
            })
            .unwrap();
        let initial = engine.ingest(batch("archived", 1)).unwrap().remove(0);
        drop(engine);

        interrupt_at(root.path(), stage);

        let mut recovered = Engine::open(root.path(), Limits::default()).unwrap();
        assert_eq!(
            recovered.collect_unreferenced().unwrap(),
            usize::from(!published),
            "{stage}"
        );
        let report = recovered.flush().unwrap();
        assert_eq!(
            report.persisted_sequence, initial.position.sequence,
            "{stage}"
        );
        assert_eq!(report.rows, usize::from(!published), "{stage}");
        assert_eq!(
            recovered.raw(TAG, RANGE, 2).unwrap()[0].position,
            initial.position,
            "{stage}"
        );
        drop(recovered);
        let mut reopened = Engine::open(root.path(), Limits::default()).unwrap();
        assert_eq!(reopened.flush().unwrap().rows, 0, "{stage}");
    }
}

#[test]
fn native_child_kill_during_retention_preserves_retained_data_and_replays() {
    let remaining = TimeRange {
        start_ns: 2,
        end_ns: Some(3),
    };
    for (stage, pending) in [
        ("before_retention_commit", 1),
        ("after_retention_commit", 0),
        ("retired_unlinked", 0),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut engine = Engine::initialize(root.path(), Limits::default()).unwrap();
        engine.register_source(SOURCE, 1).unwrap();
        engine
            .register_tag(TagDefinition {
                id: TAG,
                source: SOURCE,
                kind: ValueKind::Unsigned,
            })
            .unwrap();
        let _original = engine.ingest(batch("expired", 1)).unwrap().remove(0);
        engine.ingest(batch("retained", 2)).unwrap();
        engine.flush().unwrap();
        engine.advance_retention(2).unwrap();
        if stage == "retired_unlinked" {
            assert_eq!(engine.reclaim_expired().unwrap().expired_rows, 1);
        }
        let retained = engine.raw(TAG, remaining, 2).unwrap();
        assert_eq!(retained.len(), 1);
        drop(engine);

        interrupt_at(root.path(), stage);

        let mut recovered = Engine::open(root.path(), Limits::default()).unwrap();
        assert_eq!(
            recovered.raw(TAG, remaining, 2).unwrap(),
            retained,
            "{stage}"
        );
        assert!(matches!(
            recovered.raw(TAG, RANGE, 2),
            Err(Error::OutsideRetention(2))
        ));
        assert_eq!(
            recovered.reclaim_expired().unwrap().expired_rows,
            pending,
            "{stage}"
        );
        assert!(matches!(
            recovered.ingest(batch("expired", 1)),
            Err(Error::OutsideRetention(2))
        ));
        assert_eq!(recovered.collect_retired().unwrap(), 1, "{stage}");
        recovered.collect_unreferenced().unwrap();
        drop(recovered);
        let reopened = Engine::open(root.path(), Limits::default()).unwrap();
        assert_eq!(
            reopened.raw(TAG, remaining, 2).unwrap(),
            retained,
            "{stage}"
        );
    }
}

fn revised_tag() -> TagMetadata {
    TagMetadata {
        name: "motor/rpm".into(),
        description: None,
        engineering_unit: Some("rpm".into()),
    }
}

#[test]
fn native_child_kill_before_tag_commit_preserves_the_original_revision() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = Engine::initialize(root.path(), Limits::default()).unwrap();
    engine.register_source(SOURCE, 1).unwrap();
    engine
        .register_tag(TagDefinition {
            id: TAG,
            source: SOURCE,
            kind: ValueKind::Unsigned,
        })
        .unwrap();
    let accepted = engine.ingest(batch("observed", 1)).unwrap().remove(0);
    drop(engine);

    interrupt_at(root.path(), "before_tag_update");
    let mut engine = Engine::open(root.path(), Limits::default()).unwrap();
    assert_eq!(engine.tag(TAG, None).unwrap().metadata.name, "tag-1");
    assert_eq!(engine.tag(TAG, None).unwrap().revision, 1);
    assert_eq!(
        engine.update_tag(TAG, 1, revised_tag()).unwrap().revision,
        2
    );
    engine.ingest(batch("updated", 2)).unwrap();
    let rows = engine.raw(TAG, RANGE, 2).unwrap();
    assert_eq!(rows[0].position, accepted.position);
    assert_eq!(
        (rows[0].metadata_revision, rows[1].metadata_revision),
        (1, 2)
    );
}

fn interrupt_at(root: &Path, stage: &str) {
    interrupt_writer(root, stage, "group");
}

fn interrupt_writer(root: &Path, stage: &str, kind: &str) {
    struct Worker(Child);
    impl Drop for Worker {
        fn drop(&mut self) {
            if matches!(self.0.try_wait(), Ok(None)) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }

    let mut worker = Worker(
        Command::new(env::current_exe().unwrap())
            .args(["--exact", "recovery_tests::worker", "--nocapture"])
            .env(ROOT, root)
            .env("RUSTYHISTORIAN_TEST_WRITE", kind)
            .env(CHECKPOINT, stage)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut stdout = BufReader::new(worker.0.stdout.take().unwrap());
    let expected = format!("RUSTYHISTORIAN_CHECKPOINT {stage}");
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut line = String::new();
        while let Ok(1..) = stdout.read_line(&mut line) {
            if line.trim() == expected {
                let _ = sender.send(());
                return;
            }
            line.clear();
        }
    });
    receiver.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.0.kill().unwrap();
    assert!(!worker.0.wait().unwrap().success());
}

#[test]
fn native_checkpoint_and_wal_unlink_child_crashes_keep_one_readable_cut() {
    for stage in [
        "unpublished_segment",
        "before_catalogue",
        "inside_native_checkpoint",
        "after_catalogue",
        "before_wal_unlink",
        "after_wal_unlink",
    ] {
        let lab = tempfile::tempdir().unwrap();
        let state = lab.path().join("live");
        let first = seed_native(&state);
        let mut writer = Engine::open_native(&state, Limits::default(), 1, false).unwrap();
        let late = writer.ingest(batch("late", 0)).unwrap().remove(0);
        drop(writer);
        interrupt_at(&state, stage);
        for _ in 0..2 {
            let mut store = Engine::open(&state, Limits::default()).unwrap();
            let rows = store.raw(TAG, RANGE, 4).unwrap();
            assert_eq!(rows.len(), 2, "{stage}");
            assert_eq!(rows[0].position, late.position);
            assert_eq!(rows[1].position, first.position);
            for (id, ns, receipt) in [("observed", 1, &first), ("late", 0, &late)] {
                let retry = store.ingest(batch(id, ns)).unwrap().remove(0);
                assert!(retry.replayed);
                assert_eq!(retry.received_ns, receipt.received_ns);
                assert_eq!(retry.position, receipt.position);
            }
            store.flush().unwrap();
            assert_eq!(store.storage_status().unwrap().archived_rows, 2);
        }
    }
}

#[test]
fn native_replacement_crashes_preserve_live_receipts_and_expiry() {
    for stage in [
        "before_compact_commit",
        "after_compact_commit",
        "before_retention_commit",
        "after_retention_commit",
        "retired_unlinked",
    ] {
        let lab = tempfile::tempdir().unwrap();
        let state = lab.path().join("live");
        let first = seed_native(&state);
        let mut engine = Engine::open(&state, Limits::default()).unwrap();
        engine.flush().unwrap();
        let live = engine.ingest(batch("live", 2)).unwrap().remove(0);
        engine.flush().unwrap();
        if !stage.contains("compact") {
            engine.compact_segments().unwrap();
            engine.advance_retention(2).unwrap();
            if stage == "retired_unlinked" {
                engine.reclaim_expired().unwrap();
            }
        }
        drop(engine);
        interrupt_at(&state, stage);
        let mut engine = Engine::open(&state, Limits::default()).unwrap();
        let retry = engine.ingest(batch("observed", 1));
        if stage.contains("compact") {
            assert_eq!(
                retry.unwrap()[0],
                crate::Receipt {
                    replayed: true,
                    ..first
                }
            );
        } else {
            assert!(matches!(retry, Err(Error::OutsideRetention(2))));
        }
        assert_eq!(
            engine.ingest(batch("live", 2)).unwrap()[0],
            crate::Receipt {
                replayed: true,
                ..live
            }
        );
        assert_eq!(
            engine.event(SOURCE, 1, "observed").unwrap().is_some(),
            stage.contains("compact")
        );
        engine.reclaim_expired().unwrap();
        engine.collect_retired().unwrap();
        drop(engine);
        let engine = Engine::open(&state, Limits::default()).unwrap();
        assert_eq!(
            engine
                .raw(
                    TAG,
                    TimeRange {
                        start_ns: 2,
                        ..RANGE
                    },
                    2
                )
                .unwrap()
                .len(),
            1
        );
    }
}

#[test]
fn crash_during_grouped_expiry_cannot_resurrect_stale_data() {
    for (stage, expired) in [("inside_native_expiry", 0), ("after_native_expiry", 2)] {
        let lab = tempfile::tempdir().unwrap();
        let state = lab.path().join("live");
        let first = seed_native(&state);
        let mut engine = Engine::open(&state, Limits::default()).unwrap();
        engine.flush().unwrap();
        let second = engine.ingest(batch("late", 0)).unwrap().remove(0);
        engine.flush().unwrap();
        engine.advance_retention(2).unwrap();
        drop(engine);
        interrupt_at(&state, stage);
        let mut engine = Engine::open(&state, Limits::default()).unwrap();
        assert_eq!(engine.storage_status().unwrap().expired_identities, expired);
        engine.reclaim_background().unwrap();
        assert_eq!(engine.storage_status().unwrap().expired_identities, 2);
        for (id, time, original) in [("observed", 1, first), ("late", 0, second)] {
            assert!(matches!(
                engine.ingest(batch(id, time)),
                Err(Error::OutsideRetention(2))
            ));
            assert_eq!(original.event_id, id);
        }
    }
}

fn revision_request(kind: &str) -> (Batch, crate::Correction) {
    let mut changes = batch("adjusted", 1);
    changes.events[0].value = Some(Value::Unsigned(9));
    changes.events[0].quality = Quality {
        class: QualityClass::Uncertain,
        original: Some(crate::SourceStatus {
            scheme: "scada".into(),
            code: 64,
            mapping_revision: 1,
        }),
    };
    let edit = crate::Correction {
        expected_sequence: 2,
        end_ns: (kind == "span").then_some(3),
        actor: "editor".into(),
        reason: "calibration".into(),
    };
    (changes, edit)
}

#[test]
fn interrupted_revision_wal_replays_one_point_or_span_without_changing_originals() {
    for kind in ["point", "span"] {
        for (stage, committed) in [
            ("native_after_rotation", false),
            ("native_after_data_sync", true),
            ("native_before_witness_sync", true),
            ("native_after_witness_sync", true),
        ] {
            let lab = tempfile::tempdir().unwrap();
            let state = lab.path();
            seed_native(state);
            let mut store = Engine::open(state, Limits::default()).unwrap();
            store.ingest(batch("second", 2)).unwrap();
            let originals = store.raw(TAG, RANGE, 4).unwrap();
            assert_eq!(originals.len(), 2);
            drop(store);
            interrupt_writer(state, stage, kind);

            let (changes, edit) = revision_request(kind);
            for attempt in 0..2 {
                let mut store = Engine::open(state, Limits::default()).unwrap();
                let before = store.raw(TAG, RANGE, 4).unwrap();
                let replay = committed || attempt > 0;
                let receipt = store
                    .correct(changes.clone(), edit.clone())
                    .unwrap()
                    .remove(0);
                assert_eq!(receipt.replayed, replay, "{kind} {stage}");
                assert_eq!(receipt.position.sequence, 3);
                assert!(store.ingest(batch("original-retry", 1)).unwrap()[0].replayed);
                let views = store
                    .comparison_snapshot(TAG, RANGE, 4)
                    .unwrap()
                    .execute()
                    .unwrap();
                let [original, latest] = views.as_slice() else {
                    panic!("expected ORIGINAL and LATEST");
                };
                assert_eq!(original, &originals);
                assert_eq!(latest.len(), if kind == "point" { 2 } else { 1 });
                assert_eq!(latest[0].event, changes.events[0]);
                assert_eq!(latest[0].position, receipt.position);
                if kind == "point" {
                    assert_eq!(latest[1], originals[1]);
                }
                assert_eq!(&before, if replay { latest } else { &originals });
                store.flush().unwrap();
            }
        }
    }
}

fn corrected_store(state: &std::path::Path) -> crate::Receipt {
    seed_native(state);
    let mut store = Engine::open(state, Limits::default()).unwrap();
    let mut changed = batch("calibration", 1);
    changed.events[0].value = Some(Value::Unsigned(9));
    store
        .correct(
            changed,
            crate::Correction {
                expected_sequence: 1,
                end_ns: Some(5),
                actor: "operator".into(),
                reason: "calibration".into(),
            },
        )
        .unwrap()
        .remove(0)
}

#[test]
fn revision_publication_is_atomic_across_process_termination() {
    for stage in ["inside_native_checkpoint", "after_catalogue"] {
        let lab = tempfile::tempdir().unwrap();
        let state = lab.path().join("live");
        let revision = corrected_store(&state);
        interrupt_at(&state, stage);
        for _ in 0..2 {
            let mut store = Engine::open(&state, Limits::default()).unwrap();
            assert!(store.ingest(batch("retry", 1)).unwrap()[0].replayed);
            assert_eq!(
                store.raw(TAG, RANGE, 1).unwrap()[0].position,
                revision.position
            );
            assert_eq!(
                store
                    .raw_version(TAG, RANGE, 1, crate::HistoryVersion::Original)
                    .unwrap()[0]
                    .event
                    .value,
                Some(Value::Unsigned(1))
            );
            store.flush().unwrap();
        }
    }
}

#[test]
fn revision_mask_omission_or_boundary_drift_fails_recovery() {
    for sql in [
        "DELETE FROM revision_masks",
        "UPDATE revision_masks SET last_ns=last_ns+1",
    ] {
        let lab = tempfile::tempdir().unwrap();
        let state = lab.path().join("live");
        corrected_store(&state);
        let mut store = Engine::open(&state, Limits::default()).unwrap();
        store.flush().unwrap();
        assert_eq!(store.connection.execute(sql, []).unwrap(), 1);
        drop(store);
        assert!(matches!(
            Engine::open(&state, Limits::default()),
            Err(crate::Error::Integrity(_))
        ));
    }
}

fn colliding_import() -> Batch {
    let mut import = batch("lab-a", 1);
    import.events.extend(batch("lab-b", 1).events);
    import.events.extend(batch("lab-a", 1).events);
    import
}

#[test]
fn interrupted_same_time_import_preserves_distinct_occurrences_and_retries() {
    for (stage, visible) in [
        ("native_after_rotation", false),
        ("native_after_data_sync", true),
        ("native_before_witness_sync", true),
        ("native_after_witness_sync", true),
    ] {
        let lab = tempfile::tempdir().unwrap();
        seed_native(lab.path());
        interrupt_writer(lab.path(), stage, "import");
        let mut engine = Engine::open(lab.path(), Limits::default()).unwrap();
        let reply = engine.import_original(colliding_import()).unwrap();
        assert_eq!(reply[0].replayed, visible, "{stage}");
        assert_eq!(reply[1].replayed, visible, "{stage}");
        assert!(reply[2].replayed);
        assert_ne!(reply[0].position, reply[1].position);
        assert_eq!(reply[0].position, reply[2].position);
        engine.flush().unwrap();
        drop(engine);
        let mut engine = Engine::open(lab.path(), Limits::default()).unwrap();
        assert!(
            engine
                .import_original(colliding_import())
                .unwrap()
                .iter()
                .all(|r| r.replayed)
        );
        let raw = engine
            .raw_version(TAG, RANGE, 3, crate::HistoryVersion::Original)
            .unwrap();
        assert_eq!(
            raw.iter()
                .map(|r| r.event.event_id.as_str())
                .collect::<Vec<_>>(),
            ["observed", "lab-a", "lab-b"]
        );
    }
}

#[test]
fn sender_restart_reports_uncertain_staging_and_keeps_prior_pending_work() {
    for (stage, visible) in [("outbox_staged", false), ("outbox_published", true)] {
        let lab = tempfile::tempdir().unwrap();
        let root = lab.path().join("collector");
        let mut sender = crate::outbox::Outbox::create(&root, 8192).unwrap();
        sender.enqueue(&batch("first", 1)).unwrap();
        drop(sender);
        interrupt_at(&root, stage);
        let mut sender = crate::outbox::Outbox::open(&root, 8192).unwrap();
        assert_eq!(sender.interrupted(), usize::from(!visible));
        assert_eq!(sender.pending(), 1 + usize::from(visible));
        let state = lab.path().join("historian");
        let mut engine = Engine::initialize(&state, Limits::default()).unwrap();
        engine.register_source(SOURCE, 1).unwrap();
        engine
            .register_tag(TagDefinition {
                id: TAG,
                source: SOURCE,
                kind: ValueKind::Unsigned,
            })
            .unwrap();
        sender.enqueue(&batch("third", 3)).unwrap();
        let mut names = Vec::new();
        while sender
            .forward_one(|b| {
                names.push(b.events[0].event_id.clone());
                engine.ingest(b)
            })
            .unwrap()
        {}
        if visible {
            assert_eq!(names, ["first", "second", "third"]);
        } else {
            assert_eq!(names, ["first", "third"]);
            assert!(sender.occupied_bytes() > 0);
        }
        drop(sender);
        let blank = crate::outbox::Outbox::open(&root, 8192).unwrap();
        assert_eq!(blank.pending(), 0);
        assert_eq!(blank.interrupted(), usize::from(!visible));
    }
}

#[test]
fn bounded_witness_crash_and_io_faults_preserve_the_boundary_and_live_suffix() {
    for stage in [
        "witness_staged_header",
        "witness_before_replace",
        "witness_after_replace",
        "witness_stage_full",
        "witness_stage_sync",
        "witness_directory_sync",
    ] {
        let lab = tempfile::tempdir().unwrap();
        let state = lab.path().join("live");
        let first = seed_native(&state);
        let mut writer = Engine::open_native(&state, Limits::default(), 1, false).unwrap();
        let late = writer.ingest(batch("late", 0)).unwrap().remove(0);
        drop(writer);
        if matches!(
            stage,
            "witness_stage_full" | "witness_stage_sync" | "witness_directory_sync"
        ) {
            let run = Command::new(env::current_exe().unwrap())
                .args(["--exact", "recovery_tests::worker", "--nocapture"])
                .env(ROOT, &state)
                .env(CHECKPOINT, stage)
                .output()
                .unwrap();
            assert!(
                run.status.success(),
                "{stage}: {}",
                String::from_utf8_lossy(&run.stderr)
            );
        } else {
            interrupt_at(&state, stage);
        }
        for pass in 0..2 {
            let mut store = Engine::open(&state, Limits::default()).unwrap();
            assert!(!state.join("wal/commits.rhi.next").exists());
            assert_eq!(store.committed_sequence(), 3);
            let rows = store.raw(TAG, RANGE, 3).unwrap();
            assert_eq!(rows.len(), 3);
            assert_eq!(rows[0].position, late.position);
            assert_eq!(rows[1].position, first.position);
            for (i, id) in ["late", "observed", "live"].iter().enumerate() {
                let retry = store.ingest(batch(id, i as i64)).unwrap().remove(0);
                assert!(retry.replayed);
                assert_eq!(retry.position, rows[i].position);
                assert_eq!(retry.received_ns, rows[i].received_ns);
            }
            if pass == 0 {
                store.collect_retired().unwrap();
                assert_eq!(
                    std::fs::metadata(state.join("wal/commits.rhi"))
                        .unwrap()
                        .len(),
                    160
                );
                store.flush().unwrap();
            }
            assert_eq!(
                std::fs::metadata(state.join("wal/commits.rhi"))
                    .unwrap()
                    .len(),
                104
            );
        }
    }
}

fn live_request() -> crate::LiveSample {
    crate::LiveSample {
        source: SOURCE,
        epoch: 1,
        number: 1,
        event: batch("live", 2).events.remove(0),
        reconnected: false,
        force: false,
    }
}

#[test]
fn recording_kill_on_each_side_of_native_commit() {
    for stage in ["live_intent", "live_published"] {
        let root = tempfile::tempdir().unwrap();
        seed_native(root.path());
        interrupt_at(root.path(), stage);
        let mut engine = Engine::open(root.path(), Limits::default()).unwrap();
        let reply = engine.ingest_live(live_request()).unwrap().unwrap();
        assert_eq!(reply.replayed, stage == "live_published");
        assert_eq!(engine.raw(TAG, RANGE, 2).unwrap().len(), 2);
        assert!(
            engine
                .ingest_live(live_request())
                .unwrap()
                .unwrap()
                .replayed
        );
    }
}

#[test]
fn daily_link_replacement_recovers_after_interrupted_rename() {
    let dir = tempfile::tempdir().unwrap();
    seed_native(dir.path());
    let mut store = Engine::open(dir.path(), Limits::default()).unwrap();
    store.flush().unwrap();
    store.compact_segments().unwrap();
    store.ingest(batch("late", 0)).unwrap();
    store.flush().unwrap();
    drop(store);
    interrupt_at(dir.path(), "daily_staged");
    let store = Engine::open(dir.path(), Limits::default()).unwrap();
    let path = dir
        .path()
        .join("archive/1970/01/1970-01-01-unsigned.parquet");
    assert!(path.exists());
    assert!(!path.with_extension("parquet.next").exists());
    assert_eq!(store.raw(TAG, RANGE, 2).unwrap().len(), 2);
    assert_eq!(store.storage_status().unwrap().active_segments, 1);
}
