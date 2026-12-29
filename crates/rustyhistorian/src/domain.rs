// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

use crate::Error;

pub const MAX_BATCH_ROWS: usize = 4_096;
pub const MAX_BATCH_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_QUERY_ROWS: u32 = 4_096;
pub const MAX_QUERY_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct TagId(pub i64);

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct SourceId(pub i64);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    Float,
    Signed,
    Unsigned,
    Boolean,
    Text,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Value {
    Float(f64),
    Signed(i64),
    Unsigned(u64),
    Boolean(bool),
    Text(String),
}

impl Value {
    pub fn kind(&self) -> ValueKind {
        match self {
            Self::Float(_) => ValueKind::Float,
            Self::Signed(_) => ValueKind::Signed,
            Self::Unsigned(_) => ValueKind::Unsigned,
            Self::Boolean(_) => ValueKind::Boolean,
            Self::Text(_) => ValueKind::Text,
        }
    }

    fn payload_bytes(&self) -> usize {
        match self {
            Self::Text(value) => value.len(),
            Self::Boolean(_) => 1,
            _ => 8,
        }
    }

    fn validate(&self) -> Result<(), Error> {
        match self {
            Self::Float(value) if !value.is_finite() => {
                Err(Error::Invalid("float observations must be finite"))
            }
            Self::Text(value) if value.len() > MAX_TEXT_BYTES => {
                Err(Error::Invalid("text exceeds 16 KiB"))
            }
            _ => Ok(()),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits(),
            (Self::Signed(a), Self::Signed(b)) => a == b,
            (Self::Unsigned(a), Self::Unsigned(b)) => a == b,
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceTime {
    pub unix_nanos: i64,
    pub precision: u8,
    pub offset_minutes: Option<i16>,
}

impl SourceTime {
    fn validate(self) -> Result<(), Error> {
        if self.precision > 9 || self.unix_nanos % 10_i64.pow(u32::from(9 - self.precision)) != 0 {
            return Err(Error::Invalid("source time exceeds its declared precision"));
        }
        if self
            .offset_minutes
            .is_some_and(|offset| !(-1_439..=1_439).contains(&offset))
        {
            return Err(Error::Invalid("invalid source time offset"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityClass {
    Good,
    Uncertain,
    Bad,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceStatus {
    pub scheme: String,
    pub code: u32,
    pub mapping_revision: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Quality {
    pub class: QualityClass,
    pub original: Option<SourceStatus>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewEvent {
    pub tag: TagId,
    pub event_id: String,
    pub event_time: SourceTime,
    pub value: Option<Value>,
    pub quality: Quality,
}

impl NewEvent {
    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self.tag.0 <= 0 {
            return Err(Error::Invalid("tag ID must be positive"));
        }
        if !identifier(&self.event_id, 128) {
            return Err(Error::Invalid("event ID must be 1–128 identifier bytes"));
        }
        self.event_time.validate()?;
        if let Some(value) = &self.value {
            value.validate()?;
        } else if self.quality.class == QualityClass::Good {
            return Err(Error::Invalid("good quality requires a sample value"));
        }
        if let Some(status) = &self.quality.original
            && (!identifier(&status.scheme, 64) || status.mapping_revision == 0)
        {
            return Err(Error::Invalid(
                "invalid original status scheme or mapping revision",
            ));
        }
        Ok(())
    }

    pub(crate) fn payload_bytes(&self) -> usize {
        self.event_id.len()
            + self.value.as_ref().map_or(0, Value::payload_bytes)
            + self
                .quality
                .original
                .as_ref()
                .map_or(0, |status| status.scheme.len())
    }

    pub(crate) fn same_process_content(&self, other: &Self) -> bool {
        self.tag == other.tag
            && self.event_time == other.event_time
            && self.value == other.value
            && self.quality == other.quality
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub source: SourceId,
    pub epoch: i64,
    pub events: Vec<NewEvent>,
}

impl Batch {
    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self.source.0 <= 0 || self.epoch <= 0 {
            return Err(Error::Invalid("source ID and epoch must be positive"));
        }
        if self.events.is_empty() || self.events.len() > MAX_BATCH_ROWS {
            return Err(Error::Capacity("batch must contain 1–4096 events"));
        }
        let mut bytes = 0;
        for event in &self.events {
            event.validate()?;
            bytes += event.payload_bytes();
            if bytes > MAX_BATCH_PAYLOAD_BYTES {
                return Err(Error::Capacity("batch payload exceeds 4 MiB"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TagDefinition {
    pub id: TagId,
    pub source: SourceId,
    pub kind: ValueKind,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommitPosition {
    pub sequence: i64,
    pub row: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Measurement {
    pub operation: crate::Operation,
    pub source: SourceId,
    pub epoch: i64,
    pub event: NewEvent,
    pub received_ns: i64,
    pub metadata_revision: i64,
    pub position: CommitPosition,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub event_id: String,
    pub position: CommitPosition,
    pub received_ns: i64,
    pub replayed: bool,
}

impl Measurement {
    pub(crate) fn receipt(&self, replayed: bool) -> Receipt {
        Receipt {
            event_id: self.event.event_id.clone(),
            position: self.position,
            received_ns: self.received_ns,
            replayed,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TimeRange {
    pub start_ns: i64,
    pub end_ns: Option<i64>,
}

impl TimeRange {
    pub(crate) fn validate(self, max_rows: u32) -> Result<(), Error> {
        if self.end_ns.is_some_and(|end_ns| end_ns <= self.start_ns) {
            return Err(Error::Invalid("query end must follow the start"));
        }
        if !(1..=MAX_QUERY_ROWS).contains(&max_rows) {
            return Err(Error::Capacity("query must specify a limit of 1–4096 rows"));
        }
        Ok(())
    }
}

pub(crate) fn identifier(text: &str, max_bytes: usize) -> bool {
    !text.is_empty()
        && text.len() <= max_bytes
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}
