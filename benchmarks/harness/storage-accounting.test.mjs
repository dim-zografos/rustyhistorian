// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from "node:test";
import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { cataloguePages, compareReceipts, summarizeStorage, revisionFootprint } from "./storage-accounting.mjs";

test("revision cost is a subset of catalogue pages and is divided by physical edits", () => {
  const btrees = ["revision_guard", "revision_masks", "masks_by_tag", "masks_expiry", "tag_revisions"]
    .map((name, i) => ({ name, owner: i === 2 || i === 3 ? "revision_masks" : name, bytes: 4096 }));
  assert.deepEqual(revisionFootprint(btrees, 128), {
    corrections: 128, guard: 4096, intervals: 4096, indexes: 8192, bytes: 16384, perCorrection: 128,
  });
  assert.equal(revisionFootprint(btrees, 0).perCorrection, null);
  assert.throws(() => revisionFootprint(btrees, -1));
});

function fixture() {
  return {
    status: { journal_events: 9, expired_identities: 11, archived_rows: 6, active_archive_bytes: 90 },
    visibleRows: 7,
    files: { database: 1000, sidecars: 12, segments: 110, walData: 60, witness: 20, other: 2 },
    btrees: [
      ["journal_events", "journal_events", 120],
      ["expired_events", "expired_events", 330],
      ["sqlite_autoindex_expired_events_2", "expired_events", 110],
      ["journal_events_expiration", "journal_events", 60],
      ["segments", "segments", 40],
      ["segments_range", "segments", 5],
      ["tags", "tags", 30],
      ["sqlite_schema", "sqlite_schema", 15],
    ].map(([name, owner, bytes]) => ({ name, owner, bytes })),
  };
}

test("archive, retry and total byte ratios count different observations", () => {
  const x = summarizeStorage(fixture());
  assert.deepEqual(x.rows, { identities: 20, live: 9, expired: 11, archived: 6, tail: 3,
    visible: 7, pendingExpiration: 2 });
  assert.equal(x.receipts, 450);
  assert.equal(x.receiptIndexes, 170);
  assert.equal(x.manifest, 40);
  assert.equal(x.otherIndexes, 5);
  assert.equal(x.metadata, 45);
  assert.equal(x.unassignedPages, 290);
  assert.equal(x.totalBytes, 1204);
  assert.deepEqual(x.bytesPer, {
    archivedRow: 15, walDataPerTailRow: 20, witnessPerIdentity: 1,
    receiptAndIndexesPerArchived: 30, receiptAndIndexesPerExpired: 40,
    totalPerIdentity: 60.2, totalPerVisible: 1204 / 7,
  });
  assert.equal(x.inactiveSegmentBytes, 20);
});

test("zero denominators stay unreported and inconsistent ledgers cannot produce rates", () => {
  const empty = fixture();
  empty.status.journal_events = 6;
  empty.visibleRows = 0;
  assert.equal(summarizeStorage(empty).bytesPer.walDataPerTailRow, null);
  assert.equal(summarizeStorage(empty).bytesPer.totalPerVisible, null);
  for (const change of [
    x => x.visibleRows = 10,
    x => x.status.archived_rows = 10,
    x => x.files.database = 500,
    x => x.files.segments = 89,
    x => x.files.other = -1,
    x => x.status.expired_identities = Number.MAX_SAFE_INTEGER,
  ]) {
    const x = fixture();
    change(x);
    assert.throws(() => summarizeStorage(x));
  }
});

test("page inventory charges automatic and explicit receipt indexes only once", () => {
  const db = new DatabaseSync(":memory:");
  try {
    db.exec(`CREATE TABLE journal_events(event TEXT PRIMARY KEY, position INTEGER UNIQUE) WITHOUT ROWID;
      CREATE INDEX journal_events_expiration ON journal_events(position);
      INSERT INTO journal_events VALUES ('sample', 1);`);
    const pages = cataloguePages(db);
    const tree = pages.filter(t => t.owner === "journal_events");
    assert.equal(tree.length, 3);
    assert.equal(tree.filter(t => t.name === "journal_events").length, 1);
    const bytes = db.prepare("SELECT page_size * page_count AS n FROM pragma_page_size, pragma_page_count").get().n;
    assert.equal(pages.reduce((n, t) => n + t.bytes, 0), bytes);
  } finally { db.close(); }
});

test("expiry layout diagnostic preserves exact nanoseconds, keys and digest bytes", () => {
  const db = new DatabaseSync(":memory:");
  try {
    db.exec(`CREATE TABLE expired_events(source_id, epoch, event_id, sequence, row_index,
      received_ns, event_ns, removed_before_ns, content_digest);
      INSERT INTO expired_events VALUES
        (1,1,'a',1,0,1800000000000000001,1,7,zeroblob(32)),
        (1,1,'b',1,1,1800000000000000001,2,9,randomblob(32)),
        (2,1,'a',2,0,1800000000000000002,2,7,randomblob(32));`);
    const result = compareReceipts(db);
    assert.equal(result.verified, 3);
    assert.equal(result.commits, 2);
    assert.equal(result.cutoffs, 2);
    assert(result.controlBytes > 0 && result.normalizedBytes > 0);
    db.exec("UPDATE expired_events SET received_ns = received_ns + 1 WHERE row_index = 1");
    assert.throws(() => compareReceipts(db), /inconsistent reception/i);
  } finally { db.close(); }
});
