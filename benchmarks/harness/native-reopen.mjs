// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Paired warm-process timing on ONE stopped synthetic matrix store.
// Both executables must understand exactly the same state format.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { performance } from "node:perf_hooks";

const [lab, control, candidate, output] = process.argv.slice(2);
assert.match(lab, /^mixed-(win32|linux)-[A-Za-z0-9]{6}$/);
assert(control && candidate && output, "Supply lab, control binary, candidate binary and new result path");
const directory = join("benchmarks", "results", lab);
const run = JSON.parse(await readFile(join(directory, "results.json"), "utf8"));
assert.equal(run.config.backend, "native");
assert.equal(run.activeBackend, "native");
assert.equal(run.reopenedBackend, "native");
const binaries = { control, candidate };
const sha256 = {};
for (const [label, binary] of Object.entries(binaries)) {
  sha256[label] = createHash("sha256").update(await readFile(binary)).digest("hex");
}
assert.notEqual(sha256.control, sha256.candidate);
const trials = [];
let status;
const order = ["control", "candidate", "candidate", "control"];
for (const label of [...order, ...order.toReversed()]) {
  const started = performance.now();
  const stdout = execFileSync(binaries[label], ["run", join(directory, "state")], {
    input: '{"op":"measurement_backend"}\n{"op":"storage_status"}\n', windowsHide: true, encoding: "utf8", timeout: 60000,
  });
  const elapsedMs = performance.now() - started;
  const responses = stdout.trim().split(/\r?\n/).map(line => JSON.parse(line, (_key, value, context) =>
    Number.isInteger(value) && !Number.isSafeInteger(value) ? context.source : value));
  assert.equal(responses.length, 3);
  assert.equal(responses[0].status, "ready");
  assert.equal(responses[1].status, "ok");
  const backend = responses[1].data;
  assert.equal(backend, "native");
  assert.equal(responses[2].status, "ok");
  const next = responses[2].data;
  assert.equal(next.journal_events + next.expired_identities, run.recoveredIdentities);
  assert.equal(next.archived_rows, run.storage.archived_rows);
  assert.equal(next.retained_from_ns, run.storage.retained_from_ns);
  status ??= next;
  assert.deepEqual(next, status);
  trials.push({ label, backend, elapsedMs });
  console.log(label, elapsedMs.toFixed(1), "ms");
}
await writeFile(output, JSON.stringify({
  lab, sha256, node: process.version, platform: process.platform, status, trials,
}, null, 2) + "\n", { flag: "wx" });
