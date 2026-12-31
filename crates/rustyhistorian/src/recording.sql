-- Copyright 2026 Dimitrios Zografos
-- SPDX-License-Identifier: Apache-2.0

CREATE TABLE recording_rules_v1 (
    tag_id INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    policy TEXT NOT NULL,
    PRIMARY KEY (tag_id,revision),
    FOREIGN KEY (tag_id,revision) REFERENCES tag_revisions(tag_id,revision)
) STRICT, WITHOUT ROWID;

-- One cursor per tag. A single temporary slot coordinates the next native commit.
-- The baseline is an ORIGINAL pointer. No values, statuses or receipts live here.
CREATE TABLE recording_cursors_v1 (
    tag_id INTEGER NOT NULL REFERENCES tags(id),
    pending INTEGER NOT NULL CHECK (pending IN (0,1)),
    epoch INTEGER NOT NULL CHECK (epoch>0),
    number INTEGER NOT NULL CHECK (number>0),
    fingerprint BLOB NOT NULL CHECK (length(fingerprint)=32),
    high_ns INTEGER NOT NULL,
    baseline_ns INTEGER,
    filtered INTEGER NOT NULL CHECK (filtered IN (0,1)),
    sequence INTEGER NOT NULL CHECK (sequence>=0),
    PRIMARY KEY (tag_id,pending)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX one_live_pending_v1 ON recording_cursors_v1(pending) WHERE pending=1;
