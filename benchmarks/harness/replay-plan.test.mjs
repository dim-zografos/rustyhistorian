// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";

import { historicalPlan, planReplay, witnessGroup } from "./replay-plan.mjs";

function profile() {
  return {
    activeBackend: "native", reopenedBackend: "native", safetyStop: null,
    config: { backend: "native", workload: "manufacturing", seconds: 5, historySpanSeconds: 0,
      warmupSeconds: 0, rate: 10, batch: 20, history: 3, tags: 5, retentionSeconds: 3,
      seed: 1, backfillSeconds: 1, backupAt: 3 },
    onlineBackup: { restoredBackend: "native", completed: true, committed_sequence: "2", identities: 22 },
    startedUtcMs: 1798320435200, storage: { committed_sequence: 4 }, seeded: { committed_sequence: 1 },
    recoveredIdentities: 51, uniqueDurable: 48, duplicatesReplayed: 2, transportAmbiguousUniqueRows: 0,
    scheduledRows: 50, transmittedRows: 50, unsentScheduledRows: 0, ingestFailures: {},
  };
}
const historyBaseNs = "1798320434000000000", liveBaseNs = "1798320435000000000";
const receipt = (slot, sequence) => ({ slot, sequence, receivedNs: "1798320436200000000" });
const trace = { version: 1, historyBaseNs, liveBaseNs,
  seed: [receipt(0, 1)], live: [receipt(2, 4), receipt(1, 2), receipt(0, 3)] };

test("replay uses acknowledged sequence order even when dispatch and completion order differ", () => {
  const plan = planReplay(profile(), structuredClone(trace));
  const prefix = [...plan.batches(2)];
  assert.equal(prefix.length, 2);
  assert.equal(prefix[0].events.length, 3);
  assert.equal(prefix[0].events[0].event_time.unix_nanos, "1798320430000000000");
  assert.equal(prefix[1].events[0].event_id, "live-20");
  assert.equal(prefix[1].events[0].event_time.unix_nanos, "1798320437000000000");
  assert.equal(prefix[1].events[17].event_id, "live-36");
  assert.deepEqual(prefix[1].witness, receipt(1, 2));
  assert.equal([...plan.batches(4)].at(-1).events.length, 10);
});

test("replay rejects missing or duplicated receipts, ambiguous writes and invalid clocks", () => {
  for (const change of [
    (r, t) => { t.live.pop(); },
    (r, t) => { t.live[0].slot = 0; },
    (r, t) => { t.live[1].sequence = 3; },
    (r, t) => { t.live[1].receivedNs = 1234; },
    (r, t) => { t.liveBaseNs = "1798320435000000001"; },
    r => { r.onlineBackup.identities--; },
    r => { r.recoveredIdentities--; },
    r => { r.transportAmbiguousUniqueRows++; },
    r => { r.reopenedBackend = "sqlite"; },
    r => { r.config.historySpanSeconds = 600; },
    r => { r.config.rate = 999999999; },
  ]) {
    const run = profile(), input = structuredClone(trace);
    change(run, input);
    assert.throws(() => planReplay(run, input), change.toString());
  }
});

test("a witnessed rejected slot leaves an explicit gap without erasing any committed work", () => {
  const run = profile();
  run.ingestFailures = { "503/busy": 1 };
  run.storage.committed_sequence = 3;
  run.recoveredIdentities = 32;
  run.uniqueDurable = 29;
  run.duplicatesReplayed = 1;
  const input = { ...trace, live: [receipt(1, 2), receipt(2, 3)] };
  assert.deepEqual([...planReplay(run, input).batches(3)].map(group => group.events[0].event_id),
    ["historical-0", "live-20", "live-40"]);
});

test("one reset with a complete witnessed commit prefix can be audited as a failed delivery", () => {
  const run = { ...profile(), transportAmbiguousUniqueRows: 19, ingestFailures: { ECONNRESET: 1 },
    storage: { committed_sequence: 3 }, recoveredIdentities: 32, uniqueDurable: 29, duplicatesReplayed: 1 };
  const input = { ...trace, live: [receipt(1, 2), receipt(2, 3)] };
  assert.equal(planReplay(run, input).omittedSlots, 1);
  for (const change of [{ recoveredIdentities: 51 }, { transportAmbiguousUniqueRows: 18 },
    { storage: { committed_sequence: 4 } }, { ingestFailures: { "503/busy": 1 } }]) {
    assert.throws(() => planReplay({ ...run, ...change }, input));
  }
});

