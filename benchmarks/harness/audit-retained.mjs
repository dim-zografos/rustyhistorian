// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { resultsRoot } from "./results-root.mjs";
// Offline only. Replay synthetic inputs exclusively in fresh disposable restores.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { mkdtempDisposable, readFile, realpath, stat, statfs, writeFile } from "node:fs/promises";
import { basename, dirname, join } from "node:path";
import { command, session } from "../sustained-lab.mjs";
import { industrial } from "../workloads/industrial.mjs";
import { profileBackup } from "./backup-profile.mjs";
import { CutAudit, localEvent } from "./audit-cut.mjs";
import { historicalPlan, planReplay } from "./replay-plan.mjs";

const [lab, executable, output, mode, ...extra] = process.argv.slice(2);
assert((!mode || mode === "--storage") && !extra.length);
assert.match(lab, /^mixed-(win32|linux)-[A-Za-z0-9]{6}$/);
assert(executable && output, "Expected stopped synthetic lab name, matching executable and new output path");
const binary = await realpath(executable);
const results = await realpath(resultsRoot());
const root = join(results, lab);
assert.equal(await realpath(root), root);
const packagePath = join(root, "backups", "backup-midrun");
const state = join(root, "state");
for (const path of [packagePath, state]) assert.equal(await realpath(path), path);

async function digest(path) {
  const sha = createHash("sha256");
  for await (const chunk of createReadStream(path)) sha.update(chunk);
  return sha.digest("hex");
}

const parse = text => JSON.parse(text, (_key, value, ctx) =>
  Number.isInteger(value) && !Number.isSafeInteger(value) ? ctx.source : value);
const reportPath = join(root, "results.json");
assert((await stat(reportPath)).size <= 128 * 1024 ** 2);
const run = parse(await readFile(reportPath, "utf8"));
assert.equal(run.binarySha256, await digest(binary));
assert.equal(run.activeBackend, "native");
assert.equal(run.reopenedBackend, "native");
assert.equal(run.onlineBackup?.restoredBackend, "native");
const { config, onlineBackup } = run;
const snapshotBytes = Number(onlineBackup.copied_bytes);
assert(Number.isSafeInteger(snapshotBytes) && snapshotBytes > 0);
assert(Number.isSafeInteger(run.stateBytesAfterRecovery) && run.stateBytesAfterRecovery > 0);
const prefix = Number(onlineBackup.committed_sequence);

async function space(extra = 0) {
  const { bavail, bsize } = await statfs(results);
  assert(bavail * bsize > 8 * 1024 ** 3 + extra, "Insufficient reserve for isolated audit");
}

let plan;
if (run.receiptTraceSha256) {
  const path = join(root, "receipt-trace.json");
  assert((await stat(path)).size <= 32 * 1024 ** 2);
  assert.equal(await digest(path), run.receiptTraceSha256);
  plan = planReplay(run, parse(await readFile(path, "utf8")));
}

// Membership reconstruction is restricted to an isolated restore of the
// stopped run. A missing expired identity must be rejected before insertion.
// Never submit a possibly missing observation at or above the cutoff here.
async function reconstruct(mid, final, storage) {
  return session(binary, mid, async read => session(binary, final, async probe => {
    for (const send of [read, probe]) assert.equal(await send({ op: "measurement_backend" }), "native");
    assert.deepEqual(await probe({ op: "storage_status" }), storage);
    const cutoff = BigInt(storage.retained_from_ns);
    const lookup = (send, event_id) => send({ op: "event", source: 1, epoch: 1, event_id });
    const recovered = await historicalPlan(run, id => lookup(read, id), async event => {
      if (BigInt(event.event_time.unix_nanos) >= cutoff) {
        const row = await lookup(probe, event.event_id);
        if (!row) return null;
        assert.equal(row.event.event_id, event.event_id);
        assert.equal(row.position.row, 0);
        return row.position.sequence;
      }
      try {
        const batch = { source: 1, epoch: 1, events: [localEvent(event)] };
        const [receipt] = await probe({ op: "ingest", batch });
        assert.equal(receipt.event_id, event.event_id);
        assert.equal(receipt.replayed, true);
        assert.equal(receipt.position.row, 0);
        return receipt.position.sequence;
      } catch (error) {
        if (error.engineCode === "outside_retention") return null;
        throw error;
      }
    });
    assert.deepEqual(await probe({ op: "storage_status" }), storage);
    return recovered;
  }));
}

