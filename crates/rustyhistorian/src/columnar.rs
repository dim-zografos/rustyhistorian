// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{collections::HashMap, sync::Arc};

use arrow_array::{
    Array, ArrayRef, BooleanArray, Float64Array, Int16Array, Int64Array, RecordBatch, StringArray,
    TimestampNanosecondArray, UInt8Array, UInt32Array, UInt64Array,
};
use arrow_schema::{Field, Schema};

use crate::{
    CommitPosition, Error, Measurement, NewEvent, Quality, SourceId, SourceStatus, SourceTime,
    TagId, Value, ValueKind, journal,
};

pub(crate) fn batch(kind: ValueKind, rows: &[Measurement]) -> Result<RecordBatch, Error> {
    build(kind, rows, false)
}

pub(crate) fn archive_batch(kind: ValueKind, rows: &[Measurement]) -> Result<RecordBatch, Error> {
    build(kind, rows, true)
}

fn build(kind: ValueKind, rows: &[Measurement], archive: bool) -> Result<RecordBatch, Error> {
    let mut columns: Vec<(&str, bool, ArrayRef)> = vec![
        (
            "source_id",
            false,
            Arc::new(Int64Array::from_iter_values(
                rows.iter().map(|r| r.source.0),
            )),
        ),
        (
            "epoch",
            false,
            Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.epoch))),
        ),
        (
            "event_id",
            false,
            Arc::new(StringArray::from_iter_values(
                rows.iter().map(|r| r.event.event_id.as_str()),
            )),
        ),
        (
            "tag_id",
            false,
            Arc::new(Int64Array::from_iter_values(
                rows.iter().map(|r| r.event.tag.0),
            )),
        ),
        (
            "event_ns",
            false,
            Arc::new(
                TimestampNanosecondArray::from_iter_values(
                    rows.iter().map(|r| r.event.event_time.unix_nanos),
                )
                .with_timezone("UTC"),
            ),
        ),
        (
            "precision",
            false,
            Arc::new(UInt8Array::from_iter_values(
                rows.iter().map(|r| r.event.event_time.precision),
            )),
        ),
        (
            "offset_minutes",
            true,
            Arc::new(Int16Array::from_iter(
                rows.iter().map(|r| r.event.event_time.offset_minutes),
            )),
        ),
        (
            "received_ns",
            false,
            Arc::new(
                TimestampNanosecondArray::from_iter_values(rows.iter().map(|r| r.received_ns))
                    .with_timezone("UTC"),
            ),
        ),
        (
            "revision",
            false,
            Arc::new(Int64Array::from_iter_values(
                rows.iter().map(|r| r.metadata_revision),
            )),
        ),
        ("value", true, values(kind, rows)?),
        (
            "quality",
            false,
            Arc::new(UInt8Array::from_iter_values(
                rows.iter()
                    .map(|r| journal::quality_code(r.event.quality.class) as u8),
            )),
        ),
        (
            "status_scheme",
            true,
            Arc::new(StringArray::from_iter(rows.iter().map(|r| {
                r.event.quality.original.as_ref().map(|s| s.scheme.as_str())
            }))),
        ),
        (
            "status_code",
            true,
            Arc::new(UInt32Array::from_iter(
                rows.iter()
                    .map(|r| r.event.quality.original.as_ref().map(|s| s.code)),
            )),
        ),
        (
            "mapping_revision",
            true,
            Arc::new(UInt32Array::from_iter(rows.iter().map(|r| {
                r.event
                    .quality
                    .original
                    .as_ref()
                    .map(|s| s.mapping_revision)
            }))),
        ),
        (
            "sequence",
            false,
            Arc::new(Int64Array::from_iter_values(
                rows.iter().map(|r| r.position.sequence),
            )),
        ),
        (
            "row_index",
            false,
            Arc::new(UInt32Array::from_iter_values(
                rows.iter().map(|r| r.position.row),
            )),
        ),
    ];
    // Process-only segments omit the operation stream. DataFusion supplies
    // NULL for that missing nullable field in the shared logical schema.
    if !archive
        || rows
            .iter()
            .any(|r| r.operation != crate::Operation::Process)
    {
        columns.push((
            "operation",
            true,
            Arc::new(StringArray::from_iter_values(
                rows.iter().map(|r| r.operation.encode()),
            )),
        ));
    }
    let fields = columns
        .iter()
        .map(|(name, nullable, array)| Field::new(*name, array.data_type().clone(), *nullable))
        .collect::<Vec<_>>();
    let metadata = HashMap::from([("forgehistorian.segment_format".to_owned(), "2".to_owned())]);
    let schema = Arc::new(Schema::new(fields).with_metadata(metadata));
    let arrays = columns.into_iter().map(|(_, _, array)| array).collect();
    Ok(RecordBatch::try_new(schema, arrays)?)
}

