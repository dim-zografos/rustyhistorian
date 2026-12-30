// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Opt-in real retained volume. Only uses a fresh child of the specified lab root.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { mkdtempDisposable, realpath, statfs, stat } from "node:fs/promises";
import { cpus, totalmem, release } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { resourceSampler, session, treeBytes } from "./sustained-lab.mjs";

const [exe, base, ...extra] = process.argv.slice(2);
assert(exe && base && !extra.length, "Supply the trusted executable and a private lab parent");
process.umask(0o077);
const binary = await realpath(exe), parent = await realpath(base);
const MiB = 1024 ** 2, GiB = 1024 * MiB;
const stop = new AbortController();
const options = { signal: stop.signal, timeoutMs: 600_000 };
const report = {
  schema: 1, fixture: "daily-text", started: new Date().toISOString(),
  host: { platform: process.platform, os: release(), cpu: cpus()[0].model.trim(),
    logicalCpus: cpus().length, ram: totalmem(), node: process.version },
  generator: "xorshift32 LE base64", seed: 1701, textBytes: 16_384, batch: 240,
  retention: "disabled", backend: "native", clock: "single local wall ms including control protocol",
  ms: {}, bytes: {}, samples: 0,
};
async function guard(extra = 320 * MiB) {
  stop.signal.throwIfAborted();
  const v = await statfs(parent), free = v.bavail * v.bsize;
  report.bytes.minimumFree = Math.min(free, report.bytes.minimumFree ?? free);
  report.samples++;
  assert(free >= 8 * GiB + extra, "Insufficient room above the 8 GiB reserve");
  return free;
}
async function digest(file) {
  const sha = createHash("sha256");
  for await (const chunk of createReadStream(file, { signal: stop.signal })) sha.update(chunk);
  return sha.digest("hex");
}
async function time(name, task) {
  const start = performance.now(), result = await task();
  report.ms[name] = Math.round((performance.now() - start) * 100) / 100;
  return result;
}
const command = async (...args) => (await promisify(execFile)(binary, args,
  { signal: stop.signal, timeout: options.timeoutMs, windowsHide: true })).stdout.trim();

