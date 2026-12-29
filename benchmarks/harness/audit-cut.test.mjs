// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";

import { CutAudit } from "./audit-cut.mjs";

const now = "1798320434816000000";
const received = "1798320435000000000";

function event(id, time = now) {
  return { tag: "1", event_id: id, event_time: { unix_nanos: time, precision: 3, offset_minutes: null },
    quality: { class: "uncertain", original: { scheme: "synthetic-vtq", code: 64, mapping_revision: 1 } },
    value: { type: "signed", value: "-17" } };
}

const events = [event("a"), event("a"), event("c"), event("late", "1798320434815000000")];
const receipts = ["a","a","c","late"].map((id, i) => ({
  event_id: id, position: { sequence: 1, row: i === 1 ? 0 : i }, received_ns: received, replayed: true,
}));

function raw() {
  return [0, 2].map(i => {
    const row = structuredClone(events[i]);
    row.tag = 1;
    row.value.value = -17;
    return { source: 1, epoch: 1, metadata_revision: 1, event: row, received_ns: received,
      position: { sequence: 1, row: i } };
  });
}

function audit(eventAt = (_sequence, row) => events[row]) {
  return new CutAudit({ committed_sequence: 1, retained_from_ns: now, journal_events: 2, expired_identities: 1 }, 1, eventAt);
}

test("one cut reconciles original row positions, expired replay and equal-time VTQ at the cutoff", () => {
  const cut = audit();
  cut.replay(events, receipts);
  cut.raw(1, raw());
  const proof = cut.finish();
  assert.equal(proof.identities, 3);
  assert.equal(proof.retryAttempts, 1);
  assert.equal(proof.visibleRows, 2);
  assert.equal(proof.beforeCutoff, 1);
  assert.equal(proof.coincidentRows, 1);
});

test("replay rejects new receipts, duplicate drift, and a mismatch with the original client witness", () => {
  for (const change of [
    rows => { rows[2].replayed = false; },
    rows => { rows[1].position.row = 1; },
    rows => { rows[3].position.sequence = 2; },
    rows => { rows[3].received_ns = "1798320435000000001"; },
    rows => { rows.forEach(row => { row.received_ns = "1798320435000000001"; }); },
  ]) {
    const rows = structuredClone(receipts);
    change(rows);
    assert.throws(() => audit().replay(events, rows, { sequence: 1, receivedNs: received }), change.toString());
  }
});

test("Raw audit detects missing, invented, reordered, shifted and bad-quality rows independently", () => {
  for (const change of [
    rows => { rows.pop(); },
    rows => { rows.push(rows[1]); },
    rows => { rows.reverse(); },
    rows => { rows[0].event.event_time.unix_nanos = "1798320434816000001"; },
    rows => { rows[1].event.quality.original.code = 0; },
    rows => { rows[0].event.value.value = 17; },
    rows => { rows[0].metadata_revision++; },
    rows => { rows[1].position.row = 0; },
  ]) {
    const cut = audit();
    cut.replay(events, receipts);
    const rows = raw();
    change(rows);
    assert.throws(() => cut.raw(1, rows), change.toString());
  }
  assert.throws(() => audit().finish());
});

test("the compact audit rehydrates every retained position and verifies exact VTQ", () => {
  const positions = [];
  const cut = audit((sequence, row) => {
    positions.push([sequence, row]);
    return events[row];
  });
  cut.replay(events, receipts);
  cut.raw(1, raw());
  assert.deepEqual(positions, [[1, 0], [1, 2]]);
  assert.equal(cut.finish().visibleRows, 2);
  const mismatch = audit();
  mismatch.replay(events, receipts);
  const actual = raw();
  actual[0].event.quality.original.code++;
  assert.throws(() => mismatch.raw(1, actual), /VTQ/);
});

test("v2 requires retained replay, witnessed expired inputs and exact stale rejection", async () => {
  const cut = audit();
  const witness = { sequence: 1, receivedNs: received };
  const submit = async batch => {
    if (batch.includes(events[3])) throw Object.assign(new Error("expired"), { engineCode: "outside_retention" });
    return receipts.slice(0, 3);
  };
  await cut.processBatch(events, witness, submit);
  assert.throws(() => cut.raw(1, raw()), /VTQ/);
  cut.raw(1, raw().map(row => ({ ...row, operation: "process" })));
  assert.equal(cut.finish().beforeCutoff, 1);
  await assert.rejects(audit().processBatch(events, witness, async () => receipts));
  await assert.rejects(audit().processBatch(events, witness, async batch => {
    const rows = await submit(batch);
    return rows.slice(1);
  }));
});

test("only a partially expired historical seed can split a file-budget rejection during audit", async () => {
  const witness = { sequence: 1, receivedNs: received };
  const error = Object.assign(new Error("capacity"), {
    engineCode: "capacity", engineMessage: "capacity exceeded: historical identity lookup exceeds file budget"
  });
  const calls = [], splits = [];
  const submit = async batch => {
    calls.push(batch.length);
    if (batch.includes(events[3])) throw Object.assign(new Error("expired"), { engineCode: "outside_retention" });
    if (batch.length > 2) throw error;
    return batch.map(e => receipts[events.indexOf(e)]);
  };
  const cut = audit();
  await cut.processBatch(events, witness, submit, n => splits.push(n));
  assert.deepEqual(calls, [4, 3, 1, 2]);
  assert.deepEqual(splits, [3]);
  cut.raw(1, raw().map(row => ({ ...row, operation: "process" })));
  assert.equal(cut.finish().visibleRows, 2);
  await assert.rejects(audit().processBatch(events, witness, submit), e => e === error);
  await assert.rejects(audit().processBatch(events.slice(0,3), witness, submit, assert.fail), e => e === error);
  const mismatch = async batch => (await submit(batch)).reverse();
  await assert.rejects(audit().processBatch(events, witness, mismatch, () => {}), assert.AssertionError);
  const wrong = Object.assign(new Error("other"), { engineCode:"capacity", engineMessage:"different limit" });
  await assert.rejects(audit().processBatch(events, witness, async batch => {
    if (batch.length < 4) throw wrong;
    return submit(batch);
  }, assert.fail), e => e === wrong);
});