fn values(kind: ValueKind, rows: &[Measurement]) -> Result<ArrayRef, Error> {
    if rows
        .iter()
        .any(|row| row.event.value.as_ref().is_some_and(|v| v.kind() != kind))
    {
        return Err(Error::Integrity("mixed value kinds in a typed batch"));
    }

    let input = rows.iter().map(|row| row.event.value.as_ref());
    Ok(match kind {
        ValueKind::Float => Arc::new(Float64Array::from_iter(input.map(|value| match value {
            Some(Value::Float(value)) => Some(*value),
            _ => None,
        }))),
        ValueKind::Signed => Arc::new(Int64Array::from_iter(input.map(|value| match value {
            Some(Value::Signed(value)) => Some(*value),
            _ => None,
        }))),
        ValueKind::Unsigned => Arc::new(UInt64Array::from_iter(input.map(|value| match value {
            Some(Value::Unsigned(value)) => Some(*value),
            _ => None,
        }))),
        ValueKind::Boolean => Arc::new(BooleanArray::from_iter(input.map(|value| match value {
            Some(Value::Boolean(value)) => Some(*value),
            _ => None,
        }))),
        ValueKind::Text => Arc::new(StringArray::from_iter(input.map(|value| match value {
            Some(Value::Text(value)) => Some(value.as_str()),
            _ => None,
        }))),
    })
}

pub(crate) fn measurements(
    kind: ValueKind,
    batch: &RecordBatch,
) -> Result<Vec<Measurement>, Error> {
    let sources = array::<Int64Array>(batch, "source_id", true)?;
    let epochs = array::<Int64Array>(batch, "epoch", true)?;
    let ids = array::<StringArray>(batch, "event_id", true)?;
    let ops = batch
        .column_by_name("operation")
        .map(|_| array::<StringArray>(batch, "operation", false))
        .transpose()?;
    let tags = array::<Int64Array>(batch, "tag_id", true)?;
    let events = array::<TimestampNanosecondArray>(batch, "event_ns", true)?;
    let precision = array::<UInt8Array>(batch, "precision", true)?;
    let offsets = array::<Int16Array>(batch, "offset_minutes", false)?;
    let received = array::<TimestampNanosecondArray>(batch, "received_ns", true)?;
    let revisions = array::<Int64Array>(batch, "revision", true)?;
    let quality = array::<UInt8Array>(batch, "quality", true)?;
    let schemes = array::<StringArray>(batch, "status_scheme", false)?;
    let codes = array::<UInt32Array>(batch, "status_code", false)?;
    let mappings = array::<UInt32Array>(batch, "mapping_revision", false)?;
    let sequences = array::<Int64Array>(batch, "sequence", true)?;
    let indices = array::<UInt32Array>(batch, "row_index", true)?;

    let mut measurements = Vec::with_capacity(batch.num_rows());
    for (index, value) in read_values(kind, batch)?.into_iter().enumerate() {
        let original = match (
            schemes.is_null(index),
            codes.is_null(index),
            mappings.is_null(index),
        ) {
            (true, true, true) => None,
            (false, false, false) => Some(SourceStatus {
                scheme: schemes.value(index).into(),
                code: codes.value(index),
                mapping_revision: mappings.value(index),
            }),
            _ => return Err(Error::Integrity("incomplete columnar source status")),
        };
        let event = NewEvent {
            tag: TagId(tags.value(index)),
            event_id: ids.value(index).into(),
            event_time: SourceTime {
                unix_nanos: events.value(index),
                precision: precision.value(index),
                offset_minutes: (!offsets.is_null(index)).then(|| offsets.value(index)),
            },
            value,
            quality: Quality {
                class: journal::decode_quality(i64::from(quality.value(index)))?,
                original,
            },
        };
        event
            .validate()
            .map_err(|_| Error::Integrity("columnar observation violates its domain"))?;
        measurements.push(Measurement {
            operation: crate::Operation::decode(
                ops.filter(|a| a.is_valid(index))
                    .map_or("", |a| a.value(index)),
                event.event_time.unix_nanos,
            )?,
            source: SourceId(sources.value(index)),
            epoch: epochs.value(index),
            event,
            received_ns: received.value(index),
            metadata_revision: revisions.value(index),
            position: CommitPosition {
                sequence: sequences.value(index),
                row: indices.value(index),
            },
        });
    }
    Ok(measurements)
}

fn array<'a, A: Array + 'static>(
    batch: &'a RecordBatch,
    name: &str,
    required: bool,
) -> Result<&'a A, Error> {
    let array = batch
        .column_by_name(name)
        .and_then(|column| column.as_any().downcast_ref::<A>())
        .ok_or(Error::Integrity("columnar data is missing a typed column"))?;
    if required && array.null_count() > 0 {
        return Err(Error::Integrity(
            "columnar data has NULL in a required column",
        ));
    }
    Ok(array)
}

fn read_values(kind: ValueKind, batch: &RecordBatch) -> Result<Vec<Option<Value>>, Error> {
    Ok(match kind {
        ValueKind::Float => array::<Float64Array>(batch, "value", false)?
            .iter()
            .map(|value| value.map(Value::Float))
            .collect(),
        ValueKind::Signed => array::<Int64Array>(batch, "value", false)?
            .iter()
            .map(|value| value.map(Value::Signed))
            .collect(),
        ValueKind::Unsigned => array::<UInt64Array>(batch, "value", false)?
            .iter()
            .map(|value| value.map(Value::Unsigned))
            .collect(),
        ValueKind::Boolean => array::<BooleanArray>(batch, "value", false)?
            .iter()
            .map(|value| value.map(Value::Boolean))
            .collect(),
        ValueKind::Text => array::<StringArray>(batch, "value", false)?
            .iter()
            .map(|value| value.map(|value| Value::Text(value.into())))
            .collect(),
    })
}
