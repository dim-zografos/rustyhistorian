// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{FromRequest, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use rustyhistorian::{SourceId, TagDefinition, TagId, TagMetadata, TagRevision, ValueKind};
use serde::{Deserialize, Serialize};

use super::{Api, ApiError, config::Principal, wire::Decimal};

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Search {
        contains: String,
        max_rows: u32,
    },
    Read {
        tag: Decimal<i64>,
        revision: Option<Decimal<i64>>,
    },
    Create {
        tag: Decimal<i64>,
        source: Decimal<i64>,
        kind: ValueKind,
        metadata: TagMetadata,
    },
    Update {
        tag: Decimal<i64>,
        expected_revision: Decimal<i64>,
        metadata: TagMetadata,
    },
    Retire {
        tag: Decimal<i64>,
        expected_revision: Decimal<i64>,
    },
}

#[derive(Serialize)]
struct Definition {
    id: Decimal<i64>,
    source: Decimal<i64>,
    kind: ValueKind,
}

#[derive(Serialize)]
struct Revision {
    definition: Definition,
    revision: Decimal<i64>,
    metadata: TagMetadata,
    retired: bool,
    changed_ns: Option<Decimal<i64>>,
}

impl From<TagRevision> for Revision {
    fn from(entry: TagRevision) -> Self {
        Self {
            definition: Definition {
                id: Decimal(entry.definition.id.0),
                source: Decimal(entry.definition.source.0),
                kind: entry.definition.kind,
            },
            revision: Decimal(entry.revision),
            metadata: entry.metadata,
            retired: entry.retired,
            changed_ns: entry.changed_ns.map(Decimal),
        }
    }
}

#[derive(Serialize)]
struct Matches {
    tags: Vec<Revision>,
}

pub(super) async fn administer(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
    request: Request,
) -> Result<Response, ApiError> {
    if !principal.can_manage_tags() {
        return Err(ApiError::FORBIDDEN);
    }
    let Json(action) = Json::<Action>::from_request(request, &()).await?;
    api.execute(move |api| {
        api.with_engine(|engine| {
            let (status, revision) = match action {
                Action::Search { contains, max_rows } => {
                    let tags = engine
                        .find_tags(&contains, max_rows)?
                        .into_iter()
                        .map(Revision::from)
                        .collect();
                    return Ok(Json(Matches { tags }).into_response());
                }
                Action::Read { tag, revision } => (
                    StatusCode::OK,
                    engine.tag(TagId(tag.0), revision.map(|id| id.0))?,
                ),
                Action::Create {
                    tag,
                    source,
                    kind,
                    metadata,
                } => {
                    let definition = TagDefinition {
                        id: TagId(tag.0),
                        source: SourceId(source.0),
                        kind,
                    };
                    (
                        StatusCode::CREATED,
                        engine.create_tag(definition, metadata)?,
                    )
                }
                Action::Update {
                    tag,
                    expected_revision,
                    metadata,
                } => (
                    StatusCode::OK,
                    engine.update_tag(TagId(tag.0), expected_revision.0, metadata)?,
                ),
                Action::Retire {
                    tag,
                    expected_revision,
                } => (
                    StatusCode::OK,
                    engine.retire_tag(TagId(tag.0), expected_revision.0)?,
                ),
            };
            Ok((status, Json(Revision::from(revision))).into_response())
        })
        .map_err(ApiError::from)
    })
    .await
}
