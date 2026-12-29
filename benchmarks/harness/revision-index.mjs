// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// In-memory SQLite only. No path, input database, service or persistent DDL.
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import { arch, cpus, platform, release } from "node:os";
import { DatabaseSync } from "node:sqlite";
import { cataloguePages } from "./storage-accounting.mjs";

const select = `SELECT sequence,row_index,start_ns,last_ns FROM revision_masks
  WHERE tag_id=? AND last_ns>=? AND start_ns<=? AND sequence<=? LIMIT ?`;

export function compareIndexes(revisions, repeats) {
  assert(Number.isInteger(revisions) && revisions >= 2 && revisions <= 256);
  assert(Number.isInteger(repeats) && repeats > 0 && repeats <= 50);
  const rows = [];
  const time = i => 1704067200000000001n + BigInt(i) * 10000000n;
  // Two tags. First revisit the same 64 time cells. Then edit disjoint cells.
  for (const tag of [1, 2]) {
    for (let generation = 0; generation < revisions; generation++) {
      for (let i = 0; i < 64; i++) {
        const sequence = (tag - 1) * revisions + generation + 1;
        const cell = tag === 1 ? i : 64 * generation + i;
        rows.push([sequence, i, tag, time(cell), time(cell + 1) - 1n]);
      }
    }
  }
  const dbs = [];
  try {
    const layouts = ["original", "covering"].map(name => {
      const db = new DatabaseSync(":memory:");
      dbs.push(db);
      db.exec(`PRAGMA page_size=4096;
        CREATE TABLE revision_masks(sequence INTEGER NOT NULL, row_index INTEGER NOT NULL,
          tag_id INTEGER NOT NULL, start_ns INTEGER NOT NULL, last_ns INTEGER NOT NULL,
          PRIMARY KEY(sequence,row_index)) STRICT, WITHOUT ROWID;
        CREATE INDEX masks_by_tag ON revision_masks(tag_id,last_ns${name === "covering" ? ",start_ns" : ""});
        CREATE INDEX masks_expiry ON revision_masks(last_ns);
        BEGIN;`);
      const insert = db.prepare("INSERT INTO revision_masks VALUES(?,?,?,?,?)");
      for (const row of rows) insert.run(...row);
      db.exec("COMMIT; PRAGMA query_only=ON");
      const pages = cataloguePages(db);
      return { name, indexBytes: pages.find(p => p.name === "masks_by_tag").bytes,
        plan: db.prepare("EXPLAIN QUERY PLAN " + select).all(1,time(0),time(63),revisions,16385).map(p => p.detail) };
    });
    const statements = dbs.map(db => {
      const query = db.prepare(select);
      query.setReadBigInts(true);
      query.setReturnArrays(true);
      return query;
    });
    const probes = [];
    function check(name, tag, start, end, through = revisions * 2) {
      // Independently enumerate the correct candidates including their
      // physical positions. Ignore SQLite output order.
      const expected = rows.filter(([seq,,id,a,b]) =>
        id === tag && seq <= through && a <= end && b >= start)
        .map(([seq,i,,a,b]) => [BigInt(seq), BigInt(i), a, b]);
      const probe = { name, rows: expected.length, original: [], covering: [] };
      for (let trial = 0; trial <= repeats; trial++) {
        for (const j of trial % 2 ? [0,1] : [1,0]) {
          const begin = performance.now();
          const result = statements[j].all(tag, start, end, through, 16385);
          const elapsed = performance.now() - begin;
          if (!trial) {
            result.sort((a,b) => Number(a[0]-b[0] || a[1]-b[1]));
            assert.deepEqual(result, expected);
          } else {
            assert.equal(result.length, expected.length);
            probe[layouts[j].name].push(+elapsed.toFixed(5));
          }
        }
      }
      probes.push(probe);
    }
    const last = 64 * revisions;
    check("dense-all", 1, time(0), time(64)-1n);
    check("dense-boundary", 1, time(1)-1n, time(1)-1n);
    check("old-cut", 1, time(0), time(0), Math.floor(revisions/2));
    check("early", 2, time(0), time(0));
    check("recent", 2, time(last)-1n, time(last)-1n);
    check("outside", 2, time(last), time(last));
    return { rows: rows.length, layouts, probes };
  } finally { for (const db of dbs) db.close(); }
}

if (import.meta.main) {
  const [output, ...extra] = process.argv.slice(2);
  assert(output && !extra.length, "Supply one unused evidence filename");
  const evidence = { started: new Date().toISOString(), node: process.version, sqlite: process.versions.sqlite,
    platform: platform(), release: release(), arch: arch(), cpu: cpus()[0].model, unit: "ms",
    ...compareIndexes(256, 30) };
  await writeFile(output, JSON.stringify(evidence, null, 2) + "\n", { flag: "wx" });
}
