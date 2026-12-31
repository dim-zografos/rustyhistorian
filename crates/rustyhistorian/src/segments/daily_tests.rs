// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{
    Batch, Engine, Limits, NewEvent, Quality, QualityClass, SourceId, SourceTime, TagDefinition,
    TagId, TimeRange, Value, ValueKind,
};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use std::fs::File;
fn batch(start: i64, n: i64) -> Batch {
    Batch {
        source: SourceId(1),
        epoch: 1,
        events: (start..start + n)
            .map(|time| NewEvent {
                tag: TagId(1),
                event_id: format!("reading-{time}"),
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
            })
            .collect(),
    }
}
#[test]
fn daily_consolidation_streams_past_batch_limit_and_preserves_cuts() {
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("store");
    let relative = "archive/1970/01/1970-01-01-unsigned.parquet";
    let path = state.join(relative);
    let mut e = Engine::initialize(&state, Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Unsigned,
    })
    .unwrap();
    for start in [1, 4097, 8193] {
        e.ingest(batch(start, 4096)).unwrap();
        e.flush().unwrap();
    }
    let cut = TimeRange {
        start_ns: 0,
        end_ns: Some(3),
    };
    let pinned = e.raw_snapshot(TagId(1), cut, 3).unwrap();
    assert_eq!(e.compact_segments().unwrap().unwrap().rows, 12288);
    assert_eq!(e.storage_status().unwrap().active_segments, 1);
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(&path).unwrap()).unwrap();
    assert!(reader.metadata().num_row_groups() > 1);
    drop(reader);
    let backup = lab.path().join("snapshot");
    let plan = e.capture_backup(&backup).unwrap();
    e.ingest(batch(0, 1)).unwrap();
    e.flush().unwrap();
    assert_eq!(e.compact_segments().unwrap().unwrap().rows, 12289);
    assert_eq!(pinned.execute().unwrap().len(), 2);
    plan.complete().unwrap();
    let restored = lab.path().join("restore");
    Engine::restore(&backup, &restored, Limits::default()).unwrap();
    assert!(restored.join(relative).is_file());
    assert_eq!(
        Engine::open(&restored, Limits::default())
            .unwrap()
            .raw(TagId(1), cut, 3)
            .unwrap()
            .len(),
        2
    );
    drop(e);
    let mut e = Engine::open(&state, Limits::default()).unwrap();
    assert!(e.ingest(batch(12000, 1)).unwrap()[0].replayed);
    assert_eq!(e.raw(TagId(1), cut, 3).unwrap().len(), 3);
    e.advance_retention(5000).unwrap();
    assert_eq!(e.pending_expiration().unwrap(), 5000);
    assert_eq!(e.reclaim_expired().unwrap().expired_rows, 5000);
    assert_eq!(e.pending_expiration().unwrap(), 0);
    assert!(e.ingest(batch(12000, 1)).unwrap()[0].replayed);
    e.advance_retention(13000).unwrap();
    assert_eq!(e.reclaim_background().unwrap().expired_rows, 7289);
    assert!(!path.exists());
}

