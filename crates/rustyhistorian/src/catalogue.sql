-- Copyright 2026 Dimitrios Zografos
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE catalogue_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    persisted_sequence INTEGER NOT NULL CHECK (persisted_sequence >= 0)
) STRICT;

INSERT INTO catalogue_state VALUES (1, 0);

CREATE TABLE segments (
    name TEXT PRIMARY KEY,
    kind INTEGER NOT NULL CHECK (kind BETWEEN 1 AND 5),
    day INTEGER NOT NULL,
    min_ns INTEGER NOT NULL,
    max_ns INTEGER NOT NULL CHECK (max_ns >= min_ns),
    min_tag INTEGER NOT NULL CHECK (min_tag > 0),
    max_tag INTEGER NOT NULL CHECK (max_tag >= min_tag),
    min_sequence INTEGER NOT NULL CHECK (min_sequence > 0),
    max_sequence INTEGER NOT NULL CHECK (max_sequence >= min_sequence),
    row_count INTEGER NOT NULL CHECK (row_count > 0),
    file_bytes INTEGER NOT NULL CHECK (file_bytes > 0),
    digest BLOB NOT NULL CHECK (length(digest) = 32)
) STRICT, WITHOUT ROWID;

CREATE INDEX segments_range ON segments (kind, min_ns, max_ns);
