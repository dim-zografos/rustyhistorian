// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";
import { assess } from "./capacity.mjs";

test("a retried request must resolve and physical wire attempts must reconcile separately", () => {
  const run = trial();
  run.config.retryReset = true;
  assert(assess(run, 9000).failures.includes("transport retries"));
  run.transport = { resets: { total: 1 }, retryRows: 256, retrySuccess: 1, priorCommits: 1,
    wireRows: run.transmittedRows + 256 };
  assert.deepEqual(assess(run, 9000).failures, []);
  for (const change of [{ retrySuccess: 0 }, { wireRows: run.transmittedRows }, { priorCommits: 2 }]) {
    assert(assess({ ...run, transport: { ...run.transport, ...change } }, 9000).failures.includes("transport retries"));
  }
});

function trial() {
  const latency = { p95: 25, p99: 40, count: 1000 };
  return {
    activeBackend: "native", reopenedBackend: "native", windowMs: 900000,
    scheduler: { overflowSlots: 0, unofferedSlots: 0, cancelledQueuedSlots: 0 },
    config: { backend: "native", history: 100, rate: 11000, openLoop: true, rssMiB: 1024, retentionSeconds: 30, profile: false },
    uniqueDurable: 9000000, uniqueDurableWithinWindow: 9000000, scheduledRows: 9900000,
    transmittedRows: 9900000, duplicatesReplayed: 900000, unsentScheduledRows: 0, drainSubmittedRows: 0,
    recoveredIdentities: 9000100, transportAmbiguousUniqueRows: 0, checkedHistoricalRows: 5, replayedRows: 512,
    seeded: { journal_events: 100 }, warmup: null, safetyStop: null, ingestFailures: {}, queryFailures: {}, telemetryFailures: {},
    maintenance: { archive_errors: "0", maintenance_errors: "0", compactions: "1", reclaimed_observations: "500" },
    durableAcknowledgementMs: latency,
    historyQueries: Object.fromEntries(["raw","latest","aggregate"].map(key => [key, { latencyMs: { ...latency } }])),
    monitor: { peakRssBytes: 50000000, durationMs: 899000, cpuSeconds: 210 },
    samples: Array.from({ length: 181 }, (_, i) => ({ ms: i * 5000, unarchived: 40,
      requiresRecovery: false, queuedBatches: 0, pendingExpiry: 90, archived: i * 50000, unique: i * 50000, rssBytes: 50000000 })),
  };
}

test("a screening pass requires actual in-window throughput, recovery and stable telemetry", () => {
  assert.deepEqual(assess(trial(), 10000).failures, []);
  assert(assess(trial(), 11000).failures.includes("durable rate"));
  for (const change of [
    r => { r.config.backupAt = 60; r.onlineBackup = { completed: false, error: "503/busy" }; },
    r => { r.config.backupAt = 60; r.onlineBackup = { completed: true, restoredBackend: "sqlite" }; },
    r => { r.scheduler.overflowSlots++; }, r => { r.durableAcknowledgementMs.p99 = null; },
    r => { r.activeBackend = "sqlite"; }, r => { r.reopenedBackend = undefined; },
    r => { r.config.profile = true; }, r => { r.queryFailures.timeout = 1; },
    r => { r.samples.forEach((s, i) => { s.queuedBatches += Math.floor(i / 60); }); },
    r => { r.samples = []; }, r => { r.windowMs = 20000; }, r => { r.recoveredIdentities--; },
    r => { r.ingestFailures.busy = 1; }, r => { r.unsentScheduledRows++; },
    r => { r.historyQueries.raw.latencyMs.p99 = 1200; }, r => { r.samples.splice(90, 8); },
    r => { r.samples[90].requiresRecovery = true; }, r => { delete r.samples[90].requiresRecovery; },
    r => { r.samples.at(-1).unarchived = 90000; },
    r => { r.samples.forEach((s, i) => { s.pendingExpiry += i * 70; }); },
    r => { r.samples.forEach((s, i) => { s.rssBytes += i * 1000000; }); },
    r => { r.samples.forEach(s => { delete s.rssBytes; }); },
  ]) {
    const run = trial();
    change(run);
    assert(assess(run, 10000).failures.length > 0, change.toString());
  }
});

test("failed requests keep bounded relative intervals and exact counts across a long soak", async () => {
  const { failureLog } = await import("./failures.mjs");
  const errors = failureLog(200);
  errors.record("503/busy", "raw", 180, 214);
  assert.deepEqual(errors.report(), { total: 1, omitted: 0,
    samples: [{ code: "503/busy", operation: "raw", startMs: -20, endMs: 14 }] });
  for (let i = 0; i < 1000; i++) errors.record("ETIMEDOUT", "aggregate", 201 + i, 221 + i);
  const report = errors.report();
  assert.deepEqual(errors.counts, { "503/busy": 1, ETIMEDOUT: 1000 });
  assert.equal(report.total, 1001);
  assert.equal(report.omitted, 937);
  assert.equal(report.samples.length, 64);
  assert.equal(report.samples[0].startMs, -20);
  assert.equal(report.samples[31].startMs, 31);
  assert.equal(report.samples[32].startMs, 969);
  assert.equal(report.samples.at(-1).endMs, 1020);
  assert.deepEqual(errors.report(), report);
});

test("an enlarged slot queue must not hide latency measured from the offered schedule", () => {
  const run = trial();
  run.config.scheduledLatency = true;
  const delayed = () => assess(run,9000).failures.includes("scheduled ack latency");
  assert(delayed());
  run.scheduledAcknowledgementMs = { ...run.durableAcknowledgementMs };
  assert(!delayed());
  for (const invalid of [{count:999},{p95:251},{p99:501},{p99:null}]) {
    run.scheduledAcknowledgementMs = { ...run.durableAcknowledgementMs,...invalid };
    assert(delayed());
  }
});
