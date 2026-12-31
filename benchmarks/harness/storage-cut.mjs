// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Opt-in extension to the offline synthetic audit. Only the private copy is opened.
import assert from "node:assert/strict";
import { copyFile, mkdir, readdir, realpath, stat } from "node:fs/promises";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { session, treeBytes } from "../sustained-lab.mjs";
import { cataloguePages, compareReceipts, summarizeStorage } from "./storage-accounting.mjs";

const dataFile = "forgehistorian.sqlite3";
const segmentPath = "catalogue/segments";

export async function inventory(root, destination, budget = Number.MAX_SAFE_INTEGER) {
  const links = new Map();
  const files = { database: 0, sidecars: 0, segments: 0, walData: 0, witness: 0, other: 0 };
  let entries = 0;
  async function visit(relative = "") {
    const dir = resolve(root, relative);
    assert.equal(await realpath(dir), dir);
    if (destination) await mkdir(join(destination, relative));
    for (const entry of await readdir(dir, { withFileTypes: true })) {
      assert(++entries <= 100000);
      const name = relative + entry.name;
      if (entry.isDirectory()) {
        assert(["catalogue", segmentPath, "wal"].includes(name) || /^archive(?:\/\d{4}(?:\/\d{2})?)?$/.test(name));
        await visit(name + "/");
        continue;
      }
      assert(entry.isFile());
      const file = join(root, name);
      const info = await stat(file,{bigint:true});
      const size = Number(info.size);
      const alias = name.startsWith("archive/");
      if (alias || info.nlink !== 1n) {
        assert.equal(info.nlink,2n,"Only generation/calendar pairs may share a file");
        const id = info.dev + ":" + info.ino;
        const pair = links.get(id) ?? new Set();
        if (alias) assert(/^archive\/(\d{4})\/(\d{2})\/\1-\2-\d{2}-(float|signed|unsigned|boolean|text)\.parquet$/.test(name));
        else assert(/^catalogue\/segments\/segment-\d+-\d+--?\d+-[1-5]-\d+\.parquet$/.test(name));
        assert(!pair.has(alias));
        pair.add(alias);
        links.set(id,pair);
        // Calendar names are reconstructed from the copied catalogue on open.
        if (alias) continue;
      }
      assert(size <= budget, "Copy exceeds stopped lab size");
      budget -= size;
      const key = name === "catalogue/" + dataFile ? "database"
        : name === "wal/commits.rhi" ? "witness"
        : /^wal\/\d+\.rhw$/.test(name) ? "walData"
        : name.startsWith(segmentPath + "/") && name.endsWith(".parquet") ? "segments"
        : name.startsWith("catalogue/" + dataFile + "-") ? "sidecars" : "other";
      files[key] += size;
      if (destination) await copyFile(file, join(destination, name));
    }
  }
  await visit();
  for(const pair of links.values()) assert.equal(pair.size,2,'Unpaired hard link in stopped store');
  assert(files.database > 0 && files.walData > 0 && files.witness > 0);
  return files;
}

export async function measure(clone, status, visibleRows, compare = false) {
  const files = await inventory(clone);
  // Measure only quiescent roots. Open the copy, never the source, for DBSTAT.
  const db = new DatabaseSync(join(clone, "catalogue", dataFile), { readOnly: true });
  try {
    db.exec("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN");
    const version = db.prepare("PRAGMA user_version").get().user_version;
    assert([5, 6, 7].includes(version), "Unsupported offline evidence format");
    const v2 = version === 6 || version === 7;
    const counts = db.prepare(v2 ? `SELECT (SELECT events FROM journal_state) AS archived,
      (SELECT expired_rows FROM retention_state) AS expired,
      (SELECT coalesce(sum(file_bytes),0) FROM segments) AS active` : `SELECT (SELECT count(*) FROM journal_events) AS archived,
      (SELECT count(*) FROM expired_events) AS expired,
      (SELECT coalesce(sum(file_bytes),0) FROM segments) AS active`).get();
    assert.equal(counts.archived, status.archived_rows);
    assert.equal(counts.expired, status.expired_identities);
    assert.equal(counts.active, status.active_archive_bytes);
    const btrees = cataloguePages(db);
    const report = summarizeStorage({ status, visibleRows, files, btrees });
    report.retiredCatalogBytes = db.prepare("SELECT coalesce(sum(file_bytes),0) AS n FROM retired_segments").get().n;
    const free = db.prepare("SELECT page_size * freelist_count AS bytes FROM pragma_page_size, pragma_freelist_count").get();
    assert.equal(report.unassignedPages, free.bytes, "Unaccounted catalogue pages");
    if (compare && !v2) report.receiptExperiment = compareReceipts(db);
    return report;
  } finally { db.close(); }
}

