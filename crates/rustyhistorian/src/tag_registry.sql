-- Copyright 2026 Dimitrios Zografos
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE tag_names (
    tag_id INTEGER PRIMARY KEY REFERENCES tags (id),
    name TEXT NOT NULL,
    retired INTEGER NOT NULL CHECK (retired IN (0, 1))
) STRICT;

CREATE UNIQUE INDEX tag_active_name ON tag_names (name) WHERE retired = 0;

CREATE TABLE tag_revisions (
    tag_id INTEGER NOT NULL REFERENCES tags (id),
    revision INTEGER NOT NULL CHECK (revision > 0),
    name TEXT NOT NULL,
    description TEXT,
    engineering_unit TEXT,
    retired INTEGER NOT NULL CHECK (retired IN (0, 1)),
    changed_ns INTEGER,
    PRIMARY KEY (tag_id, revision)
) STRICT, WITHOUT ROWID;

INSERT INTO tag_names (tag_id, name, retired)
SELECT id, 'tag-' || id, 0 FROM tags;

INSERT INTO tag_revisions (tag_id, revision, name, retired)
SELECT tags.id, tags.revision, tag_names.name, tag_names.retired
FROM tags JOIN tag_names ON tags.id = tag_names.tag_id;
