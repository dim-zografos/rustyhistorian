-- Copyright 2026 Dimitrios Zografos
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE retention_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    retained_from_ns INTEGER NOT NULL,
    expired_rows INTEGER NOT NULL CHECK (expired_rows >= 0)
) STRICT;

INSERT INTO retention_state VALUES (1, -9223372036854775808, 0);

CREATE TABLE revision_guard (
    singleton INTEGER PRIMARY KEY CHECK (singleton=1),
    mask_count INTEGER NOT NULL CHECK (mask_count>=0),
    checksum BLOB NOT NULL CHECK (length(checksum)=32)
) STRICT;
INSERT INTO revision_guard VALUES (1,0,zeroblob(32));

CREATE TABLE revision_masks (
    sequence INTEGER NOT NULL CHECK(sequence>0),
    row_index INTEGER NOT NULL CHECK(row_index BETWEEN 0 AND 4095),
    tag_id INTEGER NOT NULL REFERENCES tags(id),
    start_ns INTEGER NOT NULL,
    last_ns INTEGER NOT NULL CHECK(last_ns>=start_ns),
    PRIMARY KEY(sequence,row_index)
) STRICT, WITHOUT ROWID;
CREATE INDEX masks_by_tag ON revision_masks(tag_id,last_ns);
CREATE INDEX masks_expiry ON revision_masks(last_ns);

CREATE INDEX segments_expiration ON segments (min_ns);
CREATE INDEX segments_compaction ON segments (kind, day, min_sequence);

CREATE TABLE retired_segments (
    name TEXT PRIMARY KEY,
    file_bytes INTEGER NOT NULL CHECK (file_bytes > 0)
) STRICT, WITHOUT ROWID;
