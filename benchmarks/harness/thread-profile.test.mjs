// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";
import { readLinuxThread, threadProfile } from "./thread-profile.mjs";

test("Linux task parsing retains user and kernel CPU, lifetime and switch counters", () => {
  const stat = "12 (a ) worker) S 1 2 3 4 5 6 7 8 9 10 150 25 0 0 0 0 0 0 400 0";
  const switches = "voluntary_ctxt_switches:\t211\nnonvoluntary_ctxt_switches:\t13\n";
  assert.deepEqual(readLinuxThread(stat, switches, 100),
    { id: "12/400", cpuSeconds: 1.75, voluntary: 211, involuntary: 13 });
  assert.throws(() => readLinuxThread("12 () S", switches, 100));
});

test("profile sums only adjacent samples of a single thread lifetime and flags partial coverage", () => {
  const a = (cpuSeconds, n) => ({ id: "3/42", cpuSeconds, voluntary: n, involuntary: 4 });
  const b = cpuSeconds => ({ id: "3/75", cpuSeconds });
  const records = [
    { threads: [a(1, 21)] }, { threads: [a(3, 25)] }, {},
    { threads: [a(7, 45)] }, { threads: [b(11)] }, { threads: [b(12)] },
  ];
  const stats = threadProfile(records);
  assert.equal(stats.coveredSamples, 5);
  assert.equal(stats.observedCpuSeconds, 3);
  assert.deepEqual(stats.busiest, [
    { id: "3/42", cpuSeconds: 2, intervals: 1, voluntary: 4, involuntary: 0 },
    { id: "3/75", cpuSeconds: 1, intervals: 1, voluntary: null, involuntary: null },
  ]);
  assert.equal(threadProfile([]).observedCpuSeconds, null);
  assert.equal(threadProfile([{ threads: [a(3, 2)] },{ threads: [a(1, 1)] }]).observedCpuSeconds, null);
});
