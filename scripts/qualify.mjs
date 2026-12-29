// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Run from the repository root with Node 26. Every lab and evidence file must be fresh.
import { spawnSync } from "node:child_process";
import assert from "node:assert/strict";
import { readFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, join } from "node:path";
import { resultsRoot } from "../benchmarks/harness/results-root.mjs";
import { verifyTrial } from "../benchmarks/harness/verify-trial.mjs";

const [binary, stage, label, openssl = "openssl", ...extra] = process.argv.slice(2);
assert(binary && !extra.length && /^[a-z0-9-]{1,48}$/.test(label ?? ""));
const windows = { screen:90, mixed:900, half:1800, hour:3600, operations:5400, soak:5400 };
assert(Object.hasOwn(windows, stage), "Expected screen, mixed, half, hour, operations or soak");
const seconds = windows[stage];
const output = join(resultsRoot(), label);
mkdirSync(resultsRoot(), { recursive:true });
mkdirSync(output);
function run(script, ...args) {
  const result = spawnSync(process.execPath, ["benchmarks/harness/" + script + ".mjs", ...args],
    { stdio:"inherit", windowsHide:true });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, script + " failed");
}
const read = file => JSON.parse(readFileSync(file, "utf8"));
let failed = false;
const operational = stage === "operations";
const tiers = operational ? [[3200,3000]] : seconds > 900 ? [[32000,30000]]
  : [[10800,10000],[21400,20000],[32000,30000]];
for (const [rate,target] of tiers) {
  const path = join(output, target + ".json"), audit = join(output, target + "-audit.json");
  assert(!existsSync(path) && !existsSync(audit));
  run("native-matrix", "--binary", resolve(binary), "--openssl", openssl, "--output", path,
    "--rates", rate, "--target-rate", target, "--tags", "1000", "--history", "8192",
    "--batch", operational ? "256" : "1024", "--pending-batches", "32", "--group-window-ms", "2", "--seconds", seconds, "--backup-at", seconds/2,
    "--telemetry-ms", "4000", "--retention-seconds", operational ? "120" : "15", "--archive-ms", "500");
  const [trial] = read(path).runs;
  assert(trial.config.scheduledLatency && trial.scheduler.capacity === 32);
  const delivery = trial.uniqueDurablePerSecond >= target && trial.uniqueDurable + trial.duplicatesReplayed === rate*seconds
    && !trial.drainSubmittedRows && !trial.transportAmbiguousUniqueRows && trial.onlineBackup?.completed
    && !Object.keys(trial.queryFailures).length && !Object.keys(trial.ingestFailures).length;
  if (stage === "screen") {
    console.log("Diagnostic only", target, "delivery", delivery);
    failed ||= !delivery;
    continue;
  }
  run("audit-retained", trial.lab, resolve(binary), audit, "--storage");
  const check = verifyTrial(trial,read(audit),target);
  console.log(check);
  assert(delivery && !check.failures.length, "Qualification failed");
}
if (failed) process.exitCode = 1;