#[test]
fn daily_point_checks_skip_unrelated_bytes_and_refuse_selected_corruption() {
    use std::io::{Seek, SeekFrom, Write};
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::initialize(dir.path(), Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Unsigned,
    })
    .unwrap();
    for start in [1, 4097, 8193] {
        e.ingest(batch(start, 4096)).unwrap();
        e.flush().unwrap();
    }
    let plan = e.plan_consolidation().unwrap().unwrap();
    e.ingest(batch(15000, 1)).unwrap();
    let prepared = plan.prepare().unwrap();
    e.ingest(batch(16000, 1)).unwrap();
    e.publish_consolidation(prepared).unwrap();
    let path = dir
        .path()
        .join("archive/1970/01/1970-01-01-unsigned.parquet");
    let mut file = File::options().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(4)).unwrap();
    file.write_all(&[0xAA, 0xBB, 0xCC]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert!(e.ingest(batch(11000, 1)).unwrap()[0].replayed);
    let point = |start_ns| TimeRange {
        start_ns,
        end_ns: Some(start_ns + 1),
    };
    assert_eq!(
        e.raw(TagId(1), point(11000), 1).unwrap()[0].event,
        batch(11000, 1).events[0]
    );
    assert!(matches!(
        e.raw(TagId(1), point(1), 1),
        Err(crate::Error::Integrity(_))
    ));
    assert!(matches!(
        e.ingest(batch(1, 1)),
        Err(crate::Error::Integrity(
            "daily Parquet range checksum differs"
        ))
    ));
    drop(e);
    assert!(matches!(
        Engine::open(dir.path(), Limits::default()),
        Err(crate::Error::Integrity(_))
    ));
}

#[test]
fn daily_calendar_separates_types_and_utc_days() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::initialize(dir.path(), Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    let mut mixed = batch(0, 5);
    for (row, v) in mixed.events.iter_mut().zip([
        Value::Float(-0.0),
        Value::Signed(i64::MIN),
        Value::Unsigned(u64::MAX),
        Value::Boolean(true),
        Value::Text("Ω".into()),
    ]) {
        row.tag = TagId(row.event_time.unix_nanos + 1);
        row.event_time.unix_nanos = -1;
        e.register_tag(TagDefinition {
            id: row.tag,
            source: SourceId(1),
            kind: v.kind(),
        })
        .unwrap();
        row.value = Some(v);
    }
    e.ingest(mixed.clone()).unwrap();
    e.flush().unwrap();
    for _ in 0..5 {
        assert!(e.compact_segments().unwrap().is_some());
    }
    assert!(e.compact_segments().unwrap().is_none());
    for name in ["float", "signed", "unsigned", "boolean", "text"] {
        assert!(
            dir.path()
                .join(format!("archive/1969/12/1969-12-31-{name}.parquet"))
                .is_file()
        );
    }
    assert!(!dir.path().join("archive/1970").exists());
    assert!(e.ingest(mixed).unwrap().iter().all(|r| r.replayed));
}

#[test]
fn interval_scan_uses_one_cut_with_gaps_revisions_quality_and_true_extrema() {
    use crate::{Correction, HistoryVersion};
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::initialize(dir.path(), Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Unsigned,
    })
    .unwrap();
    for start in [0, 4096, 8192] {
        e.ingest(batch(start, 4096)).unwrap();
        e.flush().unwrap();
    }
    e.compact_segments().unwrap();
    let range = TimeRange {
        start_ns: 0,
        end_ns: Some(40001),
    };
    let mut bad = batch(30000, 1);
    bad.events[0].quality.class = QualityClass::Bad;
    bad.events[0].value = None;
    e.ingest(bad).unwrap();
    let mut spike = batch(1, 1);
    spike.events[0].value = Some(Value::Unsigned(u64::MAX));
    e.correct(
        spike,
        Correction {
            actor: "test".into(),
            reason: "synthetic".into(),
            expected_sequence: e.committed_sequence(),
            end_ns: Some(3),
        },
    )
    .unwrap();
    let snapshot = e
        .interval_snapshot(TagId(1), range, 10000, HistoryVersion::Latest)
        .unwrap();
    e.ingest(batch(25000, 1)).unwrap();
    e.flush().unwrap();
    e.compact_segments().unwrap();
    assert_eq!(e.collect_retired().unwrap(), 0);
    let b = snapshot.execute().unwrap();
    assert_eq!(b.len(), 5);
    assert_eq!(
        (b[0].count, b[1].count, b[2].count, b[3].count, b[4].count),
        (9999, 2288, 0, 1, 0)
    );
    assert_eq!(
        b[0].maximum.as_ref().unwrap().event.value,
        Some(Value::Unsigned(u64::MAX))
    );
    assert_eq!(
        b[0].last.as_ref().unwrap().event.event_time.unix_nanos,
        9999
    );
    assert_eq!(b[3].bad, 1);
    assert_eq!(b[3].average, None);
    assert_eq!(
        b[3].first.as_ref().unwrap().event.quality.class,
        QualityClass::Bad
    );
    assert_eq!(b[4].range.end_ns, Some(40001));
    let b = e
        .interval_snapshot(TagId(1), range, 10000, HistoryVersion::Original)
        .unwrap()
        .execute()
        .unwrap();
    assert_eq!(b[0].count, 10000);
    assert_eq!(b[0].average, Some(4999.5));
    assert_eq!(b[2].count, 1);
    assert!(
        e.interval_snapshot(TagId(1), range, 0, HistoryVersion::Latest)
            .is_err()
    );
    assert!(
        e.interval_snapshot(TagId(1), range, 1, HistoryVersion::Latest)
            .is_err()
    );
}

