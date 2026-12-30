// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Instant,
};

use axum::{Extension, Json, extract::State};
use rustyhistorian::Receipt;
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{
    Api, ApiError, MAX_ENGINE_JOBS, MAX_HISTORY_JOBS, MAX_INGEST_BUFFERS, config::Principal,
    wire::Decimal,
};

#[derive(Default)]
pub(super) struct Admission {
    engine_jobs: AtomicU64,
    waited: AtomicU64,
    timed_out: AtomicU64,
    direct_waits: AtomicU64,
    direct_timeouts: AtomicU64,
    direct_pending: AtomicU64,
    pub(super) history_jobs: AtomicU64,
    pub(super) backup_jobs: AtomicU64,
    pub(super) ingest_buffers: AtomicU64,
    pub(super) ingest_queue: AtomicU64,
}

pub(super) fn busy(limit: &AtomicU64) -> ApiError {
    limit.fetch_add(1, Relaxed);
    ApiError::BUSY
}

// The existing four body permits bound both decoded requests and waiters.
// Keep the gauge cancellation-safe without retaining a worker or polling.
struct DirectWait<'a>(&'a AtomicU64);

impl Drop for DirectWait<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

pub(super) async fn direct_writer(
    writer: &Arc<Semaphore>,
    counts: &Admission,
) -> Result<OwnedSemaphorePermit, ApiError> {
    if let Ok(permit) = Arc::clone(writer).try_acquire_owned() {
        return Ok(permit);
    }
    counts.direct_waits.fetch_add(1, Relaxed);
    counts.direct_pending.fetch_add(1, Relaxed);
    let _pending = DirectWait(&counts.direct_pending);
    let _wait = rustyhistorian::profile::span("https_direct_ingest_wait");
    match tokio::time::timeout(
        std::time::Duration::from_secs(1),
        Arc::clone(writer).acquire_owned(),
    )
    .await
    {
        Ok(Ok(permit)) => Ok(permit),
        Ok(Err(_)) => Err(ApiError::UNAVAILABLE),
        Err(_) => {
            counts.direct_timeouts.fetch_add(1, Relaxed);
            Err(busy(&counts.ingest_queue))
        }
    }
}

// A waiting future owns no blocking thread or engine lock. The route's
// original request permits and (for history) deadline still apply.
pub(super) async fn engine_permit(
    jobs: &Arc<Semaphore>,
    waiters: &Semaphore,
    counts: &Admission,
) -> Result<OwnedSemaphorePermit, ApiError> {
    if let Ok(permit) = Arc::clone(jobs).try_acquire_owned() {
        return Ok(permit);
    }
    let _slot = waiters
        .try_acquire()
        .map_err(|_| busy(&counts.engine_jobs))?;
    let _wait = rustyhistorian::profile::span("https_engine_admission_wait");
    match tokio::time::timeout(super::ENGINE_WAIT, Arc::clone(jobs).acquire_owned()).await {
        Ok(Ok(permit)) => {
            counts.waited.fetch_add(1, Relaxed);
            Ok(permit)
        }
        Ok(Err(_)) => Err(ApiError::UNAVAILABLE),
        Err(_) => {
            counts.timed_out.fetch_add(1, Relaxed);
            Err(busy(&counts.engine_jobs))
        }
    }
}

impl Admission {
    // Count each unsuccessful admission once. A denied group may have multiple
    // waiters. Derive the aggregate from the same five samples as the breakdown.
    fn snapshot(&self) -> (u64, Value) {
        let counts = [
            &self.engine_jobs,
            &self.history_jobs,
            &self.backup_jobs,
            &self.ingest_buffers,
            &self.ingest_queue,
        ]
        .map(|counter| counter.load(Relaxed));
        let [engine, history, backup, buffers, queue] = counts;
        (
            counts.into_iter().fold(0u64, u64::saturating_add),
            json!({
                "engine_jobs": Decimal(engine),
                "history_jobs": Decimal(history),
                "backup_jobs": Decimal(backup),
                "ingest_buffers": Decimal(buffers),
                "ingest_queue": Decimal(queue),
            }),
        )
    }
}

