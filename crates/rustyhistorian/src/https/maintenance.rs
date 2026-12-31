// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

use rustyhistorian::{Error, profile};

use super::{Api, retention_cutoff};

const BASE_STEPS: usize = 4;
const MAX_STEPS: usize = 8;
const RETIRED_HIGH_WATER: i64 = 32;
const RECLAIM_BUDGET: Duration = Duration::from_millis(200);

// A partial replacement cannot expire more than one segment. Only extend
// a tick after a dense whole-file pass and with less than one collection
// batch still retired. Each extra transaction releases the engine again.
fn continue_reclaim(steps: usize, retired: i64, report: rustyhistorian::RetentionReport) -> bool {
    (report.expired_rows > 0 || report.retired_segments > 0)
        && (steps < BASE_STEPS
            || (steps < MAX_STEPS
                && report.expired_rows > rustyhistorian::MAX_BATCH_ROWS
                && retired < RETIRED_HIGH_WATER))
}

// Include useful work in the period. Never burst through missed ticks or
// starve archive planning when a single FULL transaction runs long.
pub(super) fn next_tick(
    started: tokio::time::Instant,
    finished: tokio::time::Instant,
) -> tokio::time::Instant {
    (started + super::MAINTENANCE_INTERVAL).max(finished + Duration::from_millis(250))
}

pub(super) async fn maintain_files(
    api: Arc<Api>,
    retention: Option<super::retention::Period>,
    compact: bool,
) -> Result<(), Error> {
    tokio::task::spawn_blocking(move || {
        api.with_engine(|engine| {
            engine.collect_retired()?;
            engine.collect_unreferenced()?;
            if let Some(retention) = retention {
                engine.advance_retention(retention_cutoff(retention)?)?;
            }
            Ok(())
        })?;

        if retention.is_some() {
            let deadline = Instant::now() + RECLAIM_BUDGET;
            let mut retired = 0;
            for step in 0..MAX_STEPS {
                if step != 0 && Instant::now() >= deadline {
                    break;
                }
                let _reclaim = profile::span("retention_reclaim");
                let plan = api.with_engine(|engine| engine.plan_reclamation())?;
                let prepared = plan.prepare()?;
                let report = api.with_engine(|engine| {
                    let report = engine.publish_reclamation(prepared)?;
                    if step + 1 == BASE_STEPS
                        && report.expired_rows > rustyhistorian::MAX_BATCH_ROWS
                    {
                        // Include files prevented from collection by pinned readers.
                        retired = engine.storage_status()?.retired_segments;
                    } else {
                        retired += report.retired_segments as i64;
                    }
                    Ok(report)
                })?;
                api.diagnostics
                    .reclaimed_observations
                    .fetch_add(report.expired_rows as u64, Relaxed);
                // An earlier reader may have finished while files were
                // verified. Retry collection once at the base-pass boundary
                // under a separate writer acquisition. Live pins still win.
                if step + 1 == BASE_STEPS
                    && retired >= RETIRED_HIGH_WATER
                    && Instant::now() < deadline
                {
                    retired -= api.with_engine(|engine| engine.collect_retired())? as i64;
                }
                if !continue_reclaim(step + 1, retired, report) {
                    break;
                }
            }
        }

        if compact {
            let _compact = profile::span("segment_compaction");
            if let Some(plan) = api.with_engine(|engine| engine.plan_background_consolidation())? {
                let prepared = plan.prepare()?;
                let report = api.with_engine(|engine| engine.publish_consolidation(prepared))?;
                // Publishing a calendar alias for a singleton rewrites no rows.
                if report.retired_segments == 0 {
                    return Ok(());
                }
                let counters = &api.diagnostics;
                counters.compactions.fetch_add(1, Relaxed);
                counters
                    .compacted_observations
                    .fetch_add(report.rows as u64, Relaxed);
                counters
                    .compacted_input_segments
                    .fetch_add(report.retired_segments as u64, Relaxed);
            }
        }
        Ok(())
    })
    .await
    .unwrap_or_else(|_| Err(Error::Integrity("maintenance worker failed unexpectedly")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_expiry_steps_require_a_dense_pass_and_a_bounded_retired_file_queue() {
        let dense = rustyhistorian::RetentionReport {
            retained_from_ns: 1,
            expired_rows: 7000,
            retired_segments: 3,
        };
        let partial = rustyhistorian::RetentionReport {
            expired_rows: 4096,
            retired_segments: 1,
            ..dense
        };
        let idle = rustyhistorian::RetentionReport {
            expired_rows: 0,
            retired_segments: 0,
            ..dense
        };
        assert!(!continue_reclaim(1, 0, idle));
        assert!(continue_reclaim(3, 32, partial));
        assert!(!continue_reclaim(4, 8, partial));
        assert!(continue_reclaim(4, 12, dense));
        assert!(continue_reclaim(7, 31, dense));
        assert!(!continue_reclaim(7, 32, dense));
        assert!(!continue_reclaim(8, 24, dense));
    }

    #[test]
    fn maintenance_spacing_includes_work_and_leaves_room_after_a_slow_tick() {
        let start = tokio::time::Instant::now();
        for (elapsed, due) in [(0, 1000), (210, 1000), (751, 1001), (2500, 2750)] {
            let finished = start + Duration::from_millis(elapsed);
            assert_eq!(
                next_tick(start, finished),
                start + Duration::from_millis(due)
            );
        }
    }
}
