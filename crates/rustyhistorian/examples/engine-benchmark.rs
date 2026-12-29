// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Instant,
};

use rusqlite::{Connection, OpenFlags};
use rustyhistorian::{
    Batch, Engine, Limits, MAX_BATCH_ROWS, MAX_INGEST_GROUP_BATCHES, MeasurementBackend, NewEvent,
    Quality, QualityClass, Receipt, SourceId, SourceStatus, SourceTime, TagDefinition, TagId,
    TimeRange, Value, ValueKind,
};
use serde::Serialize;
use serde_json::json;

const SOURCE: SourceId = SourceId(1);
const EPOCH: i64 = 1;
const SEED: u32 = 1701;
const BASE_TIME: i64 = 1_767_225_600_000_000_000;
const KINDS: [ValueKind; 5] = [
    ValueKind::Float,
    ValueKind::Signed,
    ValueKind::Unsigned,
    ValueKind::Boolean,
    ValueKind::Text,
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [path, tags, rows, batch_rows, archive, group] = args.as_slice() else {
        return Err("Usage: engine-benchmark <fresh-state> <tags> <rows> <batch-rows> <archive|journal> <group-batches>".into());
    };
    let tags = decimal(tags, 5, 4096)?;
    let rows = decimal(rows, 1, 960_000)?;
    let batch_rows = decimal(batch_rows, 1, MAX_BATCH_ROWS)?;
    let group = decimal(group, 1, MAX_INGEST_GROUP_BATCHES)?;
    let archive = match archive.to_str() {
        Some("journal") => false,
        Some("archive") => true,
        _ => return Err("expected archive or journal".into()),
    };
    let scenario = Scenario {
        root: PathBuf::from(path),
        tags,
        rows,
        batch_rows,
        archive,
        group,
    };
    run(scenario, MeasurementBackend::Native)
}

struct Scenario {
    root: PathBuf,
    tags: usize,
    rows: usize,
    batch_rows: usize,
    archive: bool,
    group: usize,
}

