// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Reproduce capture latency from a stopped, synthetic online-backup fixture.
// Only fresh restores are opened. Preserve the original backup and timed state.
import assert from "node:assert/strict";
import { profileBackup } from "./backup-profile.mjs";
import { createHash } from "node:crypto";
import { mkdtemp, readFile, statfs, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { session } from "../sustained-lab.mjs";

const [lab, executable, output] = process.argv.slice(2);
assert.match(lab, /^mixed-(win32|linux)-[A-Za-z0-9]{6}$/);
assert(executable && output);
const binary = resolve(executable);
const directory = join("benchmarks", "results", lab);
const run = JSON.parse(await readFile(join(directory, "results.json"), "utf8"));
assert.equal(run.activeBackend, "native");
assert.equal(run.reopenedBackend, "native");
assert.equal(run.onlineBackup?.restoredBackend, "native");
const source = join(directory, "backups", "backup-midrun");
const original = Number(run.onlineBackup.copied_bytes);
assert(Number.isSafeInteger(original) && original > 0);
const { bavail, bsize } = await statfs(directory);
assert(bavail * bsize > 8 * 1024 ** 3 + original * 5 + 256 * 1024 ** 2, "Insufficient reserve for backup trial");
const trial = await mkdtemp(join("benchmarks", "results", "capture-"));
const state = join(trial, "state"), backup = join(trial, "backup"), restored = join(trial, "restored");
const digest = async path => createHash("sha256").update(await readFile(path)).digest("hex");


const input = profileBackup(binary, ["restore", source, state]);
assert.equal(input.report.copied_bytes, original);
const backend = root => session(binary, root, send => send({ op: "measurement_backend" }));
assert.equal(await backend(state), "native");
const measured = profileBackup(binary, ["backup", state, backup]);
assert(measured.timings.backup_capture > 0 && measured.timings.backup_copy > 0);
assert.deepEqual(measured.report.storage, input.report.storage);
const replay = profileBackup(binary, ["restore", backup, restored]);
assert.deepEqual(replay.report, measured.report);
assert.equal(await backend(restored), "native");
const evidence = { lab, backend: "native", host: run.host, node: process.version,
  inputManifestSha256: await digest(join(source, "manifest.json")), binarySha256: await digest(binary),
  restoreMs: replay.elapsedMs, ...measured };
await writeFile(output, JSON.stringify(evidence, null, 2) + "\n", { flag: "wx" });
console.log(evidence.binarySha256.slice(0, 8), measured.timings, replay.elapsedMs);
