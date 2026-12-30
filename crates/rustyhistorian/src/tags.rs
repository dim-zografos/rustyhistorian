// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use rusqlite::{Connection, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::{Error, RecordingPolicy, SourceId, TagDefinition, TagId, journal, recording};

const REVISION_FIELDS: &str = "t.id, t.source_id, t.kind, r.revision, r.name, \
    r.description, r.engineering_unit, r.retired, r.changed_ns";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TagMetadata {
    pub name: String,
    pub description: Option<String>,
    pub engineering_unit: Option<String>,
}

impl TagMetadata {
    pub(crate) fn default_for(tag: TagId) -> Self {
        Self {
            name: format!("tag-{}", tag.0),
            description: None,
            engineering_unit: None,
        }
    }

    fn validate(&self) -> Result<(), Error> {
        fn label(text: &str, max_bytes: usize) -> bool {
            !text.is_empty()
                && text.len() <= max_bytes
                && text.trim() == text
                && !text.chars().any(char::is_control)
        }
        if !label(&self.name, 256) {
            return Err(Error::Invalid(
                "tag name must be 1–256 UTF-8 bytes with no controls or outer whitespace",
            ));
        }
        if self
            .description
            .as_ref()
            .is_some_and(|text| text.len() > 4096 || text.contains('\0'))
        {
            return Err(Error::Invalid(
                "tag description exceeds its length or encoding limits",
            ));
        }
        if self
            .engineering_unit
            .as_ref()
            .is_some_and(|unit| !label(unit, 64))
        {
            return Err(Error::Invalid(
                "engineering unit must be 1–64 UTF-8 bytes with no controls or outer whitespace",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TagRevision {
    pub definition: TagDefinition,
    pub revision: i64,
    pub metadata: TagMetadata,
    pub retired: bool,
    pub changed_ns: Option<i64>,
}

pub(crate) enum TagChange {
    Edit(TagMetadata, Option<RecordingPolicy>),
    Retire,
}

pub(crate) fn create(
    connection: &mut Connection,
    definition: TagDefinition,
    metadata: TagMetadata,
    changed_ns: i64,
    policy: RecordingPolicy,
) -> Result<TagRevision, Error> {
    if definition.id.0 <= 0 || definition.source.0 <= 0 {
        return Err(Error::Invalid("tag and source IDs must be positive"));
    }
    metadata.validate()?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !tx.query_one(
        "SELECT EXISTS(SELECT 1 FROM sources WHERE id = ?1)",
        [definition.source.0],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::UnknownSource(definition.source));
    }
    if tx.query_one(
        "SELECT EXISTS(SELECT 1 FROM tags WHERE id = ?1)",
        [definition.id.0],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::Invalid("tag ID is already registered"));
    }
    ensure_name(&tx, definition.id, &metadata.name)?;
    tx.execute(
        "INSERT INTO tags VALUES (?1, ?2, ?3, 1)",
        (
            definition.id.0,
            definition.source.0,
            journal::kind_code(definition.kind),
        ),
    )?;
    tx.execute(
        "INSERT INTO tag_names VALUES (?1, ?2, 0)",
        (definition.id.0, &metadata.name),
    )?;
    let row = TagRevision {
        definition,
        revision: 1,
        metadata,
        retired: false,
        changed_ns: Some(changed_ns),
    };
    insert_revision(&tx, &row)?;
    if policy != RecordingPolicy::default() {
        recording::save(&tx, &row, policy)?;
    }
    tx.commit()?;
    Ok(row)
}

pub(crate) fn change(
    connection: &mut Connection,
    tag: TagId,
    expected: i64,
    edit: TagChange,
    changed_ns: i64,
) -> Result<TagRevision, Error> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let prior = get(&tx, tag, None)?;
    if prior.revision != expected {
        return Err(Error::TagRevisionConflict {
            expected,
            actual: prior.revision,
        });
    }
    if prior.retired {
        return Err(Error::TagRetired(tag));
    }
    let (metadata, retired, changed_policy) = match edit {
        TagChange::Edit(metadata, policy) => {
            let changed = if let Some(p) = policy {
                p.validate(prior.definition.kind)?;
                (recording::lookup(&tx, tag, prior.revision, prior.definition.kind)?.1 != p)
                    .then_some(p)
            } else {
                None
            };
            metadata.validate()?;
            if prior.metadata.engineering_unit.is_some()
                && prior.metadata.engineering_unit != metadata.engineering_unit
            {
                return Err(Error::Invalid(
                    "an established engineering unit requires a new tag to change",
                ));
            }
            if prior.metadata == metadata && changed.is_none() {
                return Ok(prior);
            }
            ensure_name(&tx, tag, &metadata.name)?;
            (metadata, false, changed)
        }
        TagChange::Retire => (prior.metadata, true, None),
    };
    let revision = prior
        .revision
        .checked_add(1)
        .ok_or(Error::Capacity("tag revision exhausted"))?;
    let row = TagRevision {
        definition: prior.definition,
        revision,
        metadata,
        retired,
        changed_ns: Some(changed_ns),
    };
    tx.execute(
        "UPDATE tags SET revision = ?2 WHERE id = ?1",
        (tag.0, revision),
    )?;
    tx.execute(
        "UPDATE tag_names SET name = ?2, retired = ?3 WHERE tag_id = ?1",
        (tag.0, &row.metadata.name, row.retired),
    )?;
    insert_revision(&tx, &row)?;
    if let Some(p) = changed_policy {
        recording::save(&tx, &row, p)?;
    }
    #[cfg(test)]
    crate::recovery_tests::checkpoint("before_tag_update");
    tx.commit()?;
    Ok(row)
}

pub(crate) fn get(
    connection: &Connection,
    tag: TagId,
    revision: Option<i64>,
) -> Result<TagRevision, Error> {
    let mut statement = connection.prepare(&format!(
        "SELECT {REVISION_FIELDS} FROM tags t JOIN tag_revisions r
         ON r.tag_id = t.id AND r.revision = coalesce(?2, t.revision) WHERE t.id = ?1",
    ))?;
    let mut rows = statement.query((tag.0, revision))?;
    match (rows.next()?, revision) {
        (Some(row), _) => read_revision(row),
        (None, Some(revision)) => Err(Error::UnknownTagRevision { tag, revision }),
        (None, None) => Err(Error::UnknownTag(tag)),
    }
}

pub(crate) fn find(
    connection: &Connection,
    contains: &str,
    max_rows: u32,
) -> Result<Vec<TagRevision>, Error> {
    if contains.len() > 256 || contains.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "tag search text exceeds its length or encoding limits",
        ));
    }
    if !(1..=256).contains(&max_rows) {
        return Err(Error::Capacity("tag search requires a limit of 1–256 tags"));
    }
    let mut statement = connection.prepare(&format!(
        "SELECT {REVISION_FIELDS} FROM tag_names n JOIN tags t ON t.id = n.tag_id
         JOIN tag_revisions r ON r.tag_id = t.id AND r.revision = t.revision
         WHERE n.retired = 0 AND instr(n.name, ?1) > 0 ORDER BY n.name, t.id LIMIT ?2",
    ))?;
    let mut rows = statement.query((contains, max_rows + 1))?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        if result.len() == max_rows as usize {
            return Err(Error::Capacity("tag search result exceeds its row limit"));
        }
        result.push(read_revision(row)?);
    }
    Ok(result)
}

