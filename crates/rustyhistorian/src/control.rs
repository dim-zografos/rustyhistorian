// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead, Read, Write};

use rustyhistorian::{
    Batch, Correction, Engine, Error, HistoryVersion, RawCursor, SourceId, TagDefinition, TagId,
    TagMetadata, TimeRange,
};
use serde::{Deserialize, Serialize};

const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    RegisterSource {
        source: SourceId,
        epoch: i64,
    },
    RegisterTag {
        tag: TagDefinition,
    },
    CreateTag {
        tag: TagDefinition,
        metadata: TagMetadata,
    },
    UpdateTag {
        tag: TagId,
        expected_revision: i64,
        metadata: TagMetadata,
    },
    SetRecording {
        tag: TagId,
        expected_revision: i64,
        recording: rustyhistorian::RecordingPolicy,
    },
    Recording {
        tag: TagId,
        revision: Option<i64>,
    },
    IngestLive {
        sample: rustyhistorian::LiveSample,
    },
    RetireTag {
        tag: TagId,
        expected_revision: i64,
    },
    Tag {
        tag: TagId,
        revision: Option<i64>,
    },
    FindTags {
        contains: String,
        max_rows: u32,
    },
    Ingest {
        batch: Batch,
    },
    ImportOriginal {
        batch: Batch,
    },
    Correct {
        batch: Batch,
        expected_sequence: i64,
        end_ns: Option<i64>,
        reason: String,
    },
    MultiRaw {
        tags: Vec<TagId>,
        range: TimeRange,
        max_rows_per_tag: u32,
        #[serde(default)]
        version: HistoryVersion,
    },
    Flush,
    StorageStatus,
    MeasurementBackend,
    AdvanceRetention {
        retained_from_ns: i64,
    },
    ReclaimExpired,
    Compact,
    CollectRetired,
    CollectUnreferenced,
    Raw {
        tag: TagId,
        range: TimeRange,
        #[serde(default)]
        version: HistoryVersion,
        max_rows: u32,
    },
    RawPage {
        tag: TagId,
        range: TimeRange,
        #[serde(default)]
        version: HistoryVersion,
        max_rows: u32,
        after: Option<RawCursor>,
    },
    Interpolated {
        tag: TagId,
        at_ns: i64,
        max_gap_ns: i64,
        max_samples: u32,
        #[serde(default)]
        version: HistoryVersion,
    },
    TimeWeighted {
        tag: TagId,
        range: TimeRange,
        max_hold_ns: i64,
        max_samples: u32,
        #[serde(default)]
        version: HistoryVersion,
    },
    Intervals {
        tag: TagId,
        range: TimeRange,
        width_ns: i64,
        #[serde(default)]
        version: HistoryVersion,
    },
    Aggregate {
        tag: TagId,
        range: TimeRange,
        #[serde(default)]
        version: HistoryVersion,
        max_samples: u32,
    },
    First {
        tag: TagId,
        range: TimeRange,
        #[serde(default)]
        version: HistoryVersion,
    },
    Latest {
        tag: TagId,
        range: TimeRange,
        #[serde(default)]
        version: HistoryVersion,
    },
    Event {
        source: SourceId,
        epoch: i64,
        event_id: String,
    },
}

