// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";

// Profile only the local CLI operation after timed service traffic has stopped.
export function profileBackup(binary, args) {
  const started = performance.now();
  const result = spawnSync(binary, args, { windowsHide: true, encoding: "utf8", timeout: 120000,
    env: { ...process.env, RUSTYHISTORIAN_PROFILE: "1" } });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, result.stderr);
  const elapsedMs = performance.now() - started;
  const timings = {};
  for (const line of result.stderr.split(/\r?\n/)) {
    const [category, stage, ns] = line.split("\t");
    if (category === "rustyhistorian-profile" && stage?.startsWith("backup_")) {
      timings[stage] = (timings[stage] ?? 0) + Number(ns) / 1e6;
    }
  }
  const report = JSON.parse(result.stdout, (_, v, ctx) =>
    Number.isInteger(v) && !Number.isSafeInteger(v) ? ctx.source : v);
  return { elapsedMs, timings, report };
}
