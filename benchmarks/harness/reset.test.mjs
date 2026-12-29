// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";
import { retireIdle, sendBatch, inspectReceipts } from "./reset.mjs";

const batch = { events: ["a","b","a"].map(event_id => ({ event_id })) };
function reply(replayed) {
  return { status: 200, data: { receipts: batch.events.map(({ event_id }, i) => ({
    event_id, received_ns: "123", position: { sequence:"1", row:i % 2 }, replayed: replayed || i === 2,
  })) } };
}
const reset = () => Object.assign(new Error("lost"), {code:"ECONNRESET"});

test("a reset before or after a commit reuses the same batch and counts each identity once", async () => {
  for (const committed of [false,true]) {
    const attempts = [], retries = [];
    const result = await sendBatch(batch, async (input, ms) => {
      attempts.push(input);
      if (attempts.length === 2) assert(ms > 0 && ms <= 500);
      if (attempts.length === 1) throw reset();
      return reply(committed);
    }, performance.now()+500, e => retries.push(e.code));
    assert.deepEqual(retries, ["ECONNRESET"]);
    assert.equal(attempts.length, 2);
    assert(attempts.every(a => a === batch));
    const receipts = result.data.receipts;
    assert.deepEqual(inspectReceipts(batch, receipts, true),
      { sequence:"1", unique:2, duplicates:1, recovered:committed });
    receipts[1].replayed = !committed;
    assert.throws(() => inspectReceipts(batch, receipts, true));
    assert.throws(() => inspectReceipts(batch, reply(true).data.receipts, false));
  }
});

test("a second reset, timeout, late dispatch or refusal cannot manufacture an acknowledgement", async () => {
  for (const [code, budget, expected] of [["ECONNRESET",500,2],["ECONNRESET",-1,1],["deadline",500,1]]) {
    let calls = 0;
    await assert.rejects(sendBatch(batch, async () => { calls++; throw Object.assign(reset(),{code}); },
      performance.now()+budget, () => {}), {code});
    assert.equal(calls,expected);
  }
  assert.equal((await sendBatch(batch, async () => ({status:503}), performance.now()+500, assert.fail)).status,503);
});

test("rotate only old idle sockets before server connection expiry", () => {
  const calls = [];
  const sockets = [1,2,3].map(id => ({ destroy:() => calls.push(id) }));
  const births = new WeakMap(sockets.map((s,i) => [s,i*1000]));
  retireIdle({freeSockets:{tls:sockets.slice(1)}},births,51000);
  assert.deepEqual(calls,[2]);
});