fn run(
    Scenario {
        root,
        tags,
        rows,
        batch_rows,
        archive,
        group,
    }: Scenario,
    expected: MeasurementBackend,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut engine = Engine::initialize(&root, Limits::default())?;
    let backend = engine.backend();
    assert_eq!(backend, expected);
    let sqlite_root = root.join("catalogue");
    engine.register_source(SOURCE, EPOCH)?;
    for (index, kind) in (0..tags).zip(KINDS.into_iter().cycle()) {
        engine.register_tag(TagDefinition {
            id: TagId(index as i64 + 1),
            source: SOURCE,
            kind,
        })?;
    }

    let initial = engine.journal_stats()?;
    let initial_bytes = journal_bytes(&sqlite_root)?;
    let mut elapsed = Vec::new();
    let mut engine_ns = 0;
    let mut physical_commits = 0;
    let mut generated_ns = 0;
    let mut submitted_bytes = 0;
    let mut retained = 0;
    let mut replayed = 0;
    let mut last = None;
    let mut last_sequence = 0;
    let window = Instant::now();
    let group_rows = batch_rows * group;
    for group_first in (0..rows).step_by(group_rows) {
        let generate = Instant::now();
        let requests: Vec<_> = (group_first..rows.min(group_first + group_rows))
            .step_by(batch_rows)
            .map(|first| batch(first, batch_rows.min(rows - first), tags))
            .collect();
        submitted_bytes += requests
            .iter()
            .flat_map(|request| &request.events)
            .map(logical_bytes)
            .sum::<usize>();
        generated_ns += generate.elapsed().as_nanos();

        let start = Instant::now();
        let results = engine.ingest_group(requests)?;
        let duration = start.elapsed().as_nanos();
        engine_ns += duration;
        physical_commits += 1;
        for (index, result) in results.into_iter().enumerate() {
            elapsed.push(duration);
            let first = group_first + index * batch_rows;
            let receipts = result?;
            assert_eq!(receipts.len(), batch_rows.min(rows - first));
            last_sequence += 1;
            for (row, receipt) in receipts.iter().enumerate() {
                assert_eq!(receipt.position.sequence, last_sequence);
                if row > 0 && row.is_multiple_of(17) {
                    let expected = &receipts[row - 1];
                    assert!(receipt.replayed);
                    assert_eq!(receipt.event_id, expected.event_id);
                    assert_eq!(receipt.position, expected.position);
                    assert_eq!(receipt.received_ns, expected.received_ns);
                    replayed += 1;
                } else {
                    assert!(!receipt.replayed);
                    assert_eq!(receipt.event_id, format!("point-{}", first + row));
                    assert_eq!(receipt.position.row as usize, row);
                    retained += 1;
                }
            }
            last = Some((first, receipts));
        }
    }
    let wall_ms = window.elapsed().as_secs_f64() * 1000.0;
    let ingress = engine.journal_stats()?;
    let ingress_bytes = journal_bytes(&sqlite_root)?;
    let archive_start = Instant::now();
    if archive {
        while engine.flush()?.rows > 0 {}
    }
    let storage = engine.storage_status()?;
    let archive_ms = archive.then(|| archive_start.elapsed().as_secs_f64() * 1000.0);
    assert_eq!(ingress.observations, retained);
    if archive {
        assert_eq!(storage.archived_rows, i64::try_from(retained)?);
    }
    let active_bytes = journal_bytes(&sqlite_root)?;
    drop(engine);

    let start = Instant::now();
    let mut engine = Engine::open(&root, Limits::default())?;
    let reopened_backend = engine.backend();
    assert_eq!(reopened_backend, backend);
    let reopen_ms = start.elapsed().as_secs_f64() * 1000.0;
    let (first, original) = last.expect("at least one batch");
    let request = batch(first, original.len(), tags);
    let checked = request.events.first().unwrap().clone();
    let retry = engine.ingest_group(vec![request])?.remove(0)?;
    exact_replay(original, retry);
    let query_start = Instant::now();
    let read = engine.raw(
        checked.tag,
        TimeRange {
            start_ns: checked.event_time.unix_nanos,
            end_ns: Some(checked.event_time.unix_nanos + 1),
        },
        16,
    )?;
    let query_ms = query_start.elapsed().as_secs_f64() * 1000.0;
    assert!(read.iter().any(|row| row.event == checked));
    assert_eq!(engine.storage_status()?, storage);
    let recovered = engine.journal_stats()?;
    assert_eq!(
        (ingress.observations, ingress.committed_sequence),
        (recovered.observations, recovered.committed_sequence)
    );
    drop(engine);
    let reopened_bytes = journal_bytes(&sqlite_root)?;
    let btrees = database_pages(&sqlite_root)?;

    elapsed.sort_unstable();
    let percentile =
        |percentage: usize| elapsed[(elapsed.len() * percentage).div_ceil(100) - 1] as f64 / 1e6;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "seed": SEED, "tags": tags, "submitted_rows": rows, "batch_rows": batch_rows,
            "backend": backend, "reopened_backend": reopened_backend,
            "group_batches": group, "physical_ingest_commits": physical_commits,
            "durable_new": retained, "replayed": replayed, "logical_input_bytes": submitted_bytes,
            "generation_ms": generated_ns as f64 / 1e6, "window_ms": wall_ms,
            "engine_ms": engine_ns as f64 / 1e6, "engine_durable_values_s": retained as f64 * 1e9 / engine_ns as f64,
            "window_durable_values_s": retained as f64 * 1000.0 / wall_ms,
            "ack_ms": {"p50": percentile(50), "p95": percentile(95), "p99": percentile(99)},
            "archive_ms": archive_ms, "reopen_ms": reopen_ms, "point_query_ms": query_ms,
            "journal_initial": initial_bytes, "journal_after_ingest": ingress_bytes,
            "journal_before_close": active_bytes, "journal_after_reopen": reopened_bytes,
            "journal_initial_stats": initial, "journal_after_ingest_stats": ingress, "journal_recovered_stats": recovered,
            "database_btrees": btrees,
            "storage": storage, "durability": "Segment and commit witness synchronized before publication"
        }))?
    );
    Ok(())
}

#[derive(Serialize)]
struct Btree {
    name: String,
    page_bytes: i64,
    record_bytes: i64,
    unused_bytes: i64,
}

