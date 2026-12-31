// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Original admission and sparse correction metadata. All operations share one WAL.
use crate::{
    Batch, CommitPosition, Engine, Error, Measurement, NewEvent, Receipt, TagId, TimeRange,
    domain::identifier, segments,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryVersion {
    Original,
    #[default]
    Latest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Operation {
    Process,
    Import,
    Revision {
        last_ns: i64,
        actor: String,
        reason: String,
        rows: u32,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    pub expected_sequence: i64,
    pub end_ns: Option<i64>,
    pub actor: String,
    pub reason: String,
}

#[derive(Clone, Copy)]
pub(crate) enum Write<'a> {
    Process,
    Import,
    Correction(&'a Correction),
}

impl Operation {
    pub(crate) fn encode(&self) -> String {
        match self {
            Self::Process => String::new(),
            Self::Import => "i".into(),
            Self::Revision { .. } => serde_json::to_string(self).expect("serializable revision"),
        }
    }
    pub(crate) fn decode(text: &str, start: i64) -> Result<Self, Error> {
        match text {
            "" => Ok(Self::Process),
            "i" => Ok(Self::Import),
            _ => match serde_json::from_str::<Self>(text) {
                Ok(Self::Revision {
                    last_ns,
                    actor,
                    reason,
                    rows,
                }) if last_ns >= start
                    && (1..=64).contains(&rows)
                    && attribution(&actor, &reason) =>
                {
                    Ok(Self::Revision {
                        last_ns,
                        actor,
                        reason,
                        rows,
                    })
                }
                _ => Err(Error::Integrity("invalid historical operation")),
            },
        }
    }
}

fn attribution(actor: &str, reason: &str) -> bool {
    identifier(actor, 128)
        && !reason.trim().is_empty()
        && reason.len() <= 256
        && !reason.chars().any(char::is_control)
}
impl Write<'_> {
    pub(crate) fn operations(self, batch: &Batch) -> Result<Vec<Operation>, Error> {
        let events = &batch.events;
        match self {
            Self::Process => Ok(vec![Operation::Process; events.len()]),
            Self::Import => Ok(vec![Operation::Import; events.len()]),
            Self::Correction(c) => {
                if !attribution(&c.actor, &c.reason)
                    || c.expected_sequence < 0
                    || events.len() > 64
                    || (c.end_ns.is_none() && events.len() != 1)
                    || events.iter().any(|e| e.tag != events[0].tag)
                {
                    return Err(Error::Invalid(
                        "expected attributed single-tag correction with 1-64 points",
                    ));
                }
                events
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let start = e.event_time.unix_nanos;
                        let last_ns = match events
                            .get(i + 1)
                            .map(|p| p.event_time.unix_nanos)
                            .or(c.end_ns)
                        {
                            Some(end) if end > start => end - 1,
                            None => start,
                            _ => {
                                return Err(Error::Invalid(
                                    "correction requires strictly increasing boundaries",
                                ));
                            }
                        };
                        Ok(Operation::Revision {
                            last_ns,
                            actor: c.actor.clone(),
                            reason: c.reason.clone(),
                            rows: events.len() as u32,
                        })
                    })
                    .collect()
            }
        }
    }
}

