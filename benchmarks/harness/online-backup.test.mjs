// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";
import { reconcileCut, replayWitness } from "./online-backup.mjs";

test("online backup counts include only the acknowledged prefix up to the captured cut", () => {
  const seed = { committed_sequence: 4, journal_events: 9 };
  const writes = new Map([["6", 12], ["5", 10], ["7", 4]]);
  const online = { committed_sequence: "6", archived_sequence: "5", copied_bytes: "123" };
  const restore = { storage: { committed_sequence: 6, archived_sequence: 5, journal_events: 24,
    expired_identities: 7 }, copied_bytes: 123 };
  assert.equal(reconcileCut(seed, writes, online, restore, "5"), 31);
  assert.throws(() => reconcileCut(seed, writes, online, restore, "7"));
  assert.throws(() => reconcileCut(seed, new Map([["6", 22]]), online, restore, "5"));
  for (const patch of [{ committed_sequence: "7" }, { archived_sequence: "4" }, { copied_bytes: "122" }]) {
    assert.throws(() => reconcileCut(seed, writes, { ...online, ...patch }, restore, "5"));
  }
  restore.storage.expired_identities--;
  assert.throws(() => reconcileCut(seed, writes, online, restore, "5"));
});

test("rebenchmarking a restored cut accounts for the expired identities already in the seed", () => {
  const seed = { committed_sequence: 8, journal_events: 3, expired_identities: 22 };
  const writes = new Map([["9", 5]]);
  const online = { committed_sequence: "9", archived_sequence: "8", copied_bytes: "98" };
  const restored = { copied_bytes: 98, storage: { committed_sequence: 9, archived_sequence: 8,
    journal_events: 5, expired_identities: 25 } };
  assert.equal(reconcileCut(seed, writes, online, restored, "9"), 30);
});

test("a mixed-age restored witness rejects the whole batch before replaying the retained subset", async () => {
  const events = [1,2].map(n => ({event_time:{unix_nanos:String(n)}}));
  const receipts = [0,1].map(row => ({position:{sequence:"1",row},replayed:false}));
  let calls = 0;
  const replay = await replayWitness({events}, receipts, "2", async rows => {
    calls++;
    if (rows.length === 2) throw Object.assign(new Error(), {engineCode:"outside_retention"});
    assert.deepEqual(rows,[events[1]]);
    return [{position:{sequence:1,row:1},replayed:true}];
  });
  assert.equal(calls,2);
  assert.equal(replay.length,1);
  await assert.rejects(replayWitness({events},receipts,"2",async () => []));
});
