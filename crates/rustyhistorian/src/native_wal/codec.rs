// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{
    CommitPosition, Error, MAX_BATCH_PAYLOAD_BYTES, MAX_BATCH_ROWS, MAX_INGEST_GROUP_BATCHES,
    Measurement, NewEvent, Quality, SourceId, SourceStatus, SourceTime, TagId, Value, ValueKind,
    journal,
};

pub(super) const MAX_ROWS: usize = MAX_BATCH_ROWS * MAX_INGEST_GROUP_BATCHES;
pub(super) const MAX_PAYLOAD: usize =
    MAX_BATCH_PAYLOAD_BYTES * MAX_INGEST_GROUP_BATCHES + MAX_ROWS * 96 + 4;

pub(super) fn encode(rows: &[Measurement], out: &mut Vec<u8>) {
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    for row in rows {
        let event = &row.event;
        for field in [
            row.source.0,
            row.epoch,
            row.position.sequence,
            event.tag.0,
            event.event_time.unix_nanos,
            row.received_ns,
            row.metadata_revision,
        ] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(&row.position.row.to_le_bytes());
        out.push(event.event_time.precision);
        out.extend_from_slice(
            &event
                .event_time
                .offset_minutes
                .unwrap_or(i16::MIN)
                .to_le_bytes(),
        );
        string(out, &event.event_id);
        string(out, &row.operation.encode());
        match &event.value {
            None => out.push(u8::MAX),
            Some(value) => {
                out.push(journal::kind_code(value.kind()) as u8);
                match value {
                    Value::Float(value) => out.extend_from_slice(&value.to_le_bytes()),
                    Value::Signed(value) => out.extend_from_slice(&value.to_le_bytes()),
                    Value::Unsigned(value) => out.extend_from_slice(&value.to_le_bytes()),
                    Value::Boolean(value) => out.push(u8::from(*value)),
                    Value::Text(value) => string(out, value),
                }
            }
        }
        out.push(journal::quality_code(event.quality.class) as u8);
        if let Some(status) = &event.quality.original {
            out.push(1);
            string(out, &status.scheme);
            out.extend_from_slice(&status.code.to_le_bytes());
            out.extend_from_slice(&status.mapping_revision.to_le_bytes());
        } else {
            out.push(0);
        }
    }
}

fn string(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
}

pub(super) fn decode(payload: &[u8], previous: i64) -> Result<Vec<Measurement>, Error> {
    let mut reader = Reader(payload);
    let count = u32::from_le_bytes(reader.next()?) as usize;
    if !(1..=MAX_ROWS).contains(&count) || count > reader.0.len() / 67 {
        return Err(Error::Integrity("invalid WAL row count"));
    }
    let mut rows: Vec<Measurement> = Vec::with_capacity(count);
    let mut sequence = previous;
    let mut logical_batches = 0;
    for _ in 0..count {
        let row = reader.measurement()?;
        if row.source.0 <= 0
            || row.epoch <= 0
            || row.metadata_revision <= 0
            || row.position.row as usize >= MAX_BATCH_ROWS
        {
            return Err(Error::Integrity("invalid WAL observation metadata"));
        }
        if row.position.sequence != sequence {
            if sequence.checked_add(1) != Some(row.position.sequence) {
                return Err(Error::Integrity("WAL sequence gap"));
            }
            sequence = row.position.sequence;
            logical_batches += 1;
            if logical_batches > MAX_INGEST_GROUP_BATCHES {
                return Err(Error::Integrity(
                    "WAL group contains too many logical batches",
                ));
            }
        } else if !rows.last().is_some_and(|last| {
            last.position.sequence == sequence
                && last.position.row < row.position.row
                && last.source == row.source
                && last.epoch == row.epoch
                && last.received_ns == row.received_ns
        }) {
            return Err(Error::Integrity("invalid WAL commit position"));
        }
        row.event
            .validate()
            .map_err(|_| Error::Integrity("invalid WAL observation"))?;
        rows.push(row);
    }
    if !reader.0.is_empty() {
        return Err(Error::Integrity("WAL payload has trailing bytes"));
    }
    Ok(rows)
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn next<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (first, rest) = self
            .0
            .split_first_chunk()
            .ok_or(Error::Integrity("truncated WAL payload"))?;
        self.0 = rest;
        Ok(*first)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.next::<1>()?[0])
    }

    fn string(&mut self) -> Result<String, Error> {
        let size = usize::from(u16::from_le_bytes(self.next()?));
        let data = self
            .0
            .split_off(..size)
            .ok_or(Error::Integrity("truncated WAL string"))?;
        String::from_utf8(data.to_vec()).map_err(|_| Error::Integrity("invalid WAL UTF-8"))
    }

    fn measurement(&mut self) -> Result<Measurement, Error> {
        let source = SourceId(i64::from_le_bytes(self.next()?));
        let epoch = i64::from_le_bytes(self.next()?);
        let sequence = i64::from_le_bytes(self.next()?);
        let tag = TagId(i64::from_le_bytes(self.next()?));
        let unix_nanos = i64::from_le_bytes(self.next()?);
        let received_ns = i64::from_le_bytes(self.next()?);
        let metadata_revision = i64::from_le_bytes(self.next()?);
        let row = u32::from_le_bytes(self.next()?);
        let precision = self.byte()?;
        let offset = i16::from_le_bytes(self.next()?);
        let event_id = self.string()?;
        let operation = crate::Operation::decode(&self.string()?, unix_nanos)?;
        let kind = self.byte()?;
        let value = if kind == u8::MAX {
            None
        } else {
            Some(match journal::decode_kind(i64::from(kind))? {
                ValueKind::Float => Value::Float(f64::from_le_bytes(self.next()?)),
                ValueKind::Signed => Value::Signed(i64::from_le_bytes(self.next()?)),
                ValueKind::Unsigned => Value::Unsigned(u64::from_le_bytes(self.next()?)),
                ValueKind::Boolean => Value::Boolean(self.boolean()?),
                ValueKind::Text => Value::Text(self.string()?),
            })
        };
        let class = journal::decode_quality(i64::from(self.byte()?))?;
        let original = if self.boolean()? {
            Some(SourceStatus {
                scheme: self.string()?,
                code: u32::from_le_bytes(self.next()?),
                mapping_revision: u32::from_le_bytes(self.next()?),
            })
        } else {
            None
        };
        Ok(Measurement {
            operation,
            source,
            epoch,
            received_ns,
            metadata_revision,
            position: CommitPosition { sequence, row },
            event: NewEvent {
                tag,
                event_id,
                event_time: SourceTime {
                    unix_nanos,
                    precision,
                    offset_minutes: (offset != i16::MIN).then_some(offset),
                },
                value,
                quality: Quality { class, original },
            },
        })
    }

    fn boolean(&mut self) -> Result<bool, Error> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Integrity("invalid WAL boolean")),
        }
    }
}
