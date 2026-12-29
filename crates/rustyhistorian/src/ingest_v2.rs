// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Shared collector and server JSON contract for POST /v2/ingest.
use std::{fmt, str::FromStr};

use crate::{
    Batch, CommitPosition, MAX_BATCH_ROWS, NewEvent, Quality, Receipt, SourceId, SourceTime, TagId,
    Value,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

#[derive(Clone, Copy)]
pub struct Decimal<T>(pub T);

impl<T: fmt::Display> Serialize for Decimal<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de, T: fmt::Display + FromStr> Deserialize<'de> for Decimal<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let number = text
            .parse::<T>()
            .map_err(|_| de::Error::custom("expected a canonical decimal string"))?;
        if text == number.to_string() {
            Ok(Self(number))
        } else {
            Err(de::Error::custom("expected a canonical decimal string"))
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WriteRequest {
    pub source: Decimal<i64>,
    epoch: Decimal<i64>,
    #[serde(deserialize_with = "bounded_rows")]
    events: Vec<WireEvent>,
}

fn bounded_rows<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    struct Rows<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Rows<T> {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "an array with at most {MAX_BATCH_ROWS} events")
        }

        fn visit_seq<A: de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut events =
                Vec::with_capacity(sequence.size_hint().unwrap_or(0).min(MAX_BATCH_ROWS));
            while let Some(event) = sequence.next_element()? {
                if events.len() == MAX_BATCH_ROWS {
                    return Err(de::Error::custom("array exceeds the row limit"));
                }
                events.push(event);
            }
            Ok(events)
        }
    }

    deserializer.deserialize_seq(Rows(std::marker::PhantomData))
}

impl From<WriteRequest> for Batch {
    fn from(request: WriteRequest) -> Self {
        Self {
            source: SourceId(request.source.0),
            epoch: request.epoch.0,
            events: request.events.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WireEvent {
    tag: Decimal<i64>,
    event_id: String,
    event_time: WireTime,
    value: Option<WireValue>,
    quality: Quality,
}

impl From<WireEvent> for NewEvent {
    fn from(event: WireEvent) -> Self {
        Self {
            tag: TagId(event.tag.0),
            event_id: event.event_id,
            event_time: SourceTime {
                unix_nanos: event.event_time.unix_nanos.0,
                precision: event.event_time.precision,
                offset_minutes: event.event_time.offset_minutes,
            },
            value: event.value.map(Into::into),
            quality: event.quality,
        }
    }
}

impl From<NewEvent> for WireEvent {
    fn from(event: NewEvent) -> Self {
        Self {
            tag: Decimal(event.tag.0),
            event_id: event.event_id,
            event_time: WireTime {
                unix_nanos: Decimal(event.event_time.unix_nanos),
                precision: event.event_time.precision,
                offset_minutes: event.event_time.offset_minutes,
            },
            value: event.value.map(Into::into),
            quality: event.quality,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WireTime {
    unix_nanos: Decimal<i64>,
    precision: u8,
    offset_minutes: Option<i16>,
}

#[derive(Deserialize, Serialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum WireValue {
    Float(f64),
    Signed(Decimal<i64>),
    Unsigned(Decimal<u64>),
    Boolean(bool),
    Text(String),
}

impl From<WireValue> for Value {
    fn from(value: WireValue) -> Self {
        match value {
            WireValue::Float(value) => Self::Float(value),
            WireValue::Signed(value) => Self::Signed(value.0),
            WireValue::Unsigned(value) => Self::Unsigned(value.0),
            WireValue::Boolean(value) => Self::Boolean(value),
            WireValue::Text(value) => Self::Text(value),
        }
    }
}

impl From<Value> for WireValue {
    fn from(value: Value) -> Self {
        match value {
            Value::Float(value) => Self::Float(value),
            Value::Signed(value) => Self::Signed(Decimal(value)),
            Value::Unsigned(value) => Self::Unsigned(Decimal(value)),
            Value::Boolean(value) => Self::Boolean(value),
            Value::Text(value) => Self::Text(value),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WriteResponse {
    #[serde(deserialize_with = "bounded_rows")]
    pub receipts: Vec<WireReceipt>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WireReceipt {
    event_id: String,
    position: WirePosition,
    received_ns: Decimal<i64>,
    replayed: bool,
}

impl From<Receipt> for WireReceipt {
    fn from(receipt: Receipt) -> Self {
        Self {
            event_id: receipt.event_id,
            position: receipt.position.into(),
            received_ns: Decimal(receipt.received_ns),
            replayed: receipt.replayed,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WirePosition {
    sequence: Decimal<i64>,
    row: u32,
}

impl From<CommitPosition> for WirePosition {
    fn from(position: CommitPosition) -> Self {
        Self {
            sequence: Decimal(position.sequence),
            row: position.row,
        }
    }
}

pub const MAX_JSON_BYTES: usize = 8 * 1024 * 1024;

impl From<Batch> for WriteRequest {
    fn from(batch: Batch) -> Self {
        Self {
            source: Decimal(batch.source.0),
            epoch: Decimal(batch.epoch),
            events: batch.events.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<WireReceipt> for Receipt {
    fn from(reply: WireReceipt) -> Self {
        Self {
            event_id: reply.event_id,
            position: CommitPosition {
                sequence: reply.position.sequence.0,
                row: reply.position.row,
            },
            received_ns: reply.received_ns.0,
            replayed: reply.replayed,
        }
    }
}
