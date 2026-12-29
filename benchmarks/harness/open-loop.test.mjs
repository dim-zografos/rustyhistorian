// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { performance } from "node:perf_hooks";
import { setTimeout as sleep } from "node:timers/promises";
import { test } from "node:test";

import { openLoop } from "./open-loop.mjs";
import { fixture } from "../workloads/fixture.mjs";

test("open-loop saturation accounts for slots and bounds the pending queue", async () => {
  const start = performance.now() + 10;
  const observed = [];
  const result = await openLoop({
    start, end: start + 40, slots: 80, interval: 0.5, capacity: 2, parallel: 1,
    signal: new AbortController().signal,
  }, async slot => {
    observed.push(slot);
    await sleep(60);
  });
  assert(result.highWater <= 2);
  assert(result.overflowSlots + result.unofferedSlots > 0);
  assert.equal(result.cancelledQueuedSlots, 0);
  assert.equal(result.enqueuedSlots, observed.length);
  assert.equal(observed.length + result.overflowSlots + result.unofferedSlots, 80);
  assert.deepEqual(observed, [...new Set(observed)].sort((first, second) => first - second));
});

test("the portable fixture reproduces independent event identities and retry content", () => {
  const configuration = { tags: 5, seed: 1701, workload: "water", startEpochMs: 1_767_225_600_000,
    rate: 100, seconds: 2, batch: 32, backfillSeconds: 30, namespace: "FH_SYNTH_TEST" };
  const first = fixture(configuration);
  const rows = [...first.events()];
  assert.deepEqual(rows, [...fixture(configuration).events()]);
  assert.equal(rows.length, first.total);
  assert.equal(rows.filter(row => row.retry).length, first.duplicateAttempts);
  assert.equal(new Set(rows.map(row => row.observation.event_id)).size, first.total - first.duplicateAttempts);
  for (const [index, row] of rows.entries()) {
    if (row.retry) assert.deepEqual(row.observation, rows[index - 1].observation);
    assert.equal(BigInt(row.observation.event_time.unix_nanos) % 1_000_000n, 0n);
    assert.equal(row.observation.event_time.precision, 3);
  }
});

test("queue snapshots distinguish buffered slots, active submissions and overflow without draining work", async () => {
  let snapshot;
  const samples = [];
  const start = performance.now() - 10;
  const result = await openLoop({
    start, end: start + 5000, slots: 6, interval: 1, capacity: 3, parallel: 1,
    signal: new AbortController().signal, onReady: read => { snapshot = read; },
  }, async () => { samples.push(snapshot()); });
  assert.equal(result.overflowSlots, 3);
  assert.equal(result.firstOverflow.slot, 3);
  assert.equal(result.lastOverflow.slot, 5);
  assert.equal(result.firstOverflow.scheduledMs, 3);
  assert.equal(result.lastOverflow.scheduledMs, 5);
  assert(result.firstOverflow.observedMs >= result.firstOverflow.scheduledMs);
  assert.equal(result.firstOverflow.observedMs, result.lastOverflow.observedMs);
  assert.deepEqual(samples.map(s => s.queuedSlots), [2, 1, 0]);
  assert(samples.every(s => s.inFlight === 1 && s.overflowSlots === 3));
  assert.deepEqual(snapshot(), { queuedSlots: 0, inFlight: 0, overflowSlots: 3 });
});