/// Real bytes on an isolated local volume. Never run as an incidental CI test.
#[test]
#[ignore = "dedicated physical volume and 8 GiB reserve required"]
fn retained_text_file_exceeds_one_gib() {
    use std::time::Instant;
    const GIB: u64 = 1 << 30;
    let base =
        std::env::var_os("RUSTYHISTORIAN_LARGE_LAB").expect("explicit disposable lab parent");
    let dir = tempfile::Builder::new()
        .prefix("retained-text-")
        .tempdir_in(base)
        .unwrap();
    let space = |extra: u64| {
        let available = fs4::available_space(dir.path()).unwrap();
        assert!(
            available >= 8 * GIB + extra,
            "reserve guard: {available} remaining, {extra} required beyond reserve"
        );
        available
    };
    let initial = space(2 * GIB + (384 << 20));
    let state = dir.path().join("store");
    let mut e = Engine::initialize(&state, Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Text,
    })
    .unwrap();
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut next = 0;
    let mut last = None;
    let start = Instant::now();
    loop {
        space(128 << 20);
        for _ in 0..2 {
            let mut rows = batch(next, 255);
            for row in &mut rows.events {
                let mut bytes = vec![0u8; 16384];
                for chunk in bytes.as_chunks_mut::<8>().0 {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    let ascii = ((seed & 0x3f3f3f3f3f3f3f3f) + 0x3030303030303030).to_le_bytes();
                    chunk.copy_from_slice(&ascii);
                }
                row.value = Some(Value::Text(String::from_utf8(bytes).unwrap()));
            }
            last = rows.events.last().cloned();
            e.ingest(rows).unwrap();
            next += 255;
        }
        let plan = e.plan_background_archive().unwrap().unwrap();
        e.publish_archive(plan.prepare().unwrap()).unwrap();
        let stats = e.storage_status().unwrap();
        if stats.active_segments % 25 == 0 {
            eprintln!(
                "checkpoint {} bytes {} free {}",
                stats.active_segments,
                stats.active_archive_bytes,
                space(128 << 20)
            );
        }
        assert!(stats.active_segments < 250);
        if stats.active_archive_bytes as u64 > GIB + (24 << 20) {
            break;
        }
    }
    let before = e.storage_status().unwrap();
    let available = space(before.active_archive_bytes as u64 + (256 << 20));
    eprintln!(
        "input_rows={next} files={} bytes={} initial_free={initial} available={available} elapsed_ms={}",
        before.active_segments,
        before.active_archive_bytes,
        start.elapsed().as_millis()
    );
    let start = Instant::now();
    let report = e.compact_segments().unwrap().unwrap();
    assert_eq!(report.rows, next as usize);
    let path = state.join("archive/1970/01/1970-01-01-text.parquet");
    let retained = std::fs::metadata(&path).unwrap().len();
    let trough = space(64 << 20);
    assert!(retained > GIB);
    let groups = ParquetRecordBatchReaderBuilder::try_new(File::open(&path).unwrap())
        .unwrap()
        .metadata()
        .num_row_groups();
    eprintln!(
        "retained_bytes={retained} groups={groups} consolidation_ms={} available_after={trough}",
        start.elapsed().as_millis()
    );
    while e.collect_retired().unwrap() > 0 {}
    drop(e);
    let start = Instant::now();
    let mut e = Engine::open(&state, Limits::default()).unwrap();
    assert_eq!(e.storage_status().unwrap().archived_rows, next);
    let restore_ms = start.elapsed().as_millis();
    let event = last.unwrap();
    let start = Instant::now();
    assert!(
        e.ingest(Batch {
            source: SourceId(1),
            epoch: 1,
            events: vec![event.clone()]
        })
        .unwrap()[0]
            .replayed
    );
    let probe_ms = start.elapsed().as_millis();
    let start = Instant::now();
    let rows = e
        .raw(
            TagId(1),
            TimeRange {
                start_ns: next - 1,
                end_ns: Some(next),
            },
            1,
        )
        .unwrap();
    assert_eq!(rows[0].event, event);
    eprintln!(
        "reopen_ms={restore_ms} selective_retry_ms={probe_ms} raw_ms={} available_end={}",
        start.elapsed().as_millis(),
        space(0)
    );
}