fn database_pages(root: &Path) -> rusqlite::Result<Vec<Btree>> {
    let connection = Connection::open_with_flags(
        root.join("forgehistorian.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let mut statement = connection.prepare(
        "SELECT name, sum(pgsize), sum(payload), sum(unused) FROM dbstat GROUP BY name ORDER BY name",
    )?;
    statement
        .query_map([], |row| {
            Ok(Btree {
                name: row.get(0)?,
                page_bytes: row.get(1)?,
                record_bytes: row.get(2)?,
                unused_bytes: row.get(3)?,
            })
        })?
        .collect()
}

fn decimal(value: &std::ffi::OsStr, min: usize, max: usize) -> Result<usize, &'static str> {
    value
        .to_str()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| (min..=max).contains(value))
        .ok_or("integer argument is out of range")
}

fn batch(first: usize, rows: usize, tags: usize) -> Batch {
    let mut events: Vec<NewEvent> = Vec::with_capacity(rows);
    for row in 0..rows {
        if row > 0 && row.is_multiple_of(17) {
            events.push(events[row - 1].clone());
        } else {
            events.push(sample(first + row, tags));
        }
    }
    Batch {
        source: SOURCE,
        epoch: EPOCH,
        events,
    }
}

fn sample(index: usize, tags: usize) -> NewEvent {
    let random = (index as u32).wrapping_add(SEED).wrapping_mul(0x9e37_79b1);
    let tag = index % tags;
    let value = match KINDS[tag % KINDS.len()] {
        ValueKind::Float if random.is_multiple_of(3) => Value::Float((index / 1000) as f64 / 10.0),
        ValueKind::Float => Value::Float(f64::from(random % 500_000) / 100.0),
        ValueKind::Signed => Value::Signed(i64::MIN + i64::from(random)),
        ValueKind::Unsigned => Value::Unsigned(u64::MAX - u64::from(random)),
        ValueKind::Boolean => Value::Boolean(index % 20 < 13),
        ValueKind::Text => {
            Value::Text(["running", "starting", "maintenance", "fault"][(index / 100) % 4].into())
        }
    };
    let (class, code) = if index.is_multiple_of(29) {
        (QualityClass::Bad, 4_294_967_290)
    } else if index.is_multiple_of(13) {
        (QualityClass::Uncertain, random % 256)
    } else {
        (QualityClass::Good, random % 256)
    };
    let late = if index.is_multiple_of(23) {
        500_000_000
    } else {
        0
    };
    NewEvent {
        tag: TagId(tag as i64 + 1),
        event_id: format!("point-{index}"),
        event_time: SourceTime {
            unix_nanos: BASE_TIME + index as i64 * 1_000_000 - late,
            precision: 9,
            offset_minutes: (index.is_multiple_of(2)).then_some(-60),
        },
        value: (class != QualityClass::Bad).then_some(value),
        quality: Quality {
            class,
            original: Some(SourceStatus {
                scheme: "benchmark".into(),
                code,
                mapping_revision: 1,
            }),
        },
    }
}

fn exact_replay(expected: Vec<Receipt>, actual: Vec<Receipt>) {
    assert_eq!(expected.len(), actual.len());
    for (mut expected, actual) in expected.into_iter().zip(actual) {
        expected.replayed = true;
        assert_eq!(expected, actual);
    }
}

fn logical_bytes(row: &NewEvent) -> usize {
    let value = match &row.value {
        Some(Value::Text(text)) => text.len(),
        Some(Value::Boolean(_)) => 1,
        Some(_) => 8,
        None => 0,
    };
    let original = row
        .quality
        .original
        .as_ref()
        .map_or(0, |status| status.scheme.len() + 8);
    // Source, epoch, tag, event time, precision, optional offset, and quality class.
    34 + usize::from(row.event_time.offset_minutes.is_some()) * 2
        + value
        + original
        + row.event_id.len()
}

fn journal_bytes(root: &Path) -> std::io::Result<[u64; 3]> {
    let mut lengths = [0; 3];
    for (slot, suffix) in lengths.iter_mut().zip(["", "-wal", "-shm"]) {
        match fs::metadata(root.join(format!("forgehistorian.sqlite3{suffix}"))) {
            Ok(metadata) => *slot = metadata.len(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !suffix.is_empty() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(lengths)
}
