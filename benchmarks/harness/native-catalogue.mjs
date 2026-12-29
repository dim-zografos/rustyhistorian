// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Standalone read-only SQL diagnostic for an already stopped synthetic service run.
// Node's SQLite build is independently identified. Validate any change in Rust.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { performance } from "node:perf_hooks";
import { DatabaseSync } from "node:sqlite";

const lab = process.argv[2];
assert.match(lab, /^mixed-(win32|linux)-[A-Za-z0-9]{6}$/);
const directory = join("benchmarks", "results", lab);
const run = JSON.parse(await readFile(join(directory, "results.json"), "utf8"));
assert.equal(run.config.backend, "native");
const db = new DatabaseSync(join(directory, "state", "catalogue", "forgehistorian.sqlite3"), { readOnly: true });
try {
  db.exec("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN");
  assert.equal(db.prepare("PRAGMA user_version").get().user_version, 7);
  const counts = db.prepare(`SELECT (SELECT events FROM journal_state) AS live,
    (SELECT expired_rows FROM retention_state) AS expired,
    (SELECT mask_count FROM revision_guard) AS masks`).get();
  assert.equal(counts.live, run.storage.archived_rows);
  assert.equal(counts.expired, run.storage.expired_identities);
  const variants = {
    expiry: "SELECT EXISTS(SELECT 1 FROM revision_masks WHERE last_ns < (SELECT retained_from_ns FROM retention_state)) AS invalid",
    coverage: "SELECT (SELECT events FROM journal_state) <> (SELECT COALESCE(SUM(row_count),0) FROM segments) AS invalid",
    revisions: "SELECT (SELECT count(*) FROM revision_masks) <> (SELECT mask_count FROM revision_guard) AS invalid",
    legacy: "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN ('expired_events','journal_events')) AS invalid",
    quick: "PRAGMA quick_check",
  };
  const metrics = {};
  const sequence = Object.keys(variants);
  for (let i = 0; i < 4; i++) {
    for (const key of sequence) {
      const sql = variants[key];
      const result = metrics[key] ??= { sql, ms: [], plan: db.prepare("EXPLAIN QUERY PLAN " + sql).all().map(row => row.detail) };
      const t = performance.now();
      const value = db.prepare(sql).get();
      result.ms.push(performance.now() - t);
      if (key === "quick") assert.equal(value.quick_check, "ok");
      else assert.equal(value.invalid, 0);
    }
    sequence.reverse();
  }
  console.log(JSON.stringify({ lab, node: process.version, sqlite: process.versions.sqlite, counts, metrics }, null, 2));
} finally {
  db.close();
}