export async function storageTrial({ binary, state, clone, run, recovered, audit, space }) {
  await space(run.stateBytesAfterRecovery * 2 + 256 * 1024 ** 2);
  const original = await inventory(state, clone, run.stateBytesAfterRecovery);
  const visible = recovered.visibleRows;
  const before = await measure(clone, run.storage, visible);
  assert.deepEqual(before.files, original);
  assert.equal(before.totalBytes, run.stateBytesAfterRecovery);
  assert.equal(before.rows.identities, recovered.identities);
  const operations = { startupOrphans: 0, orphanBytes: 0, archivePasses: 0, expiryPasses: 0, compactions: 0, rewrittenRows: 0,
    peakCandidateBytes: 0, peakRetiredInputBytes: 0, peakOverlappingSegmentBytes: 0 };

  async function settle(compact) {
    return session(binary, clone, async send => {
      const call = op => send({ op });
      assert.equal(await call("measurement_backend"), "native");
      let work = 0;
      async function guard() {
        assert(++work <= 8192, "Offline maintenance work budget exceeded");
        if (work % 32 === 0) await space(256 * 1024 ** 2);
      }
      async function retire() {
        while (await call("collect_retired")) await guard();
      }
      if (!compact) {
        assert.deepEqual(await call("storage_status"), run.storage);
        // A killed worker can leave synchronized but unpublished outputs.
        // Complete the startup directory scan before changing the segment set.
        // A zero return counts removals in a pass, not end of directory.
        const folder = join(clone, segmentPath);
        const names = await readdir(folder);
        for (let i = 0; i <= names.length; i += 32) {
          operations.startupOrphans += await call("collect_unreferenced");
          await guard();
        }
        operations.orphanBytes = before.files.segments - await treeBytes(folder);
        assert(operations.orphanBytes >= 0 && operations.orphanBytes <= before.inactiveSegmentBytes);
        while ((await call("flush")).rows) {
          operations.archivePasses++;
          await guard();
        }
        while ((await call("reclaim_expired")).expired_rows) {
          operations.expiryPasses++;
          await guard();
        }
        await retire();
      } else {
        // A singleton gains a calendar name without a rewrite. A consolidation
        // replaces all selected generations with one verified output.
        let prior = await call("storage_status");
        while (true) {
          await guard();
          const replacement = await call("compact");
          if (!replacement) break;
          if (!replacement.retired_segments) {
            assert.deepEqual(await call("storage_status"),prior);
            continue;
          }
          const overlap = await treeBytes(join(clone, segmentPath));
          const current = await call("storage_status");
          assert(replacement.retired_segments >= 2 && replacement.retired_segments <= 256);
          assert.equal(current.retired_segments, replacement.retired_segments);
          assert.equal(current.active_segments, prior.active_segments - replacement.retired_segments + 1);
          assert(overlap > prior.active_archive_bytes && overlap > current.active_archive_bytes);
          operations.compactions++;
          operations.rewrittenRows += replacement.rows;
          operations.peakCandidateBytes = Math.max(operations.peakCandidateBytes, overlap - prior.active_archive_bytes);
          operations.peakRetiredInputBytes = Math.max(operations.peakRetiredInputBytes, overlap - current.active_archive_bytes);
          operations.peakOverlappingSegmentBytes = Math.max(operations.peakOverlappingSegmentBytes, overlap);
          await retire();
          prior = current;
        }
      }
      const result = await call("storage_status");
      assert.equal(result.committed_sequence, run.storage.committed_sequence);
      assert.equal(result.archived_sequence, result.committed_sequence);
      assert.equal(result.retained_from_ns, run.storage.retained_from_ns);
      assert.equal(result.archived_rows, visible);
      assert.equal(result.journal_events, visible);
      assert.equal(result.retired_segments, 0);
      assert.equal(result.expired_identities + result.journal_events, recovered.identities);
      return result;
    });
  }

  const drained = await measure(clone, await settle(false), visible);
  assert.equal(drained.inactiveSegmentBytes, 0);
  const storage = await settle(true);
  const compacted = await measure(clone, storage, visible, true);
  assert.equal(compacted.inactiveSegmentBytes, 0);
  const verified = await audit(clone, { storage });
  assert.deepEqual(verified, { ...recovered, expiredIdentities: recovered.beforeCutoff });
  const witnessPolicy = run.config.witnessPolicy;
  if (witnessPolicy === "anchored") {
    for (const stage of [drained, compacted]) {
      assert.equal(stage.files.witness, storage.committed_sequence ? 104 : 48, "settled witness");
      assert.equal(stage.files.walData, 48, "settled WAL");
    }
  }
  return { before, drained, compacted, operations, verified, witnessPolicy, sqlite: process.versions.sqlite };
}
