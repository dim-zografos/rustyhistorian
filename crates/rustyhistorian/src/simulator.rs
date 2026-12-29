// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, Write};

use rustyhistorian::{
    Batch, NewEvent, Quality, QualityClass, SourceId, SourceStatus, SourceTime, TagDefinition,
    TagId, Value, ValueKind,
};

use crate::control::{Request, write_line};

const EPOCH: i64 = 1;
const SOURCE: SourceId = SourceId(1);
const BATCH_ROWS: u32 = 512;
const START_NS: i64 = 1_767_225_600_000_000_000;
const KINDS: [ValueKind; 5] = [
    ValueKind::Float,
    ValueKind::Signed,
    ValueKind::Unsigned,
    ValueKind::Boolean,
    ValueKind::Text,
];

pub(crate) fn generate(seed: u64, rows: u32, mut output: impl Write) -> io::Result<()> {
    if !(1..=1_000_000).contains(&rows) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "rows must be 1–1,000,000",
        ));
    }
    write_line(
        &mut output,
        &Request::RegisterSource {
            source: SOURCE,
            epoch: EPOCH,
        },
    )?;
    for (index, kind) in KINDS.into_iter().enumerate() {
        write_line(
            &mut output,
            &Request::RegisterTag {
                tag: TagDefinition {
                    id: TagId(index as i64 + 1),
                    source: SOURCE,
                    kind,
                },
            },
        )?;
    }

    let mut generator = SyntheticSamples {
        seed,
        random: seed,
        previous: None,
    };
    for from in (0..rows).step_by(BATCH_ROWS as usize) {
        let end = (from + BATCH_ROWS).min(rows);
        let events = (from..end).map(|row| generator.sample(row)).collect();
        write_line(
            &mut output,
            &Request::Ingest {
                batch: Batch {
                    source: SOURCE,
                    epoch: EPOCH,
                    events,
                },
            },
        )?;
    }
    Ok(())
}

struct SyntheticSamples {
    seed: u64,
    random: u64,
    previous: Option<NewEvent>,
}

impl SyntheticSamples {
    fn sample(&mut self, row: u32) -> NewEvent {
        if row.is_multiple_of(17)
            && let Some(previous) = &self.previous
        {
            return previous.clone();
        }
        let random = self.next_random();
        let tag_index = (row % KINDS.len() as u32) as usize;
        let value = match KINDS[tag_index] {
            ValueKind::Float => Value::Float(f64::from(row / 40) + (random % 4) as f64 / 16.0),
            ValueKind::Signed => Value::Signed(i64::from(row) - 100),
            ValueKind::Unsigned => Value::Unsigned(random),
            ValueKind::Boolean => Value::Boolean((row / 25) % 2 == 0),
            ValueKind::Text => Value::Text(format!("cycle-{}-λ", row / 125)),
        };
        let (class, code) = if row.is_multiple_of(29) {
            (QualityClass::Bad, 0)
        } else if row.is_multiple_of(23) {
            (QualityClass::Uncertain, 64)
        } else {
            (QualityClass::Good, 192)
        };
        let time_index = if row.is_multiple_of(13) {
            row.saturating_sub(12)
        } else {
            row
        };
        let event = NewEvent {
            tag: TagId(tag_index as i64 + 1),
            event_id: format!("{:016x}-{row}", self.seed),
            event_time: SourceTime {
                unix_nanos: START_NS + i64::from(time_index) * 1_000_000,
                precision: 3,
                offset_minutes: Some(0),
            },
            value: (class != QualityClass::Bad).then_some(value),
            quality: Quality {
                class,
                original: Some(SourceStatus {
                    scheme: "forge-synthetic".into(),
                    code,
                    mapping_revision: 1,
                }),
            },
        };
        self.previous = Some(event.clone());
        event
    }

    // SplitMix64 for repeatable test values.
    fn next_random(&mut self) -> u64 {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.random;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }
}
