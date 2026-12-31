// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! RustyHistorian's native engine and industrial measurement model.

#![forbid(unsafe_code)]

mod aggregate;
mod backup;
mod calculations;
mod columnar;
mod domain;
mod engine;
mod error;
mod filesystem;
pub mod ingest_v2;
mod interval;
pub use interval::{Interval, IntervalSnapshot};
mod journal;
mod lifetime;
mod measurement_journal;
mod native_wal;
pub mod outbox;
mod process;
#[doc(hidden)]
pub mod profile;
mod query;
mod recording;
pub use recording::{LiveSample, RecordingPolicy, RecordingRule};
#[cfg(test)]
mod recording_tests;
#[cfg(test)]
mod recovery_tests;
mod retention;
mod segments;
mod tags;

pub use aggregate::{AggregateStatus, NumericAggregate};
pub use backup::{BackupPlan, BackupReport};
pub use calculations::{Interpolated, InterpolatedSnapshot, TimeWeighted, TimeWeightedSnapshot};
pub use domain::{
    Batch, CommitPosition, MAX_BATCH_PAYLOAD_BYTES, MAX_BATCH_ROWS, MAX_QUERY_PAYLOAD_BYTES,
    MAX_QUERY_ROWS, Measurement, NewEvent, Quality, QualityClass, Receipt, SourceId, SourceStatus,
    SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};
pub use engine::{Engine, Limits, MAX_INGEST_GROUP_BATCHES, MeasurementBackend};
pub use error::Error;
pub use journal::JournalUsage;
pub use measurement_journal::JournalStats;
pub use process::{Correction, HistoryVersion, Operation};
pub use query::{
    AggregateSnapshot, MultiRawSnapshot, QueryControl, RawCursor, RawPage, RawPageSnapshot,
    RawSnapshot,
};
pub use retention::RetentionReport;
pub use segments::{
    ArchivePlan, CompactionReport, ConsolidationPlan, ExpirationSnapshot, FlushReport,
    PreparedArchive, PreparedConsolidation, PreparedReclamation, ReclamationPlan, StorageStatus,
};
pub use tags::{TagMetadata, TagRevision};
