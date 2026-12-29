// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Fixed synthetic native-engine trial. No installation or external state is accepted.
use std::{fs, path::Path};

use rustyhistorian::{
    Batch, Engine, Limits, MeasurementBackend, NewEvent, Quality, QualityClass, Receipt, SourceId,
    SourceStatus, SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};
use serde_json::{Value as Json, json};

#[path = "storage_efficiency/layout.rs"]
mod layout;
#[path = "storage_efficiency/reduction.rs"]
mod reduction;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TAGS: usize = 32;
const ROWS: usize = 16_384;
const BATCH: usize = 512;
const BASE: i64 = 1_767_225_600_000_000_000;
const SOURCE: SourceId = SourceId(1);
const CASES: [&str; 5] = ["constant", "slow", "periodic", "noisy", "random"];

fn event(signal: &str, index: usize) -> NewEvent {
    let tag = index % TAGS;
    let tick = index / TAGS;
    // Fixed SplitMix64 sequence for reproducible finite binary64 signals.
    let mut bits = (index as u64 + 1701).wrapping_mul(0x9e3779b97f4a7c15);
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
    bits ^= bits >> 31;
    let base = 20.0 + tag as f64;
    let value = match signal {
        "constant" => base,
        "slow" => base + (tick / 32) as f64 / 16.0,
        "periodic" => base + (tick % 64).abs_diff(32) as f64 / 4.0,
        "noisy" => base + ((bits & 1023) as f64 - 512.0) / 1024.0,
        "random" => f64::from_bits((bits & ((1 << 52) - 1)) | (1023 << 52)) - 1.0,
        _ => unreachable!(),
    };
    let uncertain = tick % 61 == 0;
    NewEvent {
        tag: TagId(tag as i64 + 1),
        event_id: format!("sensor-{index:010}"),
        event_time: SourceTime {
            unix_nanos: BASE + tick as i64 * 10_000_000 + tag as i64,
            precision: 9,
            offset_minutes: Some(-180),
        },
        value: Some(Value::Float(value)),
        quality: Quality {
            class: if uncertain {
                QualityClass::Uncertain
            } else {
                QualityClass::Good
            },
            original: Some(SourceStatus {
                scheme: "synthetic".into(),
                code: if uncertain { 0x4000_0000 } else { 0 },
                mapping_revision: 1,
            }),
        },
    }
}

fn batch(signal: &str, first: usize) -> Batch {
    Batch {
        source: SOURCE,
        epoch: 1,
        events: (first..first + BATCH).map(|i| event(signal, i)).collect(),
    }
}

fn bytes(path: &Path) -> Result<u64> {
    let mut length = 0;
    for item in fs::read_dir(path)? {
        let item = item?;
        if item.file_type()?.is_dir() {
            length += bytes(&item.path())?;
        } else {
            assert!(item.file_type()?.is_file());
            length += item.metadata()?.len();
        }
    }
    Ok(length)
}

// Closed files after each phase. SQLite checkpoints at clean close.
fn footprint(root: &Path) -> Result<Json> {
    let wal = bytes(&root.join("wal"))?;
    let witness = root.join("wal/commits.rhi").metadata()?.len();
    let total = bytes(root)?;
    let dir = root.join("catalogue/segments");
    let parquet = if dir.try_exists()? { bytes(&dir)? } else { 0 };
    Ok(json!({
        "walData": wal - witness, "witness": witness, "parquet": parquet,
        "catalogueAndOther": total - wal - parquet, "total": total
    }))
}

fn reopen(root: &Path) -> Result<Engine> {
    let engine = Engine::open(root, Limits::default())?;
    assert_eq!(engine.backend(), MeasurementBackend::Native);
    Ok(engine)
}

