// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";

const ratio = (bytes, count) => count === 0 ? null : bytes / count;
function amount(value) {
  assert(Number.isSafeInteger(value) && value >= 0, "Invalid storage count");
  return value;
}

// A file page belongs to exactly one category. In particular, WITHOUT ROWID
// primary keys are part of the table, not a second index allocation.
export function summarizeStorage({ status, visibleRows, files, btrees }) {
  const live = amount(status.journal_events), expired = amount(status.expired_identities);
  const archived = amount(status.archived_rows), visible = amount(visibleRows);
  const identities = amount(live + expired), tail = amount(live - archived);
  const rows = { identities, live, expired, archived, tail, visible, pendingExpiration: amount(live - visible) };
  const totalBytes = amount(Object.values(files).reduce((sum, bytes) => sum + amount(bytes), 0));
  const active = amount(status.active_archive_bytes);
  const inactiveSegmentBytes = amount(files.segments - active);
  const allocated = predicate => amount(btrees.reduce((sum, tree) =>
    sum + (predicate(tree) ? amount(tree.bytes) : 0), 0));
  const receipt = owner => owner === "journal_events" || owner === "expired_events";
  const receipts = allocated(t => receipt(t.owner) && t.name === t.owner);
  const receiptIndexes = allocated(t => receipt(t.owner) && t.name !== t.owner);
  const otherIndexes = allocated(t => !receipt(t.owner) && t.name !== t.owner);
  const manifest = allocated(t => ["segments", "retired_segments", "catalogue_state", "calendar_v1", "archive_groups_v1"].includes(t.name));
  const used = allocated(() => true);
  const metadata = amount(used - receipts - receiptIndexes - otherIndexes - manifest);
  const unassignedPages = amount(files.database - used);
  const bytesPer = {
    archivedRow: ratio(active, archived), walDataPerTailRow: ratio(files.walData, tail),
    witnessPerIdentity: ratio(files.witness, identities),
    receiptAndIndexesPerArchived: ratio(allocated(t => t.owner === "journal_events"), archived),
    receiptAndIndexesPerExpired: ratio(allocated(t => t.owner === "expired_events"), expired),
    totalPerIdentity: ratio(totalBytes, identities), totalPerVisible: ratio(totalBytes, visible),
  };
  return { rows, files, totalBytes, activeSegmentBytes: active, inactiveSegmentBytes, btrees,
    receipts, receiptIndexes, manifest, otherIndexes, metadata, unassignedPages, bytesPer };
}

// A subset of the existing ledger, never an additional file cost.
export function revisionFootprint(btrees, corrections) {
  amount(corrections);
  const sum = predicate => amount(btrees.reduce((total, tree) =>
    total + (predicate(tree) ? amount(tree.bytes) : 0), 0));
  const guard = sum(t => t.name === "revision_guard");
  const intervals = sum(t => t.name === "revision_masks");
  const indexes = sum(t => t.owner === "revision_masks" && t.name !== t.owner);
  const bytes = guard + intervals + indexes;
  return { corrections, guard, intervals, indexes, bytes, perCorrection: ratio(bytes, corrections) };
}

export function cataloguePages(db) {
  return db.prepare(`SELECT d.name, COALESCE(s.tbl_name, d.name) AS owner, SUM(d.pgsize) AS bytes,
    SUM(d.payload) AS payload, SUM(d.unused) AS unused
    FROM dbstat AS d LEFT JOIN sqlite_schema AS s ON d.name = s.name
    GROUP BY d.name, s.tbl_name ORDER BY d.name`).all();
}

// Equal-sized fresh in-memory page layouts. No benchmark or service catalogue
// is altered. Keep both unique keys, original digests and all time fields.
export function compareReceipts(source) {
  const rows = source.prepare(`SELECT source_id, epoch, event_id, sequence, row_index,
    received_ns, event_ns, removed_before_ns, content_digest FROM expired_events
    ORDER BY sequence, row_index LIMIT 65536`);
  rows.setReadBigInts(true);
  const db = new DatabaseSync(":memory:");
  try {
    const prefix = `source_id INTEGER, epoch INTEGER, event_id TEXT, sequence INTEGER,
      row_index INTEGER,`;
    const suffix = `content_digest BLOB NOT NULL CHECK(length(content_digest)=32),
      PRIMARY KEY(source_id,epoch,event_id), UNIQUE(sequence,row_index)`;
    db.exec(`PRAGMA page_size=4096; PRAGMA foreign_keys=ON; BEGIN;
      CREATE TABLE control(${prefix} received_ns INTEGER NOT NULL, event_ns INTEGER NOT NULL,
        removed_before_ns INTEGER NOT NULL CHECK(event_ns<removed_before_ns), ${suffix}) STRICT, WITHOUT ROWID;
      CREATE TABLE commits(sequence INTEGER PRIMARY KEY, received_ns INTEGER NOT NULL) STRICT;
      CREATE TABLE cutoffs(id INTEGER PRIMARY KEY, ns INTEGER UNIQUE NOT NULL) STRICT;
      CREATE TABLE normalized(${prefix} event_ns INTEGER NOT NULL, cutoff INTEGER NOT NULL REFERENCES cutoffs(id),
        ${suffix}, FOREIGN KEY(sequence) REFERENCES commits(sequence)) STRICT, WITHOUT ROWID;`);
    const insert = db.prepare("INSERT INTO control VALUES(?,?,?,?,?,?,?,?,?)");
    for (const row of rows.iterate()) insert.run(...Object.values(row));
    assert(!db.prepare(`SELECT 1 FROM control GROUP BY sequence
      HAVING min(received_ns)<>max(received_ns) LIMIT 1`).get(), "Inconsistent reception time in a commit");
    db.exec(`INSERT INTO commits SELECT sequence,min(received_ns) FROM control GROUP BY sequence;
      INSERT INTO cutoffs(ns) SELECT DISTINCT removed_before_ns FROM control ORDER BY removed_before_ns;
      INSERT INTO normalized SELECT source_id,epoch,event_id,sequence,row_index,event_ns,id,content_digest
        FROM control JOIN cutoffs ON removed_before_ns=ns ORDER BY sequence,row_index;
      CREATE VIEW reconstructed AS SELECT source_id,epoch,event_id,sequence,row_index,received_ns,
        event_ns,ns,content_digest FROM normalized JOIN commits USING(sequence) JOIN cutoffs ON cutoff=id;
      COMMIT;`);
    const count = sql => db.prepare("SELECT count(*) AS n FROM (" + sql + ")").get().n;
    for (const [left, right] of [["control", "reconstructed"], ["reconstructed", "control"]]) {
      assert.equal(count("SELECT * FROM " + left + " EXCEPT SELECT * FROM " + right), 0);
    }
    const pages = cataloguePages(db);
    const total = owners => pages.filter(p => owners.includes(p.owner)).reduce((sum, p) => sum + p.bytes, 0);
    return { verified: count("SELECT 1 FROM control"), commits: count("SELECT 1 FROM commits"),
      cutoffs: count("SELECT 1 FROM cutoffs"), controlBytes: total(["control"]),
      normalizedBytes: total(["normalized", "commits", "cutoffs"]) };
  } finally { db.close(); }
}