pub(super) struct Diagnostics {
    started: Instant,
    pub(super) successful_batches: AtomicU64,
    ingest_transactions: AtomicU64,
    largest_ingest_group: AtomicU64,
    last_ingest_us: AtomicU64,
    pub(super) new_observations: AtomicU64,
    pub(super) replayed_observations: AtomicU64,
    pub(super) admission: Admission,
    pub(super) queries_ok: AtomicU64,
    pub(super) queries_failed: AtomicU64,
    pub(super) queries_timed_out: AtomicU64,
    pub(super) archived_observations: AtomicU64,
    pub(super) reclaimed_observations: AtomicU64,
    pub(super) compactions: AtomicU64,
    pub(super) compacted_observations: AtomicU64,
    pub(super) compacted_input_segments: AtomicU64,
    pub(super) archive_errors: AtomicU64,
    pub(super) maintenance_errors: AtomicU64,
}

impl Diagnostics {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            successful_batches: AtomicU64::new(0),
            ingest_transactions: AtomicU64::new(0),
            largest_ingest_group: AtomicU64::new(0),
            last_ingest_us: AtomicU64::new(0),
            new_observations: AtomicU64::new(0),
            replayed_observations: AtomicU64::new(0),
            admission: Admission::default(),
            queries_ok: AtomicU64::new(0),
            queries_failed: AtomicU64::new(0),
            queries_timed_out: AtomicU64::new(0),
            archived_observations: AtomicU64::new(0),
            reclaimed_observations: AtomicU64::new(0),
            compactions: AtomicU64::new(0),
            compacted_observations: AtomicU64::new(0),
            compacted_input_segments: AtomicU64::new(0),
            archive_errors: AtomicU64::new(0),
            maintenance_errors: AtomicU64::new(0),
        }
    }

    pub(super) fn record_receipts(&self, receipts: &[Receipt]) {
        let replayed = receipts.iter().filter(|receipt| receipt.replayed).count();
        self.successful_batches.fetch_add(1, Relaxed);
        self.new_observations
            .fetch_add((receipts.len() - replayed) as u64, Relaxed);
        self.replayed_observations
            .fetch_add(replayed as u64, Relaxed);
    }

    pub(super) fn record_commit(&self, submitted_batches: usize, duration: std::time::Duration) {
        self.last_ingest_us
            .store(duration.as_micros().min(u64::MAX as u128) as u64, Relaxed);
        self.ingest_transactions.fetch_add(1, Relaxed);
        self.largest_ingest_group
            .fetch_max(submitted_batches as u64, Relaxed);
    }
}

