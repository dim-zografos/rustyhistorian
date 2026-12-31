// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

pub(super) use rustyhistorian::ingest_v2::{Decimal, WriteRequest, WriteResponse};
use rustyhistorian::{
    AggregateStatus, Measurement, NumericAggregate, TagId, TimeRange,
    ingest_v2::{WireEvent, WirePosition},
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Query {
    Compare {
        tag: Decimal<i64>,
        range: WireRange,
        max_rows: u32,
    },
    MultiRaw {
        tags: Vec<Decimal<i64>>,
        range: WireRange,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
        max_rows_per_tag: u32,
    },
    Raw {
        tag: Decimal<i64>,
        range: WireRange,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
        max_rows: u32,
        after: Option<String>,
    },
    First {
        tag: Decimal<i64>,
        range: WireRange,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
    },
    Latest {
        tag: Decimal<i64>,
        range: WireRange,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
    },
    Interpolated {
        tag: Decimal<i64>,
        at_ns: Decimal<i64>,
        max_gap_ns: Decimal<i64>,
        max_samples: u32,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
    },
    TimeWeighted {
        tag: Decimal<i64>,
        range: WireRange,
        max_hold_ns: Decimal<i64>,
        max_samples: u32,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
    },
    Intervals {
        tag: Decimal<i64>,
        range: WireRange,
        width_ns: Decimal<i64>,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
    },
    Aggregate {
        tag: Decimal<i64>,
        range: WireRange,
        #[serde(default)]
        version: rustyhistorian::HistoryVersion,
        max_samples: u32,
    },
}

impl Query {
    pub(super) fn allowed(&self, principal: &super::Principal) -> bool {
        match self {
            Self::MultiRaw { tags, .. } => {
                !tags.is_empty() && tags.iter().all(|tag| principal.can_read(TagId(tag.0)))
            }
            Self::Compare { tag, .. }
            | Self::Raw { tag, .. }
            | Self::First { tag, .. }
            | Self::Latest { tag, .. }
            | Self::TimeWeighted { tag, .. }
            | Self::Interpolated { tag, .. }
            | Self::Intervals { tag, .. }
            | Self::Aggregate { tag, .. } => principal.can_read(TagId(tag.0)),
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WireRange {
    start_ns: Decimal<i64>,
    end_ns: Option<Decimal<i64>>,
}

impl From<WireRange> for TimeRange {
    fn from(range: WireRange) -> Self {
        Self {
            start_ns: range.start_ns.0,
            end_ns: range.end_ns.map(|end| end.0),
        }
    }
}

impl From<TimeRange> for WireRange {
    fn from(range: TimeRange) -> Self {
        Self {
            start_ns: Decimal(range.start_ns),
            end_ns: range.end_ns.map(Decimal),
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum QueryResponse {
    Comparison {
        original: Vec<Observation>,
        latest: Vec<Observation>,
    },
    Multi {
        series: Vec<Vec<Observation>>,
    },
    Page {
        rows: Vec<Observation>,
        next: Option<String>,
    },
    Endpoint {
        observation: Option<Observation>,
    },
    Interpolated {
        at_ns: Decimal<i64>,
        status: AggregateStatus,
        value: Option<f64>,
        observed: Option<Observation>,
    },
    TimeWeighted {
        range: WireRange,
        status: AggregateStatus,
        average: Option<f64>,
        covered_ns: Decimal<u64>,
        invalid_ns: Decimal<u64>,
        missing_ns: Decimal<u64>,
    },
    Intervals {
        buckets: Vec<Interval>,
    },
    Aggregate(Box<Aggregate>),
}

#[derive(Serialize)]
pub(super) struct Observation {
    #[serde(skip_serializing_if = "Option::is_none")]
    operation: Option<serde_json::Value>,
    source: Decimal<i64>,
    epoch: Decimal<i64>,
    event: WireEvent,
    received_ns: Decimal<i64>,
    metadata_revision: Decimal<i64>,
    position: WirePosition,
}

impl From<Measurement> for Observation {
    fn from(row: Measurement) -> Self {
        Self {
            operation: match row.operation {
                rustyhistorian::Operation::Process => None,
                rustyhistorian::Operation::Import => Some(serde_json::json!({"kind":"import"})),
                rustyhistorian::Operation::Revision {
                    actor,
                    reason,
                    last_ns,
                    rows,
                } => Some(
                    serde_json::json!({"kind":"revision","actor":actor,"reason":reason,"last_ns":Decimal(last_ns),"rows":rows}),
                ),
            },
            source: Decimal(row.source.0),
            epoch: Decimal(row.epoch),
            event: row.event.into(),
            received_ns: Decimal(row.received_ns),
            metadata_revision: Decimal(row.metadata_revision),
            position: row.position.into(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct Aggregate {
    range: WireRange,
    status: AggregateStatus,
    eligible: u32,
    excluded: u32,
    minimum: Option<Observation>,
    maximum: Option<Observation>,
    average: Option<f64>,
}

impl From<NumericAggregate> for Aggregate {
    fn from(stats: NumericAggregate) -> Self {
        Self {
            range: stats.range.into(),
            status: stats.status,
            eligible: stats.eligible,
            excluded: stats.excluded,
            minimum: stats.minimum.map(Into::into),
            maximum: stats.maximum.map(Into::into),
            average: stats.average,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Interval {
    range: WireRange,
    status: AggregateStatus,
    count: Decimal<u64>,
    good: Decimal<u64>,
    uncertain: Decimal<u64>,
    bad: Decimal<u64>,
    unknown: Decimal<u64>,
    first: Option<Observation>,
    last: Option<Observation>,
    minimum: Option<Observation>,
    maximum: Option<Observation>,
    average: Option<f64>,
}
impl From<rustyhistorian::Interval> for Interval {
    fn from(b: rustyhistorian::Interval) -> Self {
        Self {
            range: b.range.into(),
            status: b.status,
            count: Decimal(b.count),
            good: Decimal(b.good),
            uncertain: Decimal(b.uncertain),
            bad: Decimal(b.bad),
            unknown: Decimal(b.unknown),
            first: b.first.map(Into::into),
            last: b.last.map(Into::into),
            minimum: b.minimum.map(Into::into),
            maximum: b.maximum.map(Into::into),
            average: b.average,
        }
    }
}