pub(crate) fn verify(connection: &Connection) -> Result<(), Error> {
    let inconsistent = connection.query_one(
        "SELECT EXISTS(SELECT 1 FROM tags t
         LEFT JOIN tag_names n ON n.tag_id = t.id
         LEFT JOIN tag_revisions r ON r.tag_id = t.id AND r.revision = t.revision
         WHERE n.tag_id IS NULL OR r.tag_id IS NULL OR n.name <> r.name OR n.retired <> r.retired)",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if inconsistent {
        return Err(Error::Integrity(
            "current tag metadata is incomplete or inconsistent",
        ));
    }
    Ok(())
}

fn ensure_name(connection: &Connection, tag: TagId, name: &str) -> Result<(), Error> {
    if connection.query_one(
        "SELECT EXISTS(SELECT 1 FROM tag_names WHERE name = ?1 AND retired = 0 AND tag_id <> ?2)",
        (name, tag.0),
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::TagNameConflict);
    }
    Ok(())
}

fn insert_revision(connection: &Connection, row: &TagRevision) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO tag_revisions VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            row.definition.id.0,
            row.revision,
            row.metadata.name,
            row.metadata.description,
            row.metadata.engineering_unit,
            row.retired,
            row.changed_ns,
        ],
    )?;
    Ok(())
}

fn read_revision(row: &Row<'_>) -> Result<TagRevision, Error> {
    Ok(TagRevision {
        definition: TagDefinition {
            id: TagId(row.get(0)?),
            source: SourceId(row.get(1)?),
            kind: journal::decode_kind(row.get(2)?)?,
        },
        revision: row.get(3)?,
        metadata: TagMetadata {
            name: row.get(4)?,
            description: row.get(5)?,
            engineering_unit: row.get(6)?,
        },
        retired: row.get(7)?,
        changed_ns: row.get(8)?,
    })
}