fn trial(signal: &str) -> Result<Json> {
    let lab = tempfile::tempdir()?;
    let root = lab.path();
    let mut engine = Engine::initialize(root, Limits::default())?;
    assert_eq!(engine.backend(), MeasurementBackend::Native);
    engine.register_source(SOURCE, 1)?;
    for tag in 1..=TAGS {
        engine.register_tag(TagDefinition {
            id: TagId(tag as i64),
            source: SOURCE,
            kind: ValueKind::Float,
        })?;
    }
    drop(engine);
    let initial = footprint(root)?;
    let mut engine = reopen(root)?;
    let mut receipts = Vec::new();
    for first in (0..ROWS).step_by(BATCH) {
        receipts.extend(engine.ingest(batch(signal, first))?);
    }
    assert_eq!(receipts.len(), ROWS);
    assert!(receipts.iter().all(|r| !r.replayed));
    drop(engine);
    let ingested = footprint(root)?;
    let mut engine = reopen(root)?;
    assert_eq!(engine.storage_status()?.archived_rows, 0);
    for _ in 0..ROWS / 4096 {
        assert_eq!(engine.flush()?.rows, 4096);
    }
    assert_eq!(engine.flush()?.rows, 0);
    engine.collect_retired()?;
    let status = engine.storage_status()?;
    assert_eq!(status.archived_rows, ROWS as i64);
    assert_eq!(status.committed_sequence, status.archived_sequence);
    assert_eq!(status.expired_identities, 0);
    drop(engine);
    let settled = footprint(root)?;
    assert_eq!(initial["walData"], settled["walData"]);
    assert_eq!(settled["parquet"], status.active_archive_bytes);
    let mut engine = reopen(root)?;
    for first in (0..ROWS).step_by(BATCH) {
        let replay = engine.ingest(batch(signal, first))?;
        assert_eq!(replay.len(), BATCH);
        for (i, row) in replay.into_iter().enumerate() {
            assert_eq!(
                row,
                Receipt {
                    replayed: true,
                    ..receipts[first + i].clone()
                }
            );
        }
    }
    for tag in 0..TAGS {
        let history = engine.raw(
            TagId(tag as i64 + 1),
            TimeRange {
                start_ns: BASE,
                end_ns: None,
            },
            4096,
        )?;
        assert_eq!(history.len(), ROWS / TAGS);
        for (tick, row) in history.iter().enumerate() {
            let i = tick * TAGS + tag;
            assert_eq!(row.event, event(signal, i));
            assert_eq!(row.position, receipts[i].position);
            assert_eq!(row.received_ns, receipts[i].received_ns);
            assert_eq!(
                (row.source, row.epoch, row.metadata_revision),
                (SOURCE, 1, 1)
            );
        }
    }
    assert_eq!(engine.storage_status()?, status);
    drop(engine);
    let layouts = layout::compare(&root.join("catalogue/segments"))?;
    Ok(
        json!({ "signal": signal, "initial": initial, "ingested": ingested,
        "settled": settled, "sourceReduction": reduction::compare(signal), "verifiedReceipts": receipts.len(), "verifiedRaw": ROWS, "layouts": layouts }),
    )
}

fn main() -> Result<()> {
    let trials = CASES.into_iter().map(trial).collect::<Result<Vec<_>>>()?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "backend": "native", "seed": 1701, "tags": TAGS, "rows": ROWS, "batch": BATCH,
            "epochNs": BASE.to_string(), "periodNs": 10_000_000, "trials": trials
        }))?
    );
    Ok(())
}

#[test]
fn native_numeric_ledger_closes_after_reopen_and_all_layouts_round_trip() -> Result<()> {
    let report = trial("random")?;
    for phase in ["initial", "ingested", "settled"] {
        let sizes = &report[phase];
        let parts = ["catalogueAndOther", "parquet", "walData", "witness"]
            .map(|column| sizes[column].as_u64().unwrap());
        assert_eq!(sizes["total"], parts.into_iter().sum::<u64>());
    }
    assert_eq!(report["verifiedReceipts"], ROWS);
    assert_eq!(report["verifiedRaw"], ROWS);
    assert_eq!(report["initial"]["witness"], 48);
    assert_eq!(report["ingested"]["witness"], 48 + 56 * (ROWS / BATCH));
    assert_eq!(report["settled"]["witness"], 104);
    let layouts = report["layouts"].as_array().unwrap();
    assert!(layouts.iter().any(|entry| entry["name"] == "split"));
    for entry in layouts {
        let columns = entry["columns"].as_object().unwrap();
        let data = columns.values().map(|n| n.as_u64().unwrap()).sum::<u64>();
        let framing = entry["framingAndIndexes"].as_u64().unwrap();
        assert_eq!(entry["bytes"], data + framing);
    }
    Ok(())
}
