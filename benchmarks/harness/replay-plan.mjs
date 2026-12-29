// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { industrial } from "../workloads/industrial.mjs";

const SECOND = 1_000_000_000n;
const MILLIS = 1_000_000n;

// The native writer assigns one commit sequence and reception timestamp to
// each fresh batch. Keep those exact client observations for offline replay.
export function witnessGroup(slot, receipts) {
  const { position: { sequence }, received_ns } = receipts[0];
  assert(Number.isSafeInteger(Number(sequence)) && Number(sequence) > 0);
  assert(typeof received_ns === "string" && /^[1-9]\d{0,18}$/.test(received_ns));
  assert(receipts.every(r => r.position.sequence === sequence && r.received_ns === received_ns));
  return { slot, sequence: Number(sequence), receivedNs: received_ns };
}

// Seed generation uses the original phase clock, distinct from the live clock.
// Only this synthetic profile uses the alternating retention-age rule below.
function historicalEvent(workload, config, base, i) {
  const { retentionSeconds, seconds, history } = config;
  const instant = i % 4 === 0
    ? base - BigInt(retentionSeconds + 1) * SECOND + BigInt(seconds) * SECOND * BigInt(i) / BigInt(history)
    : base - SECOND / 2n + (config.processV2 ? 16n : 1n) * BigInt(i);
  return workload.observation("historical", i, instant);
}

function generate(config, phase, slot, base) {
  const { tags, seed, workload: profile, seconds, rate, batch, backfillSeconds, history } = config;
  const workload = industrial({ tags, seed, profile, processV2: config.processV2 });
  if (phase === "live") {
    return workload.liveBatch(slot, { total: rate * seconds, rate, batch, base, backfillSeconds }).events;
  }
  const events = [];
  for (let i = slot * 1024; i < Math.min(history, (slot + 1) * 1024); i++) {
    events.push(historicalEvent(workload, config, base, i));
  }
  return events;
}

function validateRun(run, witnessed = false) {
  const c = run.config;
  assert(c.backend === "native" && run.activeBackend === "native" && run.reopenedBackend === "native");
  assert(run.onlineBackup?.completed && run.onlineBackup.restoredBackend === "native");
  assert(c.workload === "manufacturing" && !c.seedBackupLab && !run.fixture && c.historySpanSeconds === 0);
  assert(c.warmupSeconds === 0 && c.retentionSeconds > 0 && c.backupAt > 0 && c.backupAt < c.seconds);
  assert(run.safetyStop === null);
  if (run.transportAmbiguousUniqueRows !== 0) {
    // Audit only a negative result. One reset can be excluded from a fully
    // traced prefix when no extra sequence or identity exists after reopen.
    // checkGroups must independently reconcile every committed slot below.
    assert(witnessed && run.unsentScheduledRows === 0);
    assert.deepEqual(run.ingestFailures, { ECONNRESET: 1 });
    const missing = run.scheduledRows - run.uniqueDurable - run.duplicatesReplayed;
    assert(Number.isSafeInteger(missing) && missing > 0 && missing <= c.batch);
    assert.equal(run.transportAmbiguousUniqueRows, missing - Math.floor((missing - 1) / 17));
  }
  for (const [field, min, max] of [
    ["seconds", 1, 86400], ["rate", 1, 300000], ["tags", 5, 4096], ["batch", 1, 4096],
    ["history", 0, 500000], ["backfillSeconds", 0, 86400], ["seed", 0, 4294967295],
  ]) assert(Number.isSafeInteger(c[field]) && c[field] >= min && c[field] <= max, field);
  assert.equal(c.seconds * c.rate, run.scheduledRows);
  // Streaming generator, bounded group count and retained Raw budgets still apply.
  assert(run.scheduledRows <= 172_800_000 && Math.ceil(run.scheduledRows / c.batch) <= 200000);
  assert.equal(run.seeded.committed_sequence, Math.ceil(c.history / 1024));
  const cut = Number(run.onlineBackup.committed_sequence);
  assert(Number.isSafeInteger(cut) && cut > run.seeded.committed_sequence && cut <= run.storage.committed_sequence);
}

function checkGroups(run, seed, live, witnessed) {
  const { config, onlineBackup, scheduledRows } = run;
  const cut = Number(onlineBackup.committed_sequence);
  assert.equal(seed.length, run.seeded.committed_sequence);
  assert.equal(live.length + seed.length, run.storage.committed_sequence);
  const seen = new Set();
  let identities = config.history, repeats = 0;
  for (const [i, group] of [...seed, ...live].entries()) {
    assert.equal(group.sequence, i + 1);
    if (witnessed) assert(typeof group.receivedNs === "string" && /^[1-9]\d{0,18}$/.test(group.receivedNs));
    if (i < seed.length) {
      assert.equal(group.slot, i);
      continue;
    }
    const { slot } = group;
    assert(Number.isSafeInteger(slot) && slot >= 0 && slot < Math.ceil(scheduledRows / config.batch));
    assert(!seen.has(slot), "Repeated source slot");
    seen.add(slot);
    const count = Math.min(config.batch, scheduledRows - slot * config.batch);
    const retries = Math.floor((count - 1) / 17);
    repeats += retries;
    identities += count - retries;
    if (i + 1 === cut) assert.equal(identities, onlineBackup.identities, "Wrong backup prefix count");
  }
  const failures = Object.values(run.ingestFailures);
  assert(failures.every(n => Number.isSafeInteger(n) && n >= 0));
  const failed = failures.reduce((a, b) => a + b, 0);
  assert.equal(run.transmittedRows + run.unsentScheduledRows, scheduledRows);
  const unsent = run.unsentScheduledRows;
  assert(Number.isSafeInteger(unsent) && unsent >= 0);
  // Only the last slot may be short. Its absence is either unsent or failed.
  const short = scheduledRows % config.batch;
  const lastAbsent = short && !seen.has(Math.floor(scheduledRows / config.batch));
  const unsentPartial = lastAbsent && unsent % config.batch === short ? short : 0;
  assert.equal((unsent - unsentPartial) % config.batch, 0);
  assert.equal(live.length + failed + Math.ceil(unsent / config.batch), Math.ceil(scheduledRows / config.batch));
  assert.equal(identities, run.recoveredIdentities);
  assert.equal(identities - config.history, run.uniqueDurable);
  assert.equal(repeats, run.duplicatesReplayed);
}