#[test]
fn active_partitions_bound_rewrites_and_converge_when_idle() {
    let lab = tempfile::tempdir().unwrap();
    let mut e = Engine::initialize(lab.path(), Limits::default()).unwrap();
    e.register_source(SourceId(1), 1).unwrap();
    e.register_tag(TagDefinition {
        id: TagId(1),
        source: SourceId(1),
        kind: ValueKind::Unsigned,
    })
    .unwrap();
    for start in [1, 4097, 8193, 12289] {
        e.ingest(batch(start, 4096)).unwrap();
        e.flush().unwrap();
    }
    let hot = e
        .plan_background_consolidation()
        .unwrap()
        .unwrap()
        .prepare()
        .unwrap();
    let step = e.publish_consolidation(hot).unwrap();
    assert_eq!(step.retired_segments, 2);
    assert_eq!(step.rows, 8192);
    let idle = e
        .plan_background_consolidation()
        .unwrap()
        .unwrap()
        .prepare()
        .unwrap();
    assert_eq!(e.publish_consolidation(idle).unwrap().rows, 16384);
    assert_eq!(e.storage_status().unwrap().active_segments, 1);
    assert!(
        lab.path()
            .join("archive/1970/01/1970-01-01-unsigned.parquet")
            .is_file()
    );
    let range = TimeRange {
        start_ns: 1,
        end_ns: Some(3),
    };
    let pinned = e.raw_snapshot(TagId(1), range, 2).unwrap();
    e.advance_retention(8001).unwrap();
    let plan = e.plan_reclamation().unwrap();
    assert!(matches!(e.plan_consolidation(), Err(crate::Error::Busy)));
    e.ingest(batch(18000, 1)).unwrap();
    let prepared = plan.prepare().unwrap();
    e.advance_retention(8002).unwrap();
    assert!(e.publish_reclamation(prepared).is_err());
    assert_eq!(e.pending_expiration().unwrap(), 8001);
    let work = e.plan_reclamation().unwrap().prepare().unwrap();
    e.ingest(batch(18001, 1)).unwrap();
    assert_eq!(e.publish_reclamation(work).unwrap().expired_rows, 8001);
    assert_eq!(pinned.execute().unwrap().len(), 2);
    drop(e);
    let mut e = Engine::open(lab.path(), Limits::default()).unwrap();
    for t in [8002, 18000, 18001] {
        assert!(e.ingest(batch(t, 1)).unwrap()[0].replayed);
    }
    assert_eq!(e.pending_expiration().unwrap(), 0);
}
