// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{SourceId, TagId};
use rusqlite::ErrorCode;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("collector delivery returned HTTP status {0}")]
    DeliveryStatus(u16),
    #[error("invalid request: {0}")]
    Invalid(&'static str),
    #[error("tag {0:?} is unknown")]
    UnknownTag(TagId),
    #[error("revision {revision} of tag {tag:?} is unknown")]
    UnknownTagRevision { tag: TagId, revision: i64 },
    #[error("an active tag already uses the name")]
    TagNameConflict,
    #[error("tag revision changed from {expected} to {actual}")]
    TagRevisionConflict { expected: i64, actual: i64 },
    #[error("tag {0:?} is retired")]
    TagRetired(TagId),
    #[error("source {0:?} is unknown")]
    UnknownSource(SourceId),
    #[error("the source cannot write tag {0:?}")]
    SourceScope(TagId),
    #[error("the source epoch is not active")]
    InactiveEpoch,
    #[error("changed content for event ID {event_id}")]
    Conflict { event_id: String },
    #[error("requested data precedes the retained start at {0} UTC nanoseconds")]
    OutsideRetention(i64),
    #[error("capacity exceeded: {0}")]
    Capacity(&'static str),
    #[error("the RustyHistorian state directory is already in use")]
    Locked,
    #[error("the state database is not a RustyHistorian journal")]
    UnrecognizedStore,
    #[error("unsupported RustyHistorian journal version {0}")]
    UnsupportedStore(i64),
    #[error("journal integrity check failed: {0}")]
    Integrity(&'static str),
    #[error("the state filesystem or database reached its write limit")]
    DiskFull,
    #[error("the journal is busy")]
    Busy,
    #[error("state filesystem operation failed: {0}")]
    Io(#[source] std::io::Error),
    #[error("journal operation failed: {0}")]
    Sqlite(#[source] rusqlite::Error),
    #[error("Arrow operation failed: {0}")]
    Arrow(#[from] arrow_schema::ArrowError),
    #[error("Parquet operation failed: {0}")]
    Parquet(#[source] parquet::errors::ParquetError),
    #[error("query execution failed: {0}")]
    Query(#[source] datafusion::error::DataFusionError),
    #[error("query deadline reached")]
    QueryTimeout,
    #[error("query was cancelled")]
    QueryCancelled,
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::StorageFull {
            Self::DiskFull
        } else {
            Self::Io(error)
        }
    }
}

impl From<parquet::errors::ParquetError> for Error {
    fn from(error: parquet::errors::ParquetError) -> Self {
        if let parquet::errors::ParquetError::External(source) = &error
            && source
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::StorageFull)
        {
            Self::DiskFull
        } else {
            Self::Parquet(error)
        }
    }
}

impl From<datafusion::error::DataFusionError> for Error {
    fn from(error: datafusion::error::DataFusionError) -> Self {
        match error {
            datafusion::error::DataFusionError::ResourcesExhausted(_) => {
                Self::Capacity("query execution exhausted its resource budget")
            }
            other => Self::Query(other),
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DiskFull) => Self::DiskFull,
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Self::Busy,
            Some(ErrorCode::DatabaseCorrupt) => Self::Integrity("SQLite reported corruption"),
            Some(ErrorCode::NotADatabase) => Self::UnrecognizedStore,
            _ => Self::Sqlite(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Error;
    use parquet::errors::ParquetError;
    use std::io;

    #[test]
    fn classifies_wrapped_filesystem_exhaustion_as_disk_full() {
        let error = ParquetError::from(io::Error::from(io::ErrorKind::StorageFull));
        assert!(matches!(Error::from(error), Error::DiskFull));
        let error = ParquetError::from(io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(matches!(Error::from(error), Error::Parquet(_)));
    }
}
