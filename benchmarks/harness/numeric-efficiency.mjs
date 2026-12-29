// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Run the fixed native-engine workload in isolated temporary directories.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, statfsSync, writeFileSync } from "node:fs";
import { cpus, release, tmpdir, totalmem } from "node:os";
import { resolve } from "node:path";

const [binary, output, ...extra] = process.argv.slice(2);
assert(binary && output && !extra.length, "Supply the storage-efficiency executable and a fresh output filename");
const exe = resolve(binary);
const sha = () => createHash("sha256").update(readFileSync(exe)).digest("hex");
function command(app, args = []) {
  return execFileSync(app, args, { encoding: "utf8", windowsHide: true, maxBuffer: 16_000_000 }).trim();
}
function space() {
  const { bavail, bsize } = statfsSync(tmpdir());
  const available = bavail * bsize;
  assert(available > 8 * 1024 ** 3 + 512 * 1024 ** 2, "Insufficient reserve for temporary state");
  return available;
}

const freeBefore = space();
const binarySha256 = sha();
const revision = command("git", ["rev-parse", "HEAD"]);
const data = JSON.parse(command(exe));
assert.equal(binarySha256, sha());
assert.equal(command("git", ["rev-parse", "HEAD"]), revision);
const report = { ...data, revision, binarySha256, toolchain: command("rustc", ["-vV"]),
  host: { os: release(), cpu: cpus()[0].model, logical: cpus().length, memory: totalmem() },
  freeBefore, freeAfter: space() };
assert.deepEqual(report.trials.map(t => t.signal), ["constant", "slow", "periodic", "noisy", "random"]);
for (const t of report.trials) {
  assert.equal(t.verifiedRaw, report.rows);
  assert.equal(t.verifiedReceipts, report.rows);
  assert.equal(t.initial.walData, t.settled.walData);
  assert(t.settled.parquet > 0);
  console.log(t.signal, t.settled.parquet / report.rows, "archive B/row,", t.settled.total / report.rows, "total B/row");
}
writeFileSync(output, JSON.stringify(report, null, 2) + "\n", { flag: "wx" });