report.bytes.initialFree = await guard(4 * GiB);
report.binarySha256 = await digest(binary);
report.version = await command("--version");
await using lab = await mkdtempDisposable(join(parent, "daily-text-"));
const state = join(lab.path, "state"), backup = join(lab.path, "backup"), restored = join(lab.path, "restored");
const path = store => join(store, "archive", "1970", "01", "1970-01-01-text.parquet");
const batch = events => ({ op: "ingest", batch: { source: 1, epoch: 1, events } });
let seed = report.seed;
const scratch = Buffer.alloc(report.textBytes / 4 * 3);
function event(ns) {
  for (let i = 0; i < scratch.length; i += 4) {
    seed ^= seed << 13;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    scratch.writeUInt32LE(seed >>> 0, i);
  }
  return { tag: 1, event_id: "text-" + ns,
    event_time: { unix_nanos: ns, precision: 9, offset_minutes: 0 },
    quality: { class: "good", original: { scheme: "fixture", code: 192, mapping_revision: 1 } },
    value: { type: "text", value: scratch.toString("base64") } };
}
const status = send => send({ op: "storage_status" });
async function point(send, reading) {
  const ns = reading.event_time.unix_nanos;
  const rows = await send({ op: "raw", tag: 1, range: { start_ns: ns, end_ns: ns + 1 }, max_rows: 1 });
  assert.equal(rows.length, 1);
  assert.deepEqual(rows[0].event, reading);
}
let n = 0, first, last;
const late = event(1);
async function consolidate(send, count, label) {
  const before = await status(send);
  await guard(before.active_archive_bytes + 512 * MiB);
  const merged = await time(label, () => send({ op: "compact" }));
  assert.equal(merged.rows, count);
  assert.equal(merged.retired_segments, before.active_segments);
  report.bytes[label + "Overlap"] = await treeBytes(join(state, "catalogue", "segments"));
  const bytes = (await stat(path(state))).size;
  assert(bytes > GiB);
  report.bytes[label] = bytes;
  while (await send({ op: "collect_retired" })) await guard();
  const after = await status(send);
  assert.equal(after.active_segments, 1);
  assert.equal(after.retired_segments, 0);
  assert.equal(after.archived_rows, count);
  assert.equal(after.active_archive_bytes, bytes);
}
async function check(store, label) {
  const begin = performance.now();
  await session(binary, store, async send => {
    report.ms[label + "Open"] = Math.round((performance.now() - begin) * 100) / 100;
    assert.equal(await send({ op: "measurement_backend" }), "native");
    const before = await status(send);
    assert.equal(before.active_segments, 1);
    assert.equal(before.archived_rows, n + 1);
    assert.equal(before.expired_identities, 0);
    assert.equal(before.active_archive_bytes, report.bytes.replacement);
    await point(send, first);
    await point(send, late);
    await time(label + "Last", () => point(send, last));
    const retry = await time(label + "Retry", () => send(batch([first, late, last])));
    assert.equal(retry.length, 3);
    assert(retry.every(r => r.replayed));
    assert.deepEqual(await status(send), before);
  }, options);
}
const watchdog = setInterval(() => guard().catch(error => stop.abort(error)), 250);
try {
  await command("init", state);
  await session(binary, state, async (send, pid) => {
    assert.equal(await send({ op: "measurement_backend" }), "native");
    await send({ op: "register_source", source: 1, epoch: 1 });
    await send({ op: "create_tag", tag: { id: 1, source: 1, kind: "text" }, metadata: { name: "Synthetic payload" } });
    const finish = resourceSampler(pid);
    try {
      await time("checkpoints", async () => {
        for (;;) {
          await guard(512 * MiB);
          for (let i = 0; i < 2; i++) {
            const rows = Array.from({ length: report.batch }, () => event(2 * n++));
            first ??= rows[0];
            last = rows.at(-1);
            const receipts = await send(batch(rows));
            assert.equal(receipts.length, rows.length);
            assert(receipts.every(r => !r.replayed));
          }
          assert.equal((await send({ op: "flush" })).rows, report.batch * 2);
          const s = await status(send);
          assert(s.active_segments < 250);
          if (s.active_archive_bytes > GiB + 24 * MiB) {
            report.bytes.inputs = s.active_archive_bytes;
            report.checkpoints = s.active_segments;
            return;
          }
        }
      });
      await consolidate(send, n, "initial");
      await time("lastPoint", () => point(send, last));
      assert.equal((await send(batch([late])))[0].replayed, false);
      await point(send, late);
      await send({ op: "flush" });
      await consolidate(send, n + 1, "replacement");
      await point(send, late);
    } finally {
      const samples = await finish();
      report.writerSamples = samples.length;
      report.peakWorkingSet = samples.length ? Math.max(...samples.map(s => s.peak_rss_bytes ?? s.rss_bytes)) : null;
    }
  }, options);
  report.rows = n + 1;
  await check(state, "restart");
  report.bytes.store = await treeBytes(state);
  await guard(2 * report.bytes.store + 512 * MiB);
  const saved = await time("backup", () => command("backup", state, backup));
  report.bytes.backup = await treeBytes(backup);
  await guard(report.bytes.backup + 512 * MiB);
  const restoredReport = await time("restore", () => command("restore", backup, restored));
  assert.deepEqual(JSON.parse(restoredReport), JSON.parse(saved));
  await check(restored, "restored");
  report.archiveSha256 = await digest(path(state));
  assert.equal(await digest(path(restored)), report.archiveSha256);
  report.bytes.finalFreeBeforeCleanup = await guard();
} finally {
  clearInterval(watchdog);
}
stop.signal.throwIfAborted();
console.log(JSON.stringify(report, null, 2));
