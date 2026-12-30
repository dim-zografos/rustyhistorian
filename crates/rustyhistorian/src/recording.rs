// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Explicit live acquisition. Lossless writes, imports and corrections never pass here.
use crate::{
    Engine, Error, NewEvent, Receipt, SourceId, TagDefinition, TagId, TagMetadata, TagRevision,
    Value, ValueKind,
    engine::reception_time,
    tags::{self, TagChange},
};
use num_bigint::BigInt;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingPolicy {
    pub rule: RecordingRule,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heartbeat_ms: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecordingRule {
    #[default]
    All,
    Cyclic {
        interval_ms: u32,
    },
    OnChange,
    AbsoluteDelta {
        threshold: f64,
    },
    PercentageDelta {
        percent: f64,
        low: f64,
        high: f64,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveSample {
    pub source: SourceId,
    pub epoch: i64,
    pub number: i64,
    pub event: NewEvent,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub reconnected: bool,
}

impl RecordingPolicy {
    pub(crate) fn validate(&self, kind: ValueKind) -> Result<(), Error> {
        let numeric = matches!(
            kind,
            ValueKind::Float | ValueKind::Signed | ValueKind::Unsigned
        );
        let valid = match self.rule {
            RecordingRule::All | RecordingRule::OnChange => true,
            RecordingRule::Cyclic { interval_ms } => interval_ms > 0,
            RecordingRule::AbsoluteDelta { threshold } => {
                numeric && threshold.is_finite() && threshold >= 0.
            }
            RecordingRule::PercentageDelta { percent, low, high } => {
                numeric
                    && (0.0..=100.0).contains(&percent)
                    && low.is_finite()
                    && high.is_finite()
                    && high > low
            }
        };
        if !valid || self.heartbeat_ms == Some(0) {
            return Err(Error::Invalid(
                "invalid live recording settings for tag type",
            ));
        }
        Ok(())
    }

    pub(crate) fn select(&self, previous: &NewEvent, next: &NewEvent) -> bool {
        let now = next.event_time.unix_nanos;
        let then = previous.event_time.unix_nanos;
        if previous.quality != next.quality
            || previous.value.is_some() != next.value.is_some()
            || self
                .heartbeat_ms
                .is_some_and(|ms| now.abs_diff(then) >= u64::from(ms) * 1_000_000)
        {
            return true;
        }
        match self.rule {
            RecordingRule::All => true,
            RecordingRule::Cyclic { interval_ms } => {
                let width = i64::from(interval_ms) * 1_000_000;
                now.div_euclid(width) != then.div_euclid(width)
            }
            RecordingRule::OnChange => next.value != previous.value,
            RecordingRule::AbsoluteDelta { threshold } => {
                distance(previous, next) > scaled(threshold)
            }
            RecordingRule::PercentageDelta { percent, low, high } => {
                ((distance(previous, next) * 100u32) << 1074usize)
                    > (scaled(high) - scaled(low)) * scaled(percent)
            }
        }
    }
}

// Compare in units of the smallest binary64 subnormal. This keeps u64/i64 exact,
// including thresholds at 2^53 and opposite finite endpoints near f64::MAX.
fn scaled(n: f64) -> BigInt {
    let bits = n.to_bits();
    let exp = ((bits >> 52) & 2047) as usize;
    let mantissa = (bits & ((1 << 52) - 1)) | (u64::from(exp != 0) << 52);
    let units = BigInt::from(mantissa) << exp.saturating_sub(1);
    if n.is_sign_negative() { -units } else { units }
}
fn distance(a: &NewEvent, b: &NewEvent) -> BigInt {
    match (&a.value, &b.value) {
        (Some(Value::Unsigned(x)), Some(Value::Unsigned(y))) => {
            BigInt::from(x.abs_diff(*y)) << 1074usize
        }
        (Some(Value::Signed(x)), Some(Value::Signed(y))) => {
            BigInt::from(x.abs_diff(*y)) << 1074usize
        }
        (Some(Value::Float(x)), Some(Value::Float(y))) => scaled(x.max(*y)) - scaled(x.min(*y)),
        _ => BigInt::from(0), // two nulls, transitions have already been selected
    }
}

// The optional v1 catalogue extension is created only on an explicit configuration
// change or first live request. Reading a pre-extension store never migrates it.
pub(crate) fn enabled(db: &Connection) -> Result<bool, Error> {
    match db.query_one("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('recording_rules_v1','recording_cursors_v1')",[],|r|r.get::<_,i64>(0))?{
        0=>Ok(false),2=>Ok(true),_=>Err(Error::Integrity("incomplete recording catalogue"))
    }
}
pub(crate) fn install(db: &Connection) -> Result<(), Error> {
    if !enabled(db)? {
        db.execute_batch(include_str!("recording.sql"))?;
    }
    Ok(())
}

pub(crate) fn lookup(
    db: &Connection,
    tag: TagId,
    revision: i64,
    kind: ValueKind,
) -> Result<(i64, RecordingPolicy), Error> {
    if enabled(db)? && let Some((generation,text))=db.query_row(
        "SELECT revision,policy FROM recording_rules_v1 WHERE tag_id=?1 AND revision<=?2 ORDER BY revision DESC LIMIT 1",
        (tag.0,revision),|r|Ok((r.get(0)?,r.get::<_,String>(1)?))).optional()? {
        let invalid=||Error::Integrity("invalid recording rule");
        let p:RecordingPolicy=serde_json::from_str(&text).map_err(|_|invalid())?;
        p.validate(kind).map_err(|_|invalid())?;
        return Ok((generation,p))
    }
    Ok((1, RecordingPolicy::default()))
}

pub(crate) fn save(
    db: &Connection,
    row: &TagRevision,
    policy: RecordingPolicy,
) -> Result<(), Error> {
    policy.validate(row.definition.kind)?;
    install(db)?;
    let encoded =
        serde_json::to_string(&policy).map_err(|_| Error::Invalid("recording policy encoding"))?;
    db.execute(
        "INSERT INTO recording_rules_v1(tag_id,revision,policy) VALUES(?1,?2,?3)",
        (row.definition.id.0, row.revision, encoded),
    )?;
    Ok(())
}

impl Engine {
    pub fn recording(&self, tag: TagId, revision: Option<i64>) -> Result<RecordingPolicy, Error> {
        let row = self.tag(tag, revision)?;
        Ok(lookup(&self.connection, tag, row.revision, row.definition.kind)?.1)
    }
    pub fn set_recording(
        &mut self,
        tag: TagId,
        expected: i64,
        policy: RecordingPolicy,
    ) -> Result<TagRevision, Error> {
        let metadata = self.tag(tag, None)?.metadata;
        self.configure_tag(tag, expected, metadata, Some(policy))
    }
    pub fn configure_tag(
        &mut self,
        tag: TagId,
        expected: i64,
        metadata: TagMetadata,
        policy: Option<RecordingPolicy>,
    ) -> Result<TagRevision, Error> {
        self.native.invalidate(tag);
        tags::change(
            &mut self.connection,
            tag,
            expected,
            TagChange::Edit(metadata, policy),
            reception_time()?,
        )
    }
    pub fn create_configured_tag(
        &mut self,
        definition: TagDefinition,
        metadata: TagMetadata,
        policy: RecordingPolicy,
    ) -> Result<TagRevision, Error> {
        tags::create(
            &mut self.connection,
            definition,
            metadata,
            reception_time()?,
            policy,
        )
    }
    /// One in-flight delivery per tag. None is a filtered decision, never a receipt.
    pub fn ingest_live(&mut self, sample: LiveSample) -> Result<Option<Receipt>, Error> {
        self.native
            .ingest_live(&self.root, &self.connection, sample)
    }
}