export function planReplay(run, trace) {
  validateRun(run, true);
  assert.equal(trace.version, 1);
  return build(run, trace, true);
}

function build(run, trace, witnessed) {
  const config = run.config;
  const seed = [...trace.seed].sort((a, b) => a.sequence - b.sequence);
  const live = [...trace.live].sort((a, b) => a.sequence - b.sequence);
  checkGroups(run, seed, live, witnessed);
  assert(typeof trace.historyBaseNs === "string" && /^\d{19}$/.test(trace.historyBaseNs));
  assert(typeof trace.liveBaseNs === "string" && /^\d{19}$/.test(trace.liveBaseNs));
  const historyBase = BigInt(trace.historyBaseNs), liveBase = BigInt(trace.liveBaseNs);
  assert(historyBase % MILLIS === 0n && liveBase % MILLIS === 0n && historyBase <= liveBase);
  const source = industrial({ tags: config.tags, seed: config.seed, profile: config.workload, processV2: config.processV2 });
  // Only Raw comparisons need randomly addressed rows. A single regenerated
  // live event uses the original global index, including its previous clock
  // for collisions. Mirror duplicate positions within the original batch.
  function eventAt(sequence, row) {
    assert(Number.isSafeInteger(sequence) && sequence >= 1 && sequence <= seed.length + live.length);
    assert(Number.isSafeInteger(row) && row >= 0);
    if (sequence <= seed.length) {
      const index = seed[sequence - 1].slot * 1024 + row;
      assert(row < 1024 && index < config.history);
      return historicalEvent(source, config, historyBase, index);
    }
    const slot = live[sequence - seed.length - 1].slot;
    const total = config.rate * config.seconds;
    const index = slot * config.batch + row;
    assert(row < config.batch && index < total);
    const original = row > 0 && row % 17 === 0 ? index - 1 : index;
    return source.liveBatch(original, { total, rate: config.rate, batch: 1,
      base: liveBase, backfillSeconds: config.backfillSeconds }).events[0];
  }
  return {
    eventAt,
    origin: witnessed ? "client" : "reconstructed",
    omittedSlots: Math.ceil(run.scheduledRows / config.batch) - live.length,
    historyBaseNs: trace.historyBaseNs, liveBaseNs: trace.liveBaseNs,
    *batches(through) {
      assert(Number.isSafeInteger(through) && through >= seed.length && through <= seed.length + live.length);
      for (const group of seed) {
        yield { events: generate(config, "seed", group.slot, historyBase), witness: witnessed ? group : undefined };
      }
      for (const group of live.slice(0, through - seed.length)) {
        yield { events: generate(config, "live", group.slot, liveBase), witness: witnessed ? group : undefined };
      }
    },
  };
}

// Older profiles did not save clocks or submission maps. A gap requires an
// independent membership probe on the disposable final restore. Always check
// the candidate schedule against the measured counts and both full replays.
export async function historicalPlan(run, lookup, recoverSlot) {
  validateRun(run);
  assert(!run.receiptTraceSha256, "Do not replace a client witness with reconstructed evidence");
  if (!recoverSlot) {
    assert.deepEqual(run.ingestFailures, {});
    assert.equal(run.unsentScheduledRows, 0);
  }
  const c = run.config;
  assert(c.history > 0);
  const seed = Array.from({ length: run.seeded.committed_sequence }, (_, slot) => ({ slot, sequence: slot + 1 }));
  const live = [];
  const nominal = BigInt(run.startedUtcMs - 200) * MILLIS;
  async function anchor(phase, slot, row) {
    const reference = generate(c, phase, slot, nominal)[row];
    const found = await lookup(reference.event_id);
    assert(found && found.event.event_id === reference.event_id, "Expected retained clock anchor");
    return nominal + BigInt(found.event.event_time.unix_nanos) - BigInt(reference.event_time.unix_nanos);
  }
  // The last aging seed and first event in the last scheduled pre-cut group
  // should still be queryable on the restored midpoint of this workload.
  const aging = Math.floor((c.history - 1) / 4) * 4;
  const historyBase = await anchor("seed", Math.floor(aging / 1024), aging % 1024);
  const liveBase = await anchor("live", Number(run.onlineBackup.committed_sequence) - seed.length - 1, 0);
  assert(liveBase >= nominal - SECOND && liveBase <= nominal + SECOND, "Clock anchor disagrees with run");
  for (let slot = 0; slot < Math.ceil(run.scheduledRows / c.batch); slot++) {
    const sequence = recoverSlot
      ? await recoverSlot(generate(c, "live", slot, liveBase)[0])
      : seed.length + slot + 1;
    if (sequence !== null) live.push({ slot, sequence });
  }
  return build(run, { historyBaseNs: String(historyBase), liveBaseNs: String(liveBase), seed, live }, false);
}