test("older reports bind both clocks to known events and cannot supply an original receipt witness", async () => {
  const anchors = {
    "historical-0": { event: { event_id: "historical-0", event_time: { unix_nanos: "1798320430000000000" } } },
    "live-0": { event: { event_id: "live-0", event_time: { unix_nanos: "1798320434000000000" } } },
  };
  const lookup = id => anchors[id];
  const run = profile();
  const plan = await historicalPlan(run, lookup);
  assert.equal(plan.historyBaseNs, historyBaseNs);
  assert.equal(plan.liveBaseNs, liveBaseNs);
  assert.equal(plan.origin, "reconstructed");
  assert.equal([...plan.batches(2)][1].witness, undefined);
  assert.equal([...plan.batches(2)][1].events[1].event_time.unix_nanos, "1798320435100000000");
  await assert.rejects(historicalPlan(run, () => null));
  await assert.rejects(historicalPlan({ ...run, unsentScheduledRows: 20 }, lookup));
  await assert.rejects(historicalPlan({ ...run, ingestFailures: { "503/busy": 1 } }, lookup));
  anchors["live-0"].event.event_time.unix_nanos = "1798390434000000000";
  await assert.rejects(historicalPlan(run, lookup));
});

test("recorder copies only source clocks and receipt group identity, with exact nanoseconds", () => {
  const reply = (sequence, received_ns) => ({ position: { sequence, row: 0 }, received_ns, event_id: "ignored" });
  assert.deepEqual(witnessGroup(2, [reply("4", "1798320436200000000")]), receipt(2, 4));
  assert.deepEqual(witnessGroup(1, [reply(2, "1798320436200000000")]), receipt(1, 2));
  assert.throws(() => witnessGroup(2, [reply(4, 1798320436200000000)]));
  assert.throws(() => witnessGroup(2, [reply(4, "1798320436200000000"), reply(5, "1798320436200000000")]));
  assert.throws(() => witnessGroup(2, [reply(4, "1798320436200000000"), reply(4, "1798320436200000001")]));
});

test("without a trace, gaps need separate recovery evidence and exact agreement with failure counts", async () => {
  const anchors = {
    "historical-0": "1798320430000000000",
    "live-0": "1798320434000000000",
  };
  const lookup = id => ({ event: { event_id: id, event_time: { unix_nanos: anchors[id] } } });
  const run = profile();
  run.ingestFailures = { "503/busy": 1 };
  run.storage.committed_sequence = 3;
  run.recoveredIdentities = 32;
  run.uniqueDurable = 29;
  run.duplicatesReplayed = 1;
  const membership = async event => {
    assert.equal(event.event_time.precision, 3);
    return { "live-0": 2, "live-40": 3 }[event.event_id] ?? null;
  };
  const plan = await historicalPlan(run, lookup, membership);
  assert.equal(plan.origin, "reconstructed");
  assert.deepEqual([...plan.batches(3)].map(group => group.events[0].event_id),
    ["historical-0", "live-0", "live-40"]);
  assert.equal(plan.omittedSlots, 1);
  await assert.rejects(historicalPlan(run, lookup, async () => 2));
  await assert.rejects(historicalPlan({ ...run, ingestFailures: {} }, lookup, membership));
  await assert.rejects(historicalPlan({ ...run, receiptTraceSha256: "required" }, lookup, membership));
});

test("compact Raw lookups regenerate exact source events by actual commit and row", () => {
  const plan = planReplay(profile(), structuredClone(trace));
  for (const { events, witness } of plan.batches(4)) {
    events.forEach((event, row) => assert.deepEqual(plan.eventAt(witness.sequence, row), event));
  }
  for (const [sequence, row] of [[0, 0], [1, 3], [2, -1], [4, 10], [5, 0]]) {
    assert.throws(() => plan.eventAt(sequence, row));
  }
});

test("single-row regeneration preserves global collisions, backfills and batch boundaries", () => {
  const run = profile();
  Object.assign(run.config, { rate: 240, batch: 512 });
  Object.assign(run, { scheduledRows: 1200, transmittedRows: 1200, uniqueDurable: 1130,
    recoveredIdentities: 1133, duplicatesReplayed: 70 });
  run.onlineBackup.identities = 485;
  const plan = planReplay(run, trace);
  for (const { events, witness } of plan.batches(4)) {
    events.forEach((event, row) => assert.deepEqual(plan.eventAt(witness.sequence, row), event));
  }
});
