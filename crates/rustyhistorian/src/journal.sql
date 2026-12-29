-- Copyright 2026 Dimitrios Zografos
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE journal_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    last_sequence INTEGER NOT NULL CHECK (last_sequence >= 0),
    events INTEGER NOT NULL CHECK (events >= 0)
) STRICT;

INSERT INTO journal_state VALUES (1, 0, 0);

CREATE TABLE sources (
    id INTEGER PRIMARY KEY CHECK (id > 0),
    epoch INTEGER NOT NULL CHECK (epoch > 0)
) STRICT;

CREATE TABLE tags (
    id INTEGER PRIMARY KEY CHECK (id > 0),
    source_id INTEGER NOT NULL REFERENCES sources (id),
    kind INTEGER NOT NULL CHECK (kind BETWEEN 1 AND 5),
    revision INTEGER NOT NULL CHECK (revision > 0)
) STRICT;
