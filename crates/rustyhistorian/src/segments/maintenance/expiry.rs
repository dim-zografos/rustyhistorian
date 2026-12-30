// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Capture immutable inputs under the writer, verify and encode outside it,
//! then commit counts, generations and the calendar intent at one cutoff.
use super::{DIR_NAME, Input, Segment, calendar, commit_replacement, daily};
use crate::{
    Error, RetentionReport,
    lifetime::{Maintenance, StoreLifetime},
    profile, retention,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct ReclamationPlan {
    root: PathBuf,
    lease: Maintenance,
    inputs: Vec<Input>,
    cutoff: i64,
    whole: bool,
}

pub struct PreparedReclamation {
    plan: ReclamationPlan,
    candidate: Option<Segment>,
    expired: i64,
}

pub(crate) fn plan_reclamation(
    root: &Path,
    db: &Connection,
    lease: Maintenance,
    background: bool,
) -> Result<ReclamationPlan, Error> {
    calendar::repair(root, db)?;
    let cutoff = retention::cutoff(db)?;
    let mut inputs = Vec::new();
    if background {
        // Four base passes must make progress even when a read pin prevents
        // physical cleanup and extra passes. Keep the 12-file limit and stream
        // one batch at a time. A single larger daily generation stays atomic.
        const GROUP_ROWS: i64 = 3 * crate::MAX_BATCH_ROWS as i64;
        let mut q = db
            .prepare("SELECT name FROM segments WHERE max_ns < ?1 ORDER BY min_ns,name LIMIT 12")?;
        let mut rows = q.query([cutoff])?;
        let mut count = 0i64;
        while let Some(row) = rows.next()? {
            let input = Input::get(db, row.get(0)?)?;
            count = count.saturating_add(input.rows);
            if count > GROUP_ROWS && !inputs.is_empty() {
                break;
            }
            inputs.push(input);
        }
    }
    let whole = !inputs.is_empty();
    if !whole
        && let Some(name) = db
            .query_row(
                "SELECT name FROM segments WHERE min_ns < ?1
             ORDER BY (max_ns < ?1) DESC, min_ns, name LIMIT 1",
                [cutoff],
                |row| row.get::<_, String>(0),
            )
            .optional()?
    {
        inputs.push(Input::get(db, name)?);
    }
    Ok(ReclamationPlan {
        root: root.into(),
        lease,
        inputs,
        cutoff,
        whole,
    })
}

impl ReclamationPlan {
    pub fn prepare(self) -> Result<PreparedReclamation, Error> {
        let mut expired = 0i64;
        let mut candidate = None;
        if self.whole {
            let _time = profile::span("native_expire_complete");
            let directory = self.root.join(DIR_NAME);
            for input in &self.inputs {
                input.visit(&directory, None, |rows| {
                    if rows
                        .iter()
                        .any(|r| r.event.event_time.unix_nanos >= self.cutoff)
                    {
                        return Err(Error::Integrity("expiry crosses retention cutoff"));
                    }
                    expired += rows.len() as i64;
                    Ok(())
                })?;
            }
        } else if !self.inputs.is_empty() {
            let _time = profile::span("retention_archive");
            (candidate, expired) = daily::rewrite(&self.root, &self.inputs, Some(self.cutoff))?;
        }
        if !self.inputs.is_empty() && expired == 0 {
            return Err(Error::Integrity("no rows below reported cutoff"));
        }
        Ok(PreparedReclamation {
            plan: self,
            candidate,
            expired,
        })
    }
}

impl PreparedReclamation {
    pub(crate) fn publish(
        self,
        db: &mut Connection,
        owner: &Arc<StoreLifetime>,
    ) -> Result<RetentionReport, Error> {
        let ReclamationPlan {
            root,
            lease,
            inputs,
            cutoff,
            whole,
        } = self.plan;
        if !lease.belongs_to(owner) || retention::cutoff(db)? != cutoff {
            return Err(Error::Invalid(
                "retention plan belongs to another store or cutoff",
            ));
        }
        let report = RetentionReport {
            retained_from_ns: cutoff,
            expired_rows: self.expired as usize,
            retired_segments: inputs.len(),
        };
        if inputs.is_empty() {
            return Ok(report);
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        retention::expire_count(&tx, self.expired, cutoff)?;
        let mut linked = false;
        for input in &inputs {
            linked |= input.retire(&tx)?;
            #[cfg(test)]
            if whole {
                crate::recovery_tests::checkpoint("inside_native_expiry");
            }
        }
        let candidate = self
            .candidate
            .map(|c| c.publish_replacement(&tx))
            .transpose()?;
        if linked && let Some(s) = &candidate {
            calendar::register(&tx, s.day, s.kind, &s.file.name, &s.file.digest)?;
        }
        #[cfg(test)]
        if !whole {
            crate::recovery_tests::checkpoint("before_retention_commit");
        }
        {
            let _commit = profile::span(if whole {
                "native_expire_commit"
            } else {
                "retention_commit"
            });
            commit_replacement(tx, candidate)?;
        }
        #[cfg(test)]
        crate::recovery_tests::checkpoint(if whole {
            "after_native_expiry"
        } else {
            "after_retention_commit"
        });
        calendar::repair(&root, db)?;
        Ok(report)
    }
}
