// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Bounded interval reductions at one commit cut. Input order is immaterial.
use crate::{
    AggregateStatus, Engine, Error, HistoryVersion, Measurement, QualityClass, QueryControl, TagId,
    TimeRange, ValueKind,
    aggregate::{exact_units, rounded_mean},
    lifetime::ReadPin,
    process::Visibility,
    segments,
};
use num_bigint::BigInt;
use rusqlite::Connection;
use serde::Serialize;
use std::path::PathBuf;

const MAX_BUCKETS: usize = 1024;
#[derive(Debug, Serialize)]
pub struct Interval {
    pub range: TimeRange,
    pub status: AggregateStatus,
    pub count: u64,
    pub good: u64,
    pub uncertain: u64,
    pub bad: u64,
    pub unknown: u64,
    pub first: Option<Measurement>,
    pub last: Option<Measurement>,
    pub minimum: Option<Measurement>,
    pub maximum: Option<Measurement>,
    pub average: Option<f64>,
}

#[derive(Default)]
struct Bucket {
    good: u64,
    uncertain: u64,
    bad: u64,
    unknown: u64,
    first: Option<Measurement>,
    last: Option<Measurement>,
    minimum: Option<(BigInt, Measurement)>,
    maximum: Option<(BigInt, Measurement)>,
    total: BigInt,
}

fn key(row: &Measurement) -> (i64, crate::CommitPosition) {
    (row.event.event_time.unix_nanos, row.position)
}
impl Bucket {
    fn add(&mut self, row: &Measurement) -> Result<(), Error> {
        if self.first.as_ref().is_none_or(|r| key(row) < key(r)) {
            self.first = Some(row.clone());
        }
        if self.last.as_ref().is_none_or(|r| key(row) > key(r)) {
            self.last = Some(row.clone());
        }
        match row.event.quality.class {
            QualityClass::Good => {
                self.good += 1;
                let units = exact_units(
                    row.event
                        .value
                        .as_ref()
                        .ok_or(Error::Integrity("missing good numeric value"))?,
                )?;
                self.total += &units;
                if self
                    .minimum
                    .as_ref()
                    .is_none_or(|(v, r)| units < *v || (units == *v && key(row) < key(r)))
                {
                    self.minimum = Some((units.clone(), row.clone()));
                }
                if self
                    .maximum
                    .as_ref()
                    .is_none_or(|(v, r)| units > *v || (units == *v && key(row) < key(r)))
                {
                    self.maximum = Some((units, row.clone()));
                }
            }
            QualityClass::Bad => self.bad += 1,
            QualityClass::Uncertain => self.uncertain += 1,
            QualityClass::Unknown => self.unknown += 1,
        }
        Ok(())
    }
    fn finish(self, range: TimeRange) -> Result<Interval, Error> {
        let excluded = self.bad + self.uncertain + self.unknown;
        let status = match (self.good, excluded) {
            (0, 0) => AggregateStatus::Missing,
            (0, _) => AggregateStatus::Invalid,
            (_, 0) => AggregateStatus::Valid,
            _ => AggregateStatus::Partial,
        };
        Ok(Interval {
            range,
            status,
            count: self.good + excluded,
            good: self.good,
            uncertain: self.uncertain,
            bad: self.bad,
            unknown: self.unknown,
            first: self.first,
            last: self.last,
            minimum: self.minimum.map(|(_, r)| r),
            maximum: self.maximum.map(|(_, r)| r),
            average: if self.good > 0 {
                Some(rounded_mean(self.total, self.good)?)
            } else {
                None
            },
        })
    }
}

struct Reduction {
    tag: TagId,
    start: i64,
    end: i64,
    width: i64,
    sequence: i64,
    visibility: Visibility,
    buckets: Vec<Bucket>,
}
impl Reduction {
    fn add(&mut self, row: &Measurement) -> Result<(), Error> {
        let ns = row.event.event_time.unix_nanos;
        if row.event.tag == self.tag
            && (self.start..self.end).contains(&ns)
            && row.position.sequence <= self.sequence
            && self.visibility.keep(row)
        {
            let i = ns.abs_diff(self.start) / self.width as u64;
            self.buckets[i as usize].add(row)?;
        }
        Ok(())
    }
}

pub struct IntervalSnapshot {
    root: PathBuf,
    db: Connection,
    kind: ValueKind,
    reduction: Reduction,
    _pin: ReadPin,
}
impl Engine {
    pub fn interval_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        width_ns: i64,
        version: HistoryVersion,
    ) -> Result<IntervalSnapshot, Error> {
        self.interval_snapshot_with(tag, range, width_ns, version, &QueryControl::default())
    }
    pub fn interval_snapshot_with(
        &self,
        tag: TagId,
        range: TimeRange,
        width_ns: i64,
        version: HistoryVersion,
        control: &QueryControl,
    ) -> Result<IntervalSnapshot, Error> {
        control.check()?;
        range.validate(1)?;
        let end = range
            .end_ns
            .ok_or(Error::Invalid("intervals require an exclusive end"))?;
        if width_ns <= 0 {
            return Err(Error::Invalid("interval width must be positive"));
        }
        let n = end.abs_diff(range.start_ns).div_ceil(width_ns as u64);
        if n > MAX_BUCKETS as u64 {
            return Err(Error::Capacity("interval query exceeds 1024 buckets"));
        }
        let cutoff = crate::retention::cutoff(&self.connection)?;
        if range.start_ns < cutoff {
            return Err(Error::OutsideRetention(cutoff));
        }
        let kind = self.tag(tag, None)?.definition.kind;
        if matches!(kind, ValueKind::Text | ValueKind::Boolean) {
            return Err(Error::Invalid("intervals require a numeric tag"));
        }
        let pin = self.pin_query()?;
        let sequence = self.committed_sequence();
        let db = segments::read_cut(&self.root, &self.connection)?;
        let mut reduction = Reduction {
            tag,
            start: range.start_ns,
            end,
            width: width_ns,
            sequence,
            visibility: self.visibility(version, tag, range, sequence)?,
            buckets: std::iter::repeat_with(Bucket::default)
                .take(n as usize)
                .collect(),
        };
        // Fold the unarchived tail while holding ownership. Only the bounded
        // bucket state survives release of the writer, never a cloned WAL.
        self.tail()
            .visit_interval(tag, range.start_ns, end, |row| {
                control.check()?;
                reduction.add(row)
            })?;
        Ok(IntervalSnapshot {
            root: self.root.clone(),
            db,
            kind,
            reduction,
            _pin: pin,
        })
    }
}
impl IntervalSnapshot {
    pub fn execute(self) -> Result<Vec<Interval>, Error> {
        self.execute_with(QueryControl::default())
    }
    pub fn execute_with(mut self, control: QueryControl) -> Result<Vec<Interval>, Error> {
        control.check()?;
        let r = &mut self.reduction;
        segments::visit_interval(
            &self.root,
            &self.db,
            self.kind,
            (r.start, r.end - 1, r.tag.0, r.tag.0),
            &control,
            |row| r.add(row),
        )?;
        let mut start_ns = r.start;
        let mut result = Vec::with_capacity(r.buckets.len());
        for bucket in r.buckets.drain(..) {
            control.check()?;
            let next = start_ns.saturating_add(r.width).min(r.end);
            result.push(bucket.finish(TimeRange {
                start_ns,
                end_ns: Some(next),
            })?);
            start_ns = next;
        }
        Ok(result)
    }
}
