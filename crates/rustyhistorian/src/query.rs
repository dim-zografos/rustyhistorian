// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{future, sync::Arc, thread, time::Instant};

use arrow_array::RecordBatch;
use datafusion::{
    common::ScalarValue,
    execution::{
        disk_manager::{DiskManagerBuilder, DiskManagerMode},
        memory_pool::GreedyMemoryPool,
        runtime_env::RuntimeEnvBuilder,
    },
    prelude::{ParquetReadOptions, SessionConfig, SessionContext, col, lit},
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::{
    CommitPosition, Error, MAX_QUERY_PAYLOAD_BYTES, Measurement, NumericAggregate, TagId,
    TimeRange, ValueKind, columnar, lifetime::ReadPin, profile, segments::ArchivedFile,
};

const QUERY_MEMORY: usize = 64 * 1024 * 1024;

/// An absolute query deadline and an optional early cancellation signal.
#[derive(Clone, Default)]
pub struct QueryControl(Option<(Instant, watch::Receiver<bool>)>);

impl QueryControl {
    /// Cancel at the deadline, when the signal becomes true, or when its sender closes.
    pub fn until(deadline: Instant, cancelled: watch::Receiver<bool>) -> Self {
        Self(Some((deadline, cancelled)))
    }

    pub fn check(&self) -> Result<(), Error> {
        if let Some((deadline, cancelled)) = &self.0 {
            if Instant::now() >= *deadline {
                return Err(Error::QueryTimeout);
            }
            if *cancelled.borrow() || cancelled.has_changed().is_err() {
                return Err(Error::QueryCancelled);
            }
        }
        Ok(())
    }

    async fn interrupted(&self) -> Error {
        let Some((deadline, cancelled)) = &self.0 else {
            return future::pending().await;
        };
        let mut cancelled = cancelled.clone();
        tokio::select! {
            biased;
            _ = tokio::time::sleep_until((*deadline).into()) => Error::QueryTimeout,
            _ = cancelled.wait_for(|&stop| stop) => Error::QueryCancelled,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ReadMode {
    Raw(u32),
    Page(u32),
    First,
    Latest,
}

impl ReadMode {
    pub(crate) fn output_rows(self) -> u32 {
        match self {
            Self::Raw(max_rows) | Self::Page(max_rows) => max_rows,
            Self::First | Self::Latest => 1,
        }
    }

    pub(crate) fn fetch_rows(self) -> u32 {
        self.output_rows() + u32::from(matches!(self, Self::Raw(_) | Self::Page(_)))
    }

    pub(crate) fn buffered_rows(self) -> u32 {
        match self {
            Self::Page(_) => self.fetch_rows(),
            _ => self.output_rows(),
        }
    }

    pub(crate) fn ascending(self) -> bool {
        !matches!(self, Self::Latest)
    }
}

/// Continuation for one bounded local Raw query, tied to the original range and commit cutoff.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawCursor {
    pub(crate) version: crate::HistoryVersion,
    pub(crate) tag: TagId,
    pub(crate) range: TimeRange,
    pub(crate) visible_sequence: i64,
    pub(crate) event_ns: i64,
    pub(crate) position: CommitPosition,
    pub(crate) received_ns: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct RawPage {
    pub rows: Vec<Measurement>,
    pub next: Option<RawCursor>,
}

/// One captured Raw page, independent of subsequent writer or catalogue activity.
pub struct RawPageSnapshot(pub(crate) RawSnapshot);

impl RawPageSnapshot {
    pub fn execute(self) -> Result<RawPage, Error> {
        self.execute_with(QueryControl::default())
    }

    pub fn execute_with(self, control: QueryControl) -> Result<RawPage, Error> {
        let snapshot = self.0;
        let version = snapshot.visibility.version;
        let tag = snapshot.tag;
        let range = snapshot.range;
        let visible_sequence = snapshot.visible_sequence;
        let max_rows = snapshot.mode.output_rows() as usize;
        let mut rows = snapshot.execute_with(control)?;
        let next = if rows.len() > max_rows {
            rows.pop();
            rows.last().map(|last| RawCursor {
                version,
                tag,
                range,
                visible_sequence,
                event_ns: last.event.event_time.unix_nanos,
                position: last.position,
                received_ns: last.received_ns,
            })
        } else {
            None
        };
        Ok(RawPage { rows, next })
    }
}

/// One captured numeric query range.
pub struct AggregateSnapshot(pub(crate) RawSnapshot);

impl AggregateSnapshot {
    pub fn execute(self) -> Result<NumericAggregate, Error> {
        self.execute_with(QueryControl::default())
    }

    pub fn execute_with(self, control: QueryControl) -> Result<NumericAggregate, Error> {
        let range = self.0.range;
        let rows = self.0.execute_with(control.clone())?;
        let result = NumericAggregate::summarize(range, &rows)?;
        control.check()?;
        Ok(result)
    }
}

/// Constant-size expression even for thousands of overlapping edits. The
/// function is private to one query plan. Keep tag/time filters independent
/// so DataFusion can still prune files and row groups.
fn history_predicate(visibility: crate::process::Visibility) -> datafusion::logical_expr::Expr {
    use arrow_array::{Array, BooleanArray};
    use arrow_schema::{DataType, TimeUnit};
    use datafusion::{
        common::{DataFusionError, cast},
        logical_expr::{ColumnarValue, Volatility, create_udf},
    };
    let original = col("operation")
        .is_null()
        .or(col("operation").eq(lit("")))
        .or(col("operation").eq(lit("i")));
    if !visibility.has_masks() {
        return original;
    }
    let filter = create_udf(
        "retained_revision_visible",
        vec![
            DataType::Timestamp(TimeUnit::Nanosecond, Some("UTC".into())),
            DataType::Int64,
            DataType::UInt32,
            DataType::Boolean,
        ],
        DataType::Boolean,
        Volatility::Stable,
        Arc::new(move |args| {
            let inputs = ColumnarValue::values_to_arrays(args)?;
            if inputs.len() != 4 || inputs.iter().any(|a| a.null_count() != 0) {
                return Err(DataFusionError::Execution(
                    "invalid revision filter inputs".into(),
                ));
            }
            let times = cast::as_timestamp_nanosecond_array(&inputs[0])?;
            let sequences = cast::as_int64_array(&inputs[1])?;
            let rows = cast::as_uint32_array(&inputs[2])?;
            let originals = cast::as_boolean_array(&inputs[3])?;
            let keep = BooleanArray::from_iter((0..times.len()).map(|i| {
                let position = CommitPosition {
                    sequence: sequences.value(i),
                    row: rows.value(i),
                };
                Some(visibility.includes(times.value(i), position, originals.value(i)))
            }));
            Ok(ColumnarValue::Array(Arc::new(keep)))
        }),
    );
    filter.call(vec![
        col("event_ns"),
        col("sequence"),
        col("row_index"),
        original,
    ])
}

/// One owned read cut over recent Arrow data and immutable files.
pub struct RawSnapshot {
    pub(crate) visibility: crate::process::Visibility,
    pub(crate) tag: TagId,
    pub(crate) kind: ValueKind,
    pub(crate) range: TimeRange,
    pub(crate) mode: ReadMode,
    pub(crate) visible_sequence: i64,
    pub(crate) after: Option<RawCursor>,
    pub(crate) files: crate::segments::FileSelection,
    pub(crate) recent: RecordBatch,
    pub(crate) _permit: ReadPin,
}

impl RawSnapshot {
    /// Execute on this snapshot, independently of subsequent ingestion and publication.
    pub fn execute(self) -> Result<Vec<Measurement>, Error> {
        self.execute_with(QueryControl::default())
    }

    pub fn execute_with(self, control: QueryControl) -> Result<Vec<Measurement>, Error> {
        control.check()?;
        if tokio::runtime::Handle::try_current().is_ok() {
            return thread::Builder::new()
                .name("rustyhistorian-query".into())
                .spawn(move || self.execute_blocking(control))?
                .join()
                .map_err(|_| Error::Integrity("query worker failed unexpectedly"))?;
        }
        self.execute_blocking(control)
    }

    fn execute_blocking(self, control: QueryControl) -> Result<Vec<Measurement>, Error> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let result = tokio::select! {
                biased;
                interruption = control.interrupted() => Err(interruption),
                result = self.read(&control) => result,
            }?;
            control.check()?;
            Ok(result)
        })
    }

    async fn read(mut self, control: &QueryControl) -> Result<Vec<Measurement>, Error> {
        let _execution = profile::span("query_execution");
        loop {
            control.check()?;
            let rows = self.read_window(control, &self.files.window).await?;
            // Only a full sorted result (including the pagination lookahead)
            // permits pruning. A raw max_rows+1 must still fail explicitly.
            let boundary = if rows.len() == self.mode.fetch_rows() as usize {
                rows.last().map(|r| r.event.event_time.unix_nanos)
            } else {
                None
            };
            control.check()?;
            if !self.files.advance(boundary)? {
                return Ok(rows);
            }
            // TopK(A union B) = TopK(TopK(A) union B), with the same
            // visibility predicate and strict commit-position tie breaker.
            self.recent = columnar::batch(self.kind, &rows)?;
        }
    }

    async fn read_window(
        &self,
        control: &QueryControl,
        files: &[ArchivedFile],
    ) -> Result<Vec<Measurement>, Error> {
        let context_setup = profile::span("datafusion_context");
        let memory = Arc::new(GreedyMemoryPool::new(QUERY_MEMORY));
        let disks = DiskManagerBuilder::default().with_mode(DiskManagerMode::Disabled);
        let runtime = RuntimeEnvBuilder::new()
            .with_memory_pool(memory)
            .with_disk_manager_builder(disks)
            .build()?;
        let config = SessionConfig::new()
            .with_target_partitions(2)
            .with_batch_size(1024)
            .with_collect_statistics(false)
            .with_parquet_pruning(true);
        let context = SessionContext::new_with_config_rt(config, Arc::new(runtime));
        let schema = self.recent.schema();
        let mut frame = context.read_batch(self.recent.clone())?;
        drop(context_setup);
        if let [file] = files
            && let Some(group) = file.single_group(self.kind, self.tag, self.range)?
        {
            control.check()?;
            frame = frame.union(context.read_batch(group)?)?;
        } else if !files.is_empty() {
            let paths = {
                let _verification = profile::span("query_segment_verification");
                let mut paths = Vec::with_capacity(files.len());
                for file in files {
                    control.check()?;
                    paths.push(file.checked_path()?);
                }
                paths
            };
            control.check()?;
            let _registration = profile::span("datafusion_register_parquet");
            let history = context
                .read_parquet(paths, ParquetReadOptions::default().schema(schema.as_ref()))
                .await?;
            frame = frame.union(history)?;
        }

        let timestamp = |value| {
            lit(ScalarValue::TimestampNanosecond(
                Some(value),
                Some("UTC".into()),
            ))
        };
        let mut predicate = col("tag_id")
            .eq(lit(self.tag.0))
            .and(col("event_ns").gt_eq(timestamp(self.range.start_ns)))
            .and(col("sequence").lt_eq(lit(self.visible_sequence)));
        if let Some(end) = self.range.end_ns {
            predicate = predicate.and(col("event_ns").lt(timestamp(end)));
        }
        if let Some(after) = self.after {
            let later_commit = col("sequence")
                .gt(lit(after.position.sequence))
                .or(col("sequence")
                    .eq(lit(after.position.sequence))
                    .and(col("row_index").gt(lit(after.position.row))));
            let later_key = col("event_ns")
                .gt(timestamp(after.event_ns))
                .or(col("event_ns")
                    .eq(timestamp(after.event_ns))
                    .and(later_commit));
            predicate = predicate.and(later_key);
        }
        // Apply the same captured visibility as the recent index before TopK.
        predicate = predicate.and(history_predicate(self.visibility.clone()));
        let ascending = self.mode.ascending();
        let frame = frame
            .filter(predicate)?
            .sort(vec![
                col("event_ns").sort(ascending, false),
                col("sequence").sort(ascending, false),
                col("row_index").sort(ascending, false),
            ])?
            .limit(0, Some(self.mode.fetch_rows() as usize))?;
        let batches = {
            let _collect = profile::span("datafusion_collect");
            let task = Arc::new(frame.task_ctx());
            let plan = {
                let _planning = profile::span("datafusion_physical_plan");
                frame.create_physical_plan().await?
            };
            let _scan = profile::span("datafusion_execute_plan");
            datafusion::physical_plan::collect(plan, task).await?
        };
        profile::size("query_result_arrow", || {
            batches
                .iter()
                .map(|batch| batch.get_array_memory_size())
                .sum()
        });
        let _decode = profile::span("query_arrow_decode");
        let mut bytes = 0;
        let mut result = Vec::new();
        for batch in batches {
            control.check()?;
            if result.len() + batch.num_rows() > self.mode.buffered_rows() as usize {
                return Err(Error::Capacity("query results exceed the row limit"));
            }
            for sample in columnar::measurements(self.kind, &batch)? {
                bytes += sample.event.payload_bytes();
                if bytes > MAX_QUERY_PAYLOAD_BYTES {
                    return Err(Error::Capacity("query results exceed the payload limit"));
                }
                result.push(sample);
            }
        }
        Ok(result)
    }
}

/// Captured under one engine borrow, executed serially under one deadline.
/// The outer series follows the requested tag order, including empty series.
pub struct MultiRawSnapshot(Vec<RawSnapshot>);

impl crate::Engine {
    pub fn multi_raw_snapshot(
        &self,
        tags: &[TagId],
        range: TimeRange,
        max_rows_per_tag: u32,
        version: crate::HistoryVersion,
    ) -> Result<MultiRawSnapshot, Error> {
        if tags.is_empty()
            || tags.len() > 4
            || tags.iter().enumerate().any(|(i, t)| tags[..i].contains(t))
        {
            return Err(Error::Invalid("multi_raw requires 1-4 distinct tags"));
        }
        self.capture_series(
            tags.iter().map(|&tag| (tag, version)),
            range,
            max_rows_per_tag,
        )
    }

    /// The two output series are ORIGINAL and LATEST for the same tag and cut.
    pub fn comparison_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        max_rows: u32,
    ) -> Result<MultiRawSnapshot, Error> {
        use crate::HistoryVersion::{Latest, Original};
        self.capture_series(
            [(tag, Original), (tag, Latest)].into_iter(),
            range,
            max_rows,
        )
    }

    fn capture_series(
        &self,
        series: impl ExactSizeIterator<Item = (TagId, crate::HistoryVersion)>,
        range: TimeRange,
        max_rows_per_tag: u32,
    ) -> Result<MultiRawSnapshot, Error> {
        if max_rows_per_tag > crate::MAX_QUERY_ROWS / series.len() as u32 {
            return Err(Error::Capacity("combined multi_raw row budget"));
        }
        let mut snapshots = Vec::with_capacity(series.len());
        let mut recent = 0;
        for (tag, version) in series {
            let one = self.raw_version_snapshot(tag, range, max_rows_per_tag, version)?;
            recent += one.recent.get_array_memory_size();
            if recent > QUERY_MEMORY {
                return Err(Error::Capacity("combined multi_raw scan budget"));
            }
            snapshots.push(one);
        }
        Ok(MultiRawSnapshot(snapshots))
    }
}
impl MultiRawSnapshot {
    pub fn execute(self) -> Result<Vec<Vec<Measurement>>, Error> {
        self.execute_with(QueryControl::default())
    }

    pub fn execute_with(self, control: QueryControl) -> Result<Vec<Vec<Measurement>>, Error> {
        let mut used = 0;
        let mut series = Vec::with_capacity(self.0.len());
        for snapshot in self.0 {
            control.check()?;
            let rows = snapshot.execute_with(control.clone())?;
            used += rows.iter().map(|m| m.event.payload_bytes()).sum::<usize>();
            if used > MAX_QUERY_PAYLOAD_BYTES {
                return Err(Error::Capacity("combined multi_raw payload budget"));
            }
            series.push(rows);
        }
        Ok(series)
    }
}
