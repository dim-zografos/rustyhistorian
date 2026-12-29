// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";

// The service drains HTTP/1 connections after 60s. Never close an active
// request. A queued socket can still race a drain, so handle lost replies too.
export function retireIdle(agent, births, now) {
  let retired = 0;
  for (const pool of Object.values(agent.freeSockets)) {
    for (const socket of [...pool]) {
      if (!socket.destroyed && now - births.get(socket) >= 50000) {
        socket.destroy();
        retired++;
      }
    }
  }
  return retired;
}

// Only the immutable synthetic ORIGINAL batch is eligible. No retry loop,
// deadline extension, guard refresh or resubmission of an HTTP rejection.
export async function sendBatch(batch, post, until, onRetry) {
  try {
    return await post(batch, undefined);
  } catch (error) {
    const remaining = Math.floor(until - performance.now());
    if (remaining <= 0 || !["ECONNRESET", "EPIPE", "ERR_STREAM_PREMATURE_CLOSE"].includes(error.code)) throw error;
    onRetry(error);
    return post(batch, remaining);
  }
}

export function inspectReceipts(batch, receipts, retried) {
  assert.equal(receipts.length, batch.events.length);
  const prior = new Map();
  const sequence = receipts[0].position.sequence;
  const recovered = receipts[0].replayed;
  assert.equal(typeof recovered, "boolean");
  assert(!recovered || retried, "Unexpected replay on first transmission");
  for (const [row, receipt] of receipts.entries()) {
    assert.equal(receipt.event_id, batch.events[row].event_id);
    const original = prior.get(receipt.event_id);
    if (original) {
      assert.deepEqual(receipt, { ...original, replayed: true });
    } else {
      assert.equal(receipt.replayed, recovered, "Partial replay of atomic batch");
      assert.equal(receipt.position.sequence, sequence);
      assert.equal(receipt.received_ns, receipts[0].received_ns);
      assert.equal(receipt.position.row, row);
      prior.set(receipt.event_id, receipt);
    }
  }
  return { sequence, unique: prior.size, duplicates: receipts.length - prior.size, recovered };
}
