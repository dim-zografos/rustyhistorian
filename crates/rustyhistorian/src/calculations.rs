// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Version selection and masking happen once in the shared raw snapshot.
//! Derived arithmetic only sees the ordered, retained, authorized anchors.
use crate::{
    AggregateStatus, Engine, Error, HistoryVersion, Measurement, QualityClass, QueryControl,
    RawSnapshot, TagId, TimeRange, Value, ValueKind,
    aggregate::{exact_units, rounded_mean},
    retention,
};
use num_bigint::BigInt;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Interpolated {
    pub at_ns: i64,
    pub status: AggregateStatus,
    pub value: Option<f64>,
    pub observed: Option<Measurement>,
}

#[derive(Debug, Serialize)]
pub struct TimeWeighted {
    pub range: TimeRange,
    pub status: AggregateStatus,
    pub average: Option<f64>,
    pub covered_ns: u64,
    pub invalid_ns: u64,
    pub missing_ns: u64,
}

pub struct InterpolatedSnapshot {
    raw: RawSnapshot,
    at: i64,
    gap: u64,
}

pub struct TimeWeightedSnapshot {
    raw: RawSnapshot,
    range: TimeRange,
    end: i64,
    hold: i64,
}

impl Engine {
    fn numeric_context(
        &self,
        tag: TagId,
        start: i64,
        context: TimeRange,
        max_samples: u32,
        version: HistoryVersion,
    ) -> Result<RawSnapshot, Error> {
        let cutoff = retention::cutoff(&self.connection)?;
        if start < cutoff {
            return Err(Error::OutsideRetention(cutoff));
        }
        let input = TimeRange {
            start_ns: context.start_ns.max(cutoff),
            ..context
        };
        let raw = self.raw_version_snapshot(tag, input, max_samples, version)?;
        if !matches!(
            raw.kind,
            ValueKind::Signed | ValueKind::Unsigned | ValueKind::Float
        ) {
            return Err(Error::Invalid("calculation requires numeric tag"));
        }
        Ok(raw)
    }

    /// Interpolate between immediate numeric anchors within the maximum total gap.
    pub fn interpolated_snapshot(
        &self,
        tag: TagId,
        at_ns: i64,
        max_gap_ns: i64,
        max_samples: u32,
        version: HistoryVersion,
    ) -> Result<InterpolatedSnapshot, Error> {
        if max_gap_ns <= 0 {
            return Err(Error::Invalid("maximum interpolation gap must be positive"));
        }
        let context = TimeRange {
            start_ns: at_ns.saturating_sub(max_gap_ns),
            end_ns: at_ns.saturating_add(max_gap_ns).checked_add(1),
        };
        Ok(InterpolatedSnapshot {
            raw: self.numeric_context(tag, at_ns, context, max_samples, version)?,
            at: at_ns,
            gap: max_gap_ns as u64,
        })
    }

    /// Average Good step support only. Durations use integer UTC nanoseconds.
    pub fn time_weighted_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        max_hold_ns: i64,
        max_samples: u32,
        version: HistoryVersion,
    ) -> Result<TimeWeightedSnapshot, Error> {
        range.validate(max_samples)?;
        let end = range.end_ns.ok_or(Error::Invalid(
            "time-weighted average requires a finite end",
        ))?;
        if max_hold_ns <= 0 {
            return Err(Error::Invalid("maximum hold must be positive"));
        }
        let context = TimeRange {
            start_ns: range.start_ns.saturating_sub(max_hold_ns - 1),
            ..range
        };
        Ok(TimeWeightedSnapshot {
            raw: self.numeric_context(tag, range.start_ns, context, max_samples, version)?,
            range,
            end,
            hold: max_hold_ns,
        })
    }
}

fn time(row: &Measurement) -> i64 {
    row.event.event_time.unix_nanos
}

fn usable(row: &Measurement) -> Option<&Value> {
    if row.event.quality.class == QualityClass::Good {
        row.event.value.as_ref()
    } else {
        None
    }
}

fn anchors(raw: RawSnapshot, control: &QueryControl) -> Result<Vec<Measurement>, Error> {
    let mut rows = raw.execute_with(control.clone())?;
    control.check()?;
    // The total order places the greatest commit last for a given timestamp.
    rows.reverse();
    rows.dedup_by_key(|row| time(row));
    rows.reverse();
    Ok(rows)
}

impl InterpolatedSnapshot {
    pub fn execute(self) -> Result<Interpolated, Error> {
        self.execute_with(QueryControl::default())
    }
    pub fn execute_with(self, control: QueryControl) -> Result<Interpolated, Error> {
        let rows = anchors(self.raw, &control)?;
        let mut result = Interpolated {
            at_ns: self.at,
            status: AggregateStatus::Missing,
            value: None,
            observed: None,
        };
        let index = rows.partition_point(|r| time(r) < self.at);
        let Some(right) = rows.get(index) else {
            return Ok(result);
        };
        if time(right) == self.at {
            result.observed = Some(right.clone());
            result.value = match usable(right) {
                Some(Value::Float(x)) => Some(*x),
                Some(v) => Some(rounded_mean(exact_units(v)?, 1)?),
                None => None,
            };
        } else {
            let Some(left) = rows[..index].last() else {
                return Ok(result);
            };
            let span = time(right).abs_diff(time(left));
            if span > self.gap {
                return Ok(result);
            }
            if let (Some(a), Some(b)) = (usable(left), usable(right)) {
                let total = exact_units(a)? * time(right).abs_diff(self.at)
                    + exact_units(b)? * self.at.abs_diff(time(left));
                result.value = Some(rounded_mean(total, span)?);
            }
        }
        result.status = if result.value.is_some() {
            AggregateStatus::Valid
        } else {
            AggregateStatus::Invalid
        };
        control.check()?;
        Ok(result)
    }
}

impl TimeWeightedSnapshot {
    pub fn execute(self) -> Result<TimeWeighted, Error> {
        self.execute_with(QueryControl::default())
    }
    pub fn execute_with(self, control: QueryControl) -> Result<TimeWeighted, Error> {
        let rows = anchors(self.raw, &control)?;
        let mut total = BigInt::ZERO;
        let mut covered = 0u64;
        let mut invalid = 0u64;
        for (i, row) in rows.iter().enumerate() {
            if i % 64 == 0 {
                control.check()?;
            }
            let start = self.range.start_ns.max(time(row));
            let end = rows
                .get(i + 1)
                .map_or(self.end, time)
                .min(time(row).saturating_add(self.hold));
            if end <= start {
                continue;
            }
            let duration = end.abs_diff(start);
            if let Some(value) = usable(row) {
                total += exact_units(value)? * duration;
                covered += duration;
            } else {
                invalid += duration;
            }
        }
        // Sorted non-overlapping intervals partition at most u64::MAX nanoseconds.
        let duration = self.end.abs_diff(self.range.start_ns);
        let status = if covered == duration {
            AggregateStatus::Valid
        } else if covered > 0 {
            AggregateStatus::Partial
        } else if invalid > 0 {
            AggregateStatus::Invalid
        } else {
            AggregateStatus::Missing
        };
        let average = (covered != 0)
            .then(|| rounded_mean(total, covered))
            .transpose()?;
        control.check()?;
        Ok(TimeWeighted {
            range: self.range,
            status,
            average,
            covered_ns: covered,
            invalid_ns: invalid,
            missing_ns: duration - covered - invalid,
        })
    }
}
