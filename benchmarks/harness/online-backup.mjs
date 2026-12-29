// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { join } from "node:path";
import { command, session } from "../sustained-lab.mjs";

export function reconcileCut(seed, writes, online, restored, witness) {
  const { storage } = restored;
  const cut = storage.committed_sequence;
  assert.equal(String(cut), online.committed_sequence);
  assert.equal(String(storage.archived_sequence), online.archived_sequence);
  assert.equal(String(restored.copied_bytes), online.copied_bytes);
  assert(writes.has(witness) && BigInt(witness) <= BigInt(cut), "Pre-request witness missing from backup");
  const count = cut - seed.committed_sequence;
  assert(Number.isSafeInteger(count) && count > 0 && count <= writes.size, "Unaccounted commits in backup");
  let identities = seed.journal_events + (seed.expired_identities ?? 0);
  for (let i = 1; i <= count; i++) {
    const rows = writes.get(String(seed.committed_sequence + i));
    assert(Number.isSafeInteger(rows) && rows > 0, "Missing receipt group before backup cut");
    identities += rows;
  }
  assert.equal(storage.journal_events + storage.expired_identities, identities);
  return identities;
}

export async function replayWitness(batch, receipts, retainedFrom, submit) {
  assert.equal(receipts.length, batch.events.length);
  const retained = event => BigInt(event.event_time.unix_nanos) >= BigInt(retainedFrom);
  const events = batch.events.filter(retained);
  if (events.length < batch.events.length) {
    await assert.rejects(submit(batch.events), { engineCode: "outside_retention" });
  }
  assert(events.length, "Backup needs a retained witness");
  const replay = await submit(events);
  const expected = receipts.filter((_, i) => retained(batch.events[i]));
  assert.deepEqual(replay, expected.map(r => ({ ...r, replayed: true,
    position: { ...r.position, sequence: Number(r.position.sequence) } })));
  return replay;
}

export async function verifyBackup(binary, lab, seed, load, localEvent) {
  const { online, witness, writes } = load.backup;
  if (!online.completed) return online;
  const root = join(lab, "restored");
  const start = performance.now();
  const report = JSON.parse(command(binary, ["restore", join(lab, "backups", "backup-midrun"), root]),
    (_k, value, context) => Number.isInteger(value) && !Number.isSafeInteger(value) ? context.source : value);
  const restoreMs = performance.now() - start;
  const identities = reconcileCut(seed, writes, online, report, witness.receipts[0].position.sequence);
  const checked = await session(binary, root, async send => {
    assert.equal(await send({ op: "measurement_backend" }), "native");
    const { batch, receipts } = witness;
    const replay = await replayWitness(batch, receipts, report.storage.retained_from_ns, events =>
      send({ op: "ingest", batch: {
        source: Number(batch.source), epoch: Number(batch.epoch), events: events.map(localEvent),
      } }));
    let checked = 0;
    for (const event of batch.events) {
      const t = BigInt(event.event_time.unix_nanos);
      if (t < BigInt(report.storage.retained_from_ns)) continue;
      const rows = await send({ op: "raw", tag: Number(event.tag),
        range: { start_ns: JSON.rawJSON(String(t)), end_ns: JSON.rawJSON(String(t + 1n)) }, max_rows: 4096 });
      const row = rows.find(r => r.event.event_id === event.event_id);
      assert(row, "Retained witness missing after restore");
      const expected = JSON.parse(JSON.stringify(localEvent(event)),
        (_k, value, context) => Number.isInteger(value) && !Number.isSafeInteger(value) ? context.source : value);
      assert.deepEqual(row.event, expected);
      const receipt = replay.find(r => r.event_id === event.event_id);
      assert.deepEqual(row.position, receipt.position);
      assert.equal(row.received_ns, receipt.received_ns);
      if (++checked === 5) break;
    }
    assert(checked > 0, "Backup needs a retained witness");
    return { checkedRows: checked, replayedRows: replay.length };
  });
  return { ...online, restoredBackend: "native", identities, restoreMs, ...checked };
}