impl Engine {
    /// Import distinct original occurrences. Reuse the occurrence ID on retry.
    pub fn import_original(&mut self, batch: Batch) -> Result<Vec<Receipt>, Error> {
        self.admit(vec![batch], Write::Import)?.remove(0)
    }
    /// Trusted owner interface. A network adapter must bind the actor to its authenticated principal.
    pub fn correct(&mut self, batch: Batch, correction: Correction) -> Result<Vec<Receipt>, Error> {
        self.admit(vec![batch], Write::Correction(&correction))?
            .remove(0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Mask {
    pub tag: TagId,
    pub start: i64,
    pub last: i64,
    pub pos: CommitPosition,
}
impl Mask {
    pub(crate) fn from_row(row: &Measurement) -> Option<Self> {
        if let Operation::Revision { last_ns, .. } = row.operation {
            Some(Self {
                tag: row.event.tag,
                start: row.event.event_time.unix_nanos,
                last: last_ns,
                pos: row.position,
            })
        } else {
            None
        }
    }
}

/// One deterministic lookup per input batch, including cold, out-of-order work.
pub(crate) type Key = (TagId, i64, Option<String>);
pub(crate) fn key(event: &NewEvent, op: &Operation) -> Key {
    (
        event.tag,
        event.event_time.unix_nanos,
        matches!(op, Operation::Import).then(|| event.event_id.clone()),
    )
}
pub(crate) fn equivalent(r: &Measurement, event: &NewEvent, op: &Operation) -> bool {
    r.operation == *op
        && r.event.same_process_content(event)
        && (matches!(op, Operation::Process) || r.event.event_id == event.event_id)
}

pub(crate) fn archived(
    root: &std::path::Path,
    db: &rusqlite::Connection,
    batch: &Batch,
    ops: &[Operation],
    revision: Option<i64>,
    index: &mut segments::IdentityIndex,
) -> Result<std::collections::HashMap<Key, Measurement>, Error> {
    let _time = crate::profile::span("native_original_lookup");
    let mut keys = std::collections::HashSet::with_capacity(batch.events.len());
    let mut bounds = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
    for (event, op) in batch.events.iter().zip(ops) {
        let ns = event.event_time.unix_nanos;
        bounds.0 = bounds.0.min(ns);
        bounds.1 = bounds.1.max(ns);
        bounds.2 = bounds.2.min(event.tag.0);
        bounds.3 = bounds.3.max(event.tag.0);
        keys.insert(key(event, op));
    }
    let mut found = std::collections::HashMap::new();
    let mut bytes = 0;
    segments::visit_candidates(root, db, bounds, Some((index, &keys)), |m| {
        if m.source != batch.source || !eligible(&m, revision) {
            return Ok(());
        }
        let k = key(&m.event, &m.operation);
        if keys.contains(&k) {
            bytes += m.event.payload_bytes();
            if bytes > crate::MAX_QUERY_PAYLOAD_BYTES {
                return Err(Error::Capacity("archived identity payload"));
            }
            if found.insert(k, m).is_some() {
                return Err(Error::Integrity("ambiguous original in archive"));
            }
        }
        Ok(())
    })?;
    Ok(found)
}
pub(crate) fn eligible(m: &Measurement, revision: Option<i64>) -> bool {
    match m.operation {
        Operation::Revision { .. } => revision == Some(m.position.sequence),
        _ => revision.is_none(),
    }
}

const MASK_LIMIT: usize = 4096;
const MASK_SCAN_LIMIT: usize = 4 * MASK_LIMIT;

#[derive(Clone)]
pub(crate) struct Visibility {
    pub version: HistoryVersion,
    changes: Vec<(i64, Option<CommitPosition>)>,
}

impl Visibility {
    /// Resolve all endpoints at the same instant together. An end removes
    /// coverage *after* the inclusive last ns. MAX has no successor.
    fn build(version: HistoryVersion, mut masks: Vec<Mask>) -> Result<Self, Error> {
        if masks.len() > MASK_SCAN_LIMIT {
            return Err(Error::Capacity("query exceeds 16384 revision candidates"));
        }
        // The caller already restricted these masks to one tag and commit cut.
        // Equal closed intervals always have the same coverage. Older positions
        // cannot win anywhere, even under a later, partial overlap.
        if masks.len() > 1 {
            masks.sort_unstable_by_key(|m| (m.start, m.last, std::cmp::Reverse(m.pos)));
            masks.dedup_by_key(|m| (m.start, m.last));
        }
        if masks.len() > MASK_LIMIT {
            return Err(Error::Capacity(
                "query exceeds 4096 distinct revision intervals",
            ));
        }
        let mut edges = Vec::with_capacity(masks.len() * 2);
        for m in masks {
            edges.push((m.start, true, m.pos));
            if let Some(after) = m.last.checked_add(1) {
                edges.push((after, false, m.pos));
            }
        }
        edges.sort_unstable();
        let mut active = std::collections::BTreeSet::new();
        let mut changes = Vec::new();
        let mut winner = None;
        for group in edges.chunk_by(|a, b| a.0 == b.0) {
            for &(_, enter, pos) in group {
                let changed = if enter {
                    active.insert(pos)
                } else {
                    active.remove(&pos)
                };
                if !changed {
                    return Err(Error::Integrity("inconsistent revision coverage"));
                }
            }
            let next = active.last().copied();
            if next != winner {
                winner = next;
                changes.push((group[0].0, winner));
            }
        }
        Ok(Self { version, changes })
    }

    pub(crate) fn has_masks(&self) -> bool {
        !self.changes.is_empty()
    }

    pub(crate) fn includes(&self, t: i64, pos: CommitPosition, original: bool) -> bool {
        let n = self.changes.partition_point(|(start, _)| *start <= t);
        match n.checked_sub(1).and_then(|i| self.changes[i].1) {
            Some(winner) => winner == pos,
            None => original,
        }
    }

    pub(crate) fn keep(&self, row: &Measurement) -> bool {
        self.includes(
            row.event.event_time.unix_nanos,
            row.position,
            !matches!(row.operation, Operation::Revision { .. }),
        )
    }
}

impl Engine {
    pub(crate) fn visibility(
        &self,
        version: HistoryVersion,
        tag: TagId,
        range: TimeRange,
        visible: i64,
    ) -> Result<Visibility, Error> {
        let mut masks = Vec::new();
        if version == HistoryVersion::Latest {
            let end = range.end_ns.map_or(i64::MAX, |e| e - 1);
            let mut query = self.connection.prepare(
                "SELECT sequence,row_index,start_ns,last_ns FROM revision_masks
                 WHERE tag_id=?1 AND last_ns>=?2 AND start_ns<=?3 AND sequence<=?4 LIMIT ?5",
            )?;
            for mask in query.query_map(
                (
                    tag.0,
                    range.start_ns,
                    end,
                    visible,
                    MASK_SCAN_LIMIT as i64 + 1,
                ),
                |r| {
                    Ok(Mask {
                        tag,
                        pos: CommitPosition {
                            sequence: r.get(0)?,
                            row: r.get(1)?,
                        },
                        start: r.get(2)?,
                        last: r.get(3)?,
                    })
                },
            )? {
                masks.push(mask?);
            }
            let remaining = MASK_SCAN_LIMIT + 1 - masks.len();
            masks.extend(
                self.tail()
                    .masks()
                    .filter(|m| {
                        m.tag == tag
                            && m.pos.sequence <= visible
                            && m.last >= range.start_ns
                            && m.start <= end
                    })
                    .take(remaining),
            );
        }
        Visibility::build(version, masks)
    }

    pub fn raw_version(
        &self,
        tag: TagId,
        range: TimeRange,
        limit: u32,
        version: HistoryVersion,
    ) -> Result<Vec<Measurement>, Error> {
        self.raw_version_snapshot(tag, range, limit, version)?
            .execute()
    }
    pub fn raw_version_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        limit: u32,
        version: HistoryVersion,
    ) -> Result<crate::RawSnapshot, Error> {
        self.snapshot(
            tag,
            range,
            crate::query::ReadMode::Raw(limit),
            None,
            version,
        )
    }
    pub fn endpoint_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        last: bool,
        version: HistoryVersion,
    ) -> Result<crate::RawSnapshot, Error> {
        use crate::query::ReadMode;
        self.snapshot(
            tag,
            range,
            if last {
                ReadMode::Latest
            } else {
                ReadMode::First
            },
            None,
            version,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_sweep_matches_direct_selection_up_to_the_snapshot_budget() {
        let mut masks = Vec::new();
        // Reproducible collisions, adjacent intervals, point masks, long tails.
        for sequence in 1..=MASK_LIMIT as i64 {
            let start = (sequence * 937) % 521 - 260;
            masks.push(Mask {
                tag: TagId(1),
                start,
                last: if sequence % 101 == 0 {
                    i64::MAX
                } else {
                    start + (sequence % 13)
                },
                pos: CommitPosition { sequence, row: 0 },
            });
        }
        masks.reverse();
        let cut = Visibility::build(HistoryVersion::Latest, masks.clone()).unwrap();
        for t in (-280..=280).chain([i64::MIN, i64::MAX]) {
            let winner = masks
                .iter()
                .filter(|m| (m.start..=m.last).contains(&t))
                .map(|m| m.pos)
                .max();
            assert_eq!(
                cut.includes(
                    t,
                    CommitPosition {
                        sequence: 0,
                        row: 0
                    },
                    true
                ),
                winner.is_none()
            );
            if let Some(pos) = winner {
                assert!(cut.includes(t, pos, false));
                assert!(!cut.includes(
                    t,
                    CommitPosition {
                        sequence: pos.sequence,
                        row: 1
                    },
                    false
                ));
            }
        }
        for (i, m) in masks.iter_mut().enumerate() {
            m.start = i as i64;
            m.last = i as i64;
        }
        assert!(Visibility::build(HistoryVersion::Latest, masks.clone()).is_ok());
        masks.push(Mask {
            start: -1,
            last: -1,
            pos: CommitPosition {
                sequence: MASK_LIMIT as i64 + 1,
                row: 0,
            },
            ..masks[0]
        });
        let mut repeated = vec![masks[0]; MASK_SCAN_LIMIT];
        for (i, m) in repeated.iter_mut().enumerate() {
            m.pos.sequence = i as i64 + 1;
        }
        let latest = Visibility::build(HistoryVersion::Latest, repeated.clone()).unwrap();
        assert!(latest.includes(0, repeated.last().unwrap().pos, false));
        repeated.push(masks[0]);
        assert!(matches!(
            Visibility::build(HistoryVersion::Latest, repeated),
            Err(Error::Capacity(_))
        ));
        assert!(matches!(
            Visibility::build(HistoryVersion::Latest, masks),
            Err(Error::Capacity(_))
        ));
    }
}