#[derive(Serialize)]
#[serde(tag = "status", content = "data", rename_all = "snake_case")]
enum Response<T> {
    Ready,
    Ok(T),
    Error { code: &'static str, message: String },
}

pub(crate) fn serve(
    engine: &mut Engine,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<(), std::io::Error> {
    write_line(&mut output, &Response::<()>::Ready)?;
    let mut line = Vec::new();
    loop {
        line.clear();
        let length = (&mut input)
            .take(MAX_FRAME_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if length == 0 {
            return Ok(());
        }
        if length > MAX_FRAME_BYTES {
            write_line(
                &mut output,
                &Response::<()>::Error {
                    code: "capacity",
                    message: "request frame exceeds 8 MiB".into(),
                },
            )?;
            return Ok(());
        }
        match serde_json::from_slice::<Request>(&line) {
            Ok(Request::RegisterSource { source, epoch }) => {
                respond(&mut output, engine.register_source(source, epoch))?
            }
            Ok(Request::RegisterTag { tag }) => respond(&mut output, engine.register_tag(tag))?,
            Ok(Request::CreateTag { tag, metadata }) => {
                respond(&mut output, engine.create_tag(tag, metadata))?
            }
            Ok(Request::UpdateTag {
                tag,
                expected_revision,
                metadata,
            }) => {
                respond(
                    &mut output,
                    engine.update_tag(tag, expected_revision, metadata),
                )?;
            }
            Ok(Request::SetRecording{tag,expected_revision,recording})=>respond(&mut output,engine.set_recording(tag,expected_revision,recording))?,
            Ok(Request::Recording{tag,revision})=>respond(&mut output,engine.recording(tag,revision))?,
            Ok(Request::IngestLive{sample})=>respond(&mut output,engine.ingest_live(sample).map(|result|match result{
                None=>serde_json::json!({"outcome":"filtered"}),
                Some(receipt)=>serde_json::json!({"outcome":if receipt.replayed{"replayed"}else{"stored"},"receipt":receipt})
            }))?,
            Ok(Request::RetireTag {
                tag,
                expected_revision,
            }) => {
                respond(&mut output, engine.retire_tag(tag, expected_revision))?;
            }
            Ok(Request::Tag { tag, revision }) => respond(&mut output, engine.tag(tag, revision))?,
            Ok(Request::FindTags { contains, max_rows }) => {
                respond(&mut output, engine.find_tags(&contains, max_rows))?
            }
            Ok(Request::Ingest { batch }) => respond(&mut output, engine.ingest(batch))?,
            Ok(Request::ImportOriginal { batch }) => {
                respond(&mut output, engine.import_original(batch))?
            }
            Ok(Request::Correct {
                batch,
                expected_sequence,
                end_ns,
                reason,
            }) => respond(
                &mut output,
                engine.correct(
                    batch,
                    Correction {
                        expected_sequence,
                        end_ns,
                        reason,
                        actor: "local-owner".into(),
                    },
                ),
            )?,
            Ok(Request::MultiRaw {
                tags,
                range,
                max_rows_per_tag,
                version,
            }) => respond(
                &mut output,
                engine
                    .multi_raw_snapshot(&tags, range, max_rows_per_tag, version)
                    .and_then(|s| s.execute()),
            )?,
            Ok(Request::Flush) => respond(&mut output, engine.flush())?,
            Ok(Request::MeasurementBackend) => respond(&mut output, Ok(engine.backend()))?,
            Ok(Request::StorageStatus) => respond(&mut output, engine.storage_status())?,
            Ok(Request::AdvanceRetention { retained_from_ns }) => {
                respond(&mut output, engine.advance_retention(retained_from_ns))?;
            }
            Ok(Request::ReclaimExpired) => respond(&mut output, engine.reclaim_expired())?,
            Ok(Request::Compact) => respond(&mut output, engine.compact_segments())?,
            Ok(Request::CollectRetired) => respond(&mut output, engine.collect_retired())?,
            Ok(Request::CollectUnreferenced) => {
                respond(&mut output, engine.collect_unreferenced())?
            }
            Ok(Request::Raw {
                tag,
                range,
                version,
                max_rows,
            }) => respond(
                &mut output,
                engine.raw_version(tag, range, max_rows, version),
            )?,
            Ok(Request::RawPage {
                tag,
                range,
                version,
                max_rows,
                after,
            }) => {
                respond(
                    &mut output,
                    engine
                        .page_version_snapshot(tag, range, max_rows, after, version)
                        .and_then(|s| s.execute()),
                )?;
            }
            Ok(Request::Interpolated {
                tag,
                at_ns,
                max_gap_ns,
                max_samples,
                version,
            }) => respond(
                &mut output,
                engine
                    .interpolated_snapshot(tag, at_ns, max_gap_ns, max_samples, version)
                    .and_then(|s| s.execute()),
            )?,
            Ok(Request::TimeWeighted {
                tag,
                range,
                max_hold_ns,
                max_samples,
                version,
            }) => respond(
                &mut output,
                engine
                    .time_weighted_snapshot(tag, range, max_hold_ns, max_samples, version)
                    .and_then(|s| s.execute()),
            )?,
            Ok(Request::Intervals{tag,range,width_ns,version})=>respond(&mut output,
                engine.interval_snapshot(tag,range,width_ns,version).and_then(|s|s.execute()))?,
            Ok(Request::Aggregate {
                tag,
                range,
                version,
                max_samples,
            }) => respond(
                &mut output,
                engine
                    .aggregate_version_snapshot(tag, range, max_samples, version)
                    .and_then(|s| s.execute()),
            )?,
            Ok(Request::First {
                tag,
                range,
                version,
            }) => respond(
                &mut output,
                engine
                    .endpoint_snapshot(tag, range, false, version)
                    .and_then(|s| s.execute())
                    .map(|mut v| v.pop()),
            )?,
            Ok(Request::Latest {
                tag,
                range,
                version,
            }) => respond(
                &mut output,
                engine
                    .endpoint_snapshot(tag, range, true, version)
                    .and_then(|s| s.execute())
                    .map(|mut v| v.pop()),
            )?,
            Ok(Request::Event {
                source,
                epoch,
                event_id,
            }) => {
                respond(&mut output, engine.event(source, epoch, &event_id))?;
            }
            Err(error) => write_line(
                &mut output,
                &Response::<()>::Error {
                    code: "invalid",
                    message: format!(
                        "invalid request at line {}, column {}",
                        error.line(),
                        error.column()
                    ),
                },
            )?,
        }
    }
}

fn respond<T: Serialize>(output: &mut impl Write, result: Result<T, Error>) -> std::io::Result<()> {
    match result {
        Ok(value) => write_line(output, &Response::Ok(value)),
        Err(error) => write_line(
            output,
            &Response::<()>::Error {
                code: match &error {
                    Error::Invalid(_) => "invalid",
                    Error::UnknownTag(_)
                    | Error::UnknownTagRevision { .. }
                    | Error::UnknownSource(_) => "not_found",
                    Error::TagNameConflict | Error::TagRevisionConflict { .. } => "conflict",
                    Error::TagRetired(_) => "tag_retired",
                    Error::SourceScope(_) => "source_scope",
                    Error::InactiveEpoch => "inactive_epoch",
                    Error::Conflict { .. } => "conflict",
                    Error::OutsideRetention(_) => "outside_retention",
                    Error::Capacity(_) => "capacity",
                    Error::DiskFull => "disk_full",
                    Error::Busy | Error::Locked => "busy",
                    Error::Integrity(_) => "integrity",
                    _ => "storage",
                },
                message: error.to_string(),
            },
        ),
    }
}

pub(crate) fn write_line(output: &mut impl Write, value: &impl Serialize) -> std::io::Result<()> {
    serde_json::to_writer(&mut *output, value)?;
    output.write_all(b"\n")?;
    output.flush()
}