const seedProbeSplits = [];
async function audit(copy, report) {
  return session(binary, copy, async send => {
    assert.equal(await send({ op: "measurement_backend" }), "native");
    const status = await send({ op: "storage_status" });
    assert.deepEqual(status, report.storage);
    const cut = new CutAudit(status, config.tags, plan.eventAt);
    let groups = 0;
    for (const { events, witness } of plan.batches(status.committed_sequence)) {
      if (++groups % 1024 === 0) await space();
      const submit = input => send({ op: "ingest", batch: { source: 1, epoch: 1, events: input.map(localEvent) } });
      const onSplit = groups <= Math.ceil(config.history / 1024) ? rows => {
        seedProbeSplits.push({ cut:status.committed_sequence, sequence:witness.sequence, rows });
      } : undefined;
      if (config.processV2) await cut.processBatch(events, witness, submit, onSplit);
      else cut.replay(events, await submit(events), witness);
    }
    const generator = industrial({ tags: config.tags, seed: config.seed, profile: config.workload });
    const tags = createHash("sha256");
    for (let tag = 1; tag <= config.tags; tag++) {
      const current = await send({ op: "tag", tag });
      assert.deepEqual(current.definition, { id: tag, kind: generator.kind(tag), source: 1 });
      assert.equal(current.revision, 1);
      assert.equal(current.retired, false);
      assert.deepEqual(current.metadata, { name: "tag-" + tag, description: null, engineering_unit: null });
      tags.update(JSON.stringify(current) + "\n");
      const range = { start_ns: JSON.rawJSON(String(status.retained_from_ns)), end_ns: null };
      const rows = await send({ op: "raw", tag, range, max_rows: 4096 });
      cut.raw(tag, rows);
      if (tag % 128 === 0) await space();
    }
    assert.deepEqual(await send({ op: "storage_status" }), status, "Replay changed storage");
    const counts = cut.finish();
    return { ...counts, tagSha256: tags.digest("hex"), prefixSha256: cut.receiptDigest(prefix) };
  });
}

await space(4 * run.stateBytesAfterRecovery + 2 * snapshotBytes + 256 * 1024 ** 2);
const temp = await mkdtempDisposable(join(results, "receipt-audit-"));
const job = temp.path;
async function checkJob() {
  assert.equal(await realpath(job), job);
  assert.equal(dirname(job), results);
  assert.match(basename(job), /^receipt-audit-[a-zA-Z0-9]{6}$/);
}
await checkJob();
try {
  const mid = join(job, "mid");
  const middle = parse(command(binary, ["restore", packagePath, mid]));
  assert.equal(middle.copied_bytes, snapshotBytes);
  assert.equal(middle.storage.committed_sequence, prefix);
  assert.equal(String(middle.storage.archived_sequence), onlineBackup.archived_sequence);

  await space(3 * run.stateBytesAfterRecovery);
  const finalPackage = join(job, "snapshot");
  const { report: stopped, elapsedMs, timings } = profileBackup(binary, ["backup", state, finalPackage]);
  assert(timings.backup_capture > 0 && timings.backup_copy > 0);
  assert.deepEqual(stopped.storage, run.storage);
  const final = join(job, "final");
  const restored = profileBackup(binary, ["restore", finalPackage, final]);
  assert.deepEqual(restored.report, stopped);
  plan ??= await reconstruct(mid, final, stopped.storage);
  const backup = await audit(mid, middle);
  assert.equal(backup.identities, onlineBackup.identities);
  console.log("Midpoint verified", backup.identities, "identities,", backup.visibleRows, "Raw rows");
  const recovered = await audit(final, stopped);
  assert.equal(recovered.identities, run.recoveredIdentities);
  assert.equal(recovered.retryAttempts, run.duplicatesReplayed);
  assert.equal(recovered.prefixSha256, backup.prefixSha256, "Receipt history changed across cuts");
  assert.equal(recovered.tagSha256, backup.tagSha256);
  const evidence = { lab, stoppedBackup: { elapsedMs, timings, copiedBytes: stopped.copied_bytes,
      restoreMs: restored.elapsedMs }, backend: "native", binarySha256: run.binarySha256, node: process.version,
    auditRevision: command("git", ["rev-parse", "HEAD"]), originalResultsSha256: await digest(reportPath),
    backupManifestSha256: await digest(join(packagePath, "manifest.json")),
    origin: plan.origin, omittedSlots: plan.omittedSlots, historyBaseNs: plan.historyBaseNs, liveBaseNs: plan.liveBaseNs,
    receiptTraceSha256: run.receiptTraceSha256 ?? null, seedProbeSplits, backup, recovered };
  if (mode === "--storage") {
    const { storageTrial } = await import("./storage-cut.mjs");
    evidence.storageTrial = await storageTrial({ binary, state, clone: join(job, "storage-copy"),
      run, recovered, audit, space });
    evidence.backupManifestBytes = (await stat(join(packagePath, "manifest.json"))).size;
    console.log("Verified compaction and reclamation", evidence.storageTrial.operations);
  }
  await writeFile(output, JSON.stringify(evidence, null, 2) + "\n", { flag: "wx" });
  console.log("Final verified", recovered.identities, "identities,", recovered.visibleRows, "Raw rows");
} finally {
  await checkJob();
  await temp.remove();
}