pub(super) async fn status(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Json<Value>, ApiError> {
    if !principal.can_operate() {
        return Err(ApiError::FORBIDDEN);
    }
    let waiting = super::MAX_ENGINE_WAITERS - api.waiters.available_permits();
    let jobs = MAX_ENGINE_JOBS - api.jobs.available_permits();
    let history_jobs = MAX_HISTORY_JOBS - api.history_jobs.available_permits();
    let queued = api.ingest_queue.as_ref().map_or_else(
        || api.diagnostics.admission.direct_pending.load(Relaxed) as usize,
        |(queue, _)| queue.max_capacity() - queue.capacity(),
    );
    let bodies = MAX_INGEST_BUFFERS - api.ingest_buffers.available_permits();
    api.execute(move |api| {
        let (mut value, pending) = api.with_engine(|engine| {
            let storage = engine.storage_status()?;
            let (bytes,limit,segments,writable)=engine.native_wal_usage();
            let (available, reserve) = engine.disk_space()?;
            let files = engine.journal_usage()?;
            let pending = engine.expiration_snapshot()?;
            let counters = &api.diagnostics;
            let (busy_responses, busy_by_limit) = counters.admission.snapshot();
            Ok((json!({
                "uptime_seconds": Decimal(counters.started.elapsed().as_secs()),
                "configuration": api.configuration,
                "load": {
                    "active_engine_jobs": jobs,
                    "max_engine_waiters": super::MAX_ENGINE_WAITERS,
                    "waiting_engine_jobs": waiting,
                    "waited_engine_jobs": Decimal(counters.admission.waited.load(Relaxed)),
                    "engine_wait_timeouts": Decimal(counters.admission.timed_out.load(Relaxed)),
                    "active_history_jobs": history_jobs,
                    "active_ingest_buffers": bodies,
                    "direct_ingest_waits": Decimal(counters.admission.direct_waits.load(Relaxed)),
                    "direct_ingest_timeouts": Decimal(counters.admission.direct_timeouts.load(Relaxed)),
                    "queued_ingest_batches": queued,
                    "max_engine_jobs": MAX_ENGINE_JOBS,
                    "max_history_jobs": MAX_HISTORY_JOBS,
                    "max_ingest_buffers": MAX_INGEST_BUFFERS,
                    "busy_responses": Decimal(busy_responses),
                    "busy_by_limit": busy_by_limit,
                },
                "ingest": {
                    "successful_transactions": Decimal(counters.ingest_transactions.load(Relaxed)),
                    "last_ingest_us": Decimal(counters.last_ingest_us.load(Relaxed)),
                    "largest_commit_group": Decimal(counters.largest_ingest_group.load(Relaxed)),
                    "successful_batches": Decimal(counters.successful_batches.load(Relaxed)),
                    "new_observations": Decimal(counters.new_observations.load(Relaxed)),
                    "replayed_observations": Decimal(counters.replayed_observations.load(Relaxed)),
                },
                "queries": {
                    "successful": Decimal(counters.queries_ok.load(Relaxed)),
                    "failed": Decimal(counters.queries_failed.load(Relaxed)),
                    "timed_out": Decimal(counters.queries_timed_out.load(Relaxed)),
                },
                "maintenance": {
                    "archived_observations": Decimal(counters.archived_observations.load(Relaxed)),
                    "reclaimed_observations": Decimal(counters.reclaimed_observations.load(Relaxed)),
                    "compactions": Decimal(counters.compactions.load(Relaxed)),
                    "compacted_observations": Decimal(counters.compacted_observations.load(Relaxed)),
                    "compacted_input_segments": Decimal(counters.compacted_input_segments.load(Relaxed)),
                    "archive_errors": Decimal(counters.archive_errors.load(Relaxed)),
                    "maintenance_errors": Decimal(counters.maintenance_errors.load(Relaxed)),
                },
                "storage": {
                    "backend": engine.backend(),
                    "native_wal": json!({
                        "bytes": Decimal(bytes), "limit_bytes": Decimal(limit),
                        "segments": Decimal(segments), "requires_recovery": !writable,
                    }),
                    "committed_sequence": Decimal(storage.committed_sequence),
                    "archived_sequence": Decimal(storage.archived_sequence),
                    "retained_from_ns": Decimal(storage.retained_from_ns),
                    "live_rows": Decimal(storage.journal_events),
                    "archived_rows": Decimal(storage.archived_rows),
                    "unarchived_rows": Decimal(storage.journal_events - storage.archived_rows),
                    "expired_identities": Decimal(storage.expired_identities),
                    "active_segments": Decimal(storage.active_segments),
                    "retired_segments": Decimal(storage.retired_segments),
                    "active_archive_bytes": Decimal(storage.active_archive_bytes),
                    "available_bytes": Decimal(available),
                    "recovery_reserve_bytes": Decimal(reserve),
                    "low_space": available <= reserve,
                    "journal_file_bytes": Decimal(files.database_bytes),
                    "wal_file_bytes": Decimal(files.wal_bytes),
                    "shm_file_bytes": Decimal(files.shared_memory_bytes),
                }
            }), pending))
        })?;
        // Finish verified Parquet reads after releasing the shared engine.
        value["storage"]["pending_expiration"] = json!(Decimal(pending.count()?));
        Ok(Json(value))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn direct_requests_queue_before_claiming_shared_workers() {
        let jobs = Arc::new(Semaphore::new(4));
        let waiting = Semaphore::new(2);
        let counts = Admission::default();
        let writer = Arc::new(Semaphore::new(1));
        let dispatch = || async {
            let token = direct_writer(&writer, &counts).await?;
            let worker = engine_permit(&jobs, &waiting, &counts).await?;
            Ok::<_, ApiError>((token, worker))
        };
        let held = dispatch().await.ok().unwrap();
        {
            let cancelled = dispatch();
            let next = dispatch();
            tokio::pin!(cancelled, next);
            tokio::select! {
                biased;
                _ = &mut cancelled => panic!("second direct writer dispatched"),
                _ = &mut next => panic!("third direct writer dispatched"),
                _ = std::future::ready(()) => {}
            }
            assert_eq!(jobs.available_permits(), 3);
            assert_eq!(counts.direct_pending.load(Relaxed), 2);
        }
        assert_eq!(counts.direct_pending.load(Relaxed), 0);
        let timeout = dispatch().await.unwrap_err();
        assert_eq!(timeout.code, "busy");
        assert_eq!(counts.direct_pending.load(Relaxed), 0);
        assert_eq!(counts.direct_waits.load(Relaxed), 3);
        assert_eq!(counts.direct_timeouts.load(Relaxed), 1);
        assert_eq!(counts.ingest_queue.load(Relaxed), 1);
        assert_eq!(counts.engine_jobs.load(Relaxed), 0);
        drop(held);
        drop(dispatch().await.ok().unwrap());
        assert_eq!(writer.available_permits(), 1);
        assert_eq!(jobs.available_permits(), 4);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn saturated_workers_bound_and_cancel_waits_without_leaking_permits() {
        let jobs = Arc::new(Semaphore::new(1));
        let waiting = Semaphore::new(1);
        let counts = Admission::default();
        let held = engine_permit(&jobs, &waiting, &counts).await.ok().unwrap();
        {
            let first = engine_permit(&jobs, &waiting, &counts);
            tokio::pin!(first);
            tokio::select! {
                biased;
                _ = &mut first => panic!("worker request did not wait"),
                _ = std::future::ready(()) => {}
            }
            assert_eq!(waiting.available_permits(), 0);
            let overflow = engine_permit(&jobs, &waiting, &counts).await.unwrap_err();
            assert_eq!(overflow.code, "busy");
        }
        // Cancellation removes the queued acquisition. A following request
        // must be able to acquire the next released worker.
        assert_eq!(waiting.available_permits(), 1);
        let next = engine_permit(&jobs, &waiting, &counts);
        tokio::pin!(next);
        tokio::select! {
            biased;
            _ = &mut next => panic!("unexpected early result"),
            _ = std::future::ready(()) => {}
        }
        drop(held);
        let admitted = next.await.ok().unwrap();
        assert_eq!(counts.waited.load(Relaxed), 1);
        assert_eq!(waiting.available_permits(), 1);
        let timed_out = engine_permit(&jobs, &waiting, &counts).await.unwrap_err();
        assert_eq!(timed_out.code, "busy");
        assert_eq!(counts.timed_out.load(Relaxed), 1);
        assert_eq!(counts.engine_jobs.load(Relaxed), 2);
        drop(admitted);
        assert_eq!(jobs.available_permits(), 1);
        assert_eq!(waiting.available_permits(), 1);
    }

    #[test]
    fn admission_total_includes_only_the_observed_limit_counts() {
        let limits = Admission::default();
        for (index, counter) in [
            &limits.engine_jobs,
            &limits.history_jobs,
            &limits.backup_jobs,
            &limits.ingest_buffers,
            &limits.ingest_queue,
        ]
        .into_iter()
        .enumerate()
        {
            for _ in 0..=index {
                let _ = busy(counter);
            }
        }
        let expected = json!({
            "engine_jobs": "1", "history_jobs": "2", "backup_jobs": "3",
            "ingest_buffers": "4", "ingest_queue": "5"
        });
        assert_eq!(limits.snapshot(), (15, expected.clone()));
        assert_eq!(limits.snapshot(), (15, expected));
    }
}
