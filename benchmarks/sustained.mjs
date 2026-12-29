// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { resultsRoot } from "./harness/results-root.mjs";
import { GiB, releaseBudget, storageSampler } from "./harness/release-budget.mjs";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { mkdir, mkdtemp, readFile, realpath, statfs, unlink, writeFile } from "node:fs/promises";
import { cpus, release, totalmem } from "node:os";
import { join, resolve } from "node:path";
import { performance } from "node:perf_hooks";
import { setTimeout as sleep } from "node:timers/promises";
import { parseArgs } from "node:util";

import {
  certificateNames, command, createClient, provisionTls, resourceSampler, session, start, treeBytes,
} from "./sustained-lab.mjs";
import { witnessGroup } from "./harness/replay-plan.mjs";
import { verifyBackup } from "./harness/online-backup.mjs";
import { failureLog } from "./harness/failures.mjs";
import { inspectReceipts, sendBatch } from "./harness/reset.mjs";
import { openLoop } from "./harness/open-loop.mjs";
import { loadFixture } from "./workloads/fixture.mjs";
import { industrial } from "./workloads/industrial.mjs";

const { values } = parseArgs({ options: {
  backend: { type: "string", default: "native" },
  binary: { type: "string" }, openssl: { type: "string", default: "openssl" },
  seconds: { type: "string", default: "60" }, rate: { type: "string", default: "10000" },
  tags: { type: "string", default: "64" }, history: { type: "string", default: "32768" },
  parallel: { type: "string", default: "2" }, batch: { type: "string", default: "512" },
  "query-ms": { type: "string", default: "250" }, "deadline-ms": { type: "string", default: "10000" },
  "archive-ms": { type: "string", default: "500" }, "retention-seconds": { type: "string", default: "120" },
  seed: { type: "string", default: "1701" }, profile: { type: "boolean", default: false },
  workload: { type: "string", default: "legacy" },
  "warmup-seconds": { type: "string", default: "0" },
  "backfill-seconds": { type: "string", default: "30" },
  "open-loop": { type: "boolean", default: false },
  "pending-batches": { type: "string", default: "8" },
  "group-window-ms": { type: "string" },
  telemetry: { type: "boolean", default: false },
  "thread-profile": { type: "boolean", default: false },
  "telemetry-ms": { type: "string", default: "5000" },
  "backup-at": { type: "string" }, "seed-backup-lab": { type: "string" },
  "rss-mib": { type: "string", default: "1536" },
  fixture: { type: "string" },
  "start-epoch-ms": { type: "string" },
  "query-clients": { type: "string", default: "1" },
  "query-modes": { type: "string", default: "raw" },
  "query-range-seconds": { type: "string" },
  "history-span-seconds": { type: "string", default: "0" },
  "query-timeout-ms": { type: "string" },
} });

const fixture = values.fixture ? await loadFixture(resolve(values.fixture)) : null;
if (fixture) {
  const spec = fixture.specification;
  Object.assign(values, { tags: spec.tags, rate: spec.rate, batch: spec.batch, seconds: spec.seconds,
    seed: spec.seed, workload: spec.workload, "start-epoch-ms": spec.startEpochMs,
    "backfill-seconds": spec.backfillSeconds, "retention-seconds": 0 });
}

function option(name, minimum, maximum) {
  const value = Number(values[name]);
  if (!Number.isSafeInteger(value) || value < minimum || value > maximum) {
    throw new Error("--" + name + " requires an integer from " + minimum + " through " + maximum);
  }
  return value;
}

assert.equal(values.backend, "native");
const config = {
  backend: values.backend, processV2: true, witnessPolicy: "anchored", retryReset: true, scheduledLatency: true,
  seconds: option("seconds", 1, 86_400),
  rate: option("rate", 1, 300_000),
  tags: option("tags", 5, 1_000_000),
  history: option("history", 0, 500_000),
  parallel: option("parallel", 1, 3),
  batch: option("batch", 1, 4096),
  queryMs: option("query-ms", 0, 30_000),
  deadlineMs: option("deadline-ms", 100, 55_000),
  archiveMs: option("archive-ms", 25, 60_000),
  retentionSeconds: option("retention-seconds", 0, 86_400),
  seed: option("seed", 0, 4_294_967_295),
  profile: values.profile,
  workload: values.workload,
  warmupSeconds: option("warmup-seconds", 0, 3600),
  backfillSeconds: option("backfill-seconds", 0, 86_400),
  openLoop: values["open-loop"],
  pendingBatches: option("pending-batches", 1, 256),
  groupWindowMs: values["group-window-ms"] === undefined ? undefined : option("group-window-ms", 0, 10),
  telemetry: values.telemetry, threadProfile: values["thread-profile"],
  telemetryMs: option("telemetry-ms", 1000, 10000),
  seedBackupLab: values["seed-backup-lab"],
  backupAt: values["backup-at"] === undefined ? undefined : option("backup-at", 1, 86399),
  rssMiB: option("rss-mib", 128, 4096),
  startEpochMs: values["start-epoch-ms"] === undefined ? undefined
    : option("start-epoch-ms", 946684800000, 4102444800000),
  queryClients: option("query-clients", 1, 50),
  queryModes: [...new Set(values["query-modes"].split(","))],
  queryRangeSeconds: values["query-range-seconds"] === undefined ? undefined
    : option("query-range-seconds", 1, 31_536_000),
  historySpanSeconds: option("history-span-seconds", 0, 31_536_000),
  queryTimeoutMs: values["query-timeout-ms"] === undefined ? undefined
    : option("query-timeout-ms", 25, 60_000),
};
if (config.threadProfile) {
  assert(config.profile && config.warmupSeconds + config.seconds <= 300,
    "Use --thread-profile with --profile and at most 300 measured and warmup seconds in total");
}
if (config.backupAt) {
  assert(config.backend === "native" && config.warmupSeconds === 0 && config.backupAt < config.seconds,
    "The online backup profile requires native, no warmup and a trigger within the live window");
}
assert(config.startEpochMs === undefined || config.retentionSeconds === 0,
  "An anchored workload requires --retention-seconds 0");
assert(config.queryModes.every(mode => ["raw", "first", "latest", "aggregate"].includes(mode)), "Invalid query mode");
const defaultBinary = join("target", "debug", process.platform === "win32" ? "rustyhistorian.exe" : "rustyhistorian");
const binary = await realpath(resolve(values.binary ?? defaultBinary));
const workload = industrial({ tags: config.tags, seed: config.seed, profile: config.workload, processV2: true });
const readerCount = Math.min(config.tags, 4096);
const readTags = Array.from({ length: readerCount }, (_, index) => Math.floor(index * config.tags / readerCount) + 1);
const readable = new Set(readTags.map(String));
const numericReadTags = readTags.filter(tag => ["float", "signed", "unsigned"].includes(workload.kind(tag)));
const nowNs = () => BigInt(Date.now()) * 1_000_000n;
const TRANSPORT = new Set(["deadline", "ECONNRESET", "EPIPE", "ERR_STREAM_PREMATURE_CLOSE"]);
assert.equal(typeof JSON.rawJSON, "function", "The sustained driver requires Node with JSON.rawJSON");
assert(Math.ceil(config.rate * Math.max(config.seconds, config.warmupSeconds) / config.batch) <= 200_000,
  "Use a larger batch or a shorter run for this driver");

function localEvent(event) {
  const value = event.value;
  return {
    ...event,
    tag: Number(event.tag),
    event_time: { ...event.event_time, unix_nanos: JSON.rawJSON(event.event_time.unix_nanos) },
    value: value && { ...value, value: ["signed", "unsigned"].includes(value.type) ? JSON.rawJSON(value.value) : value.value },
  };
}

// Only fresh native Stage G runs have a known synthetic seed and one live phase.
const receiptTrace = config.backupAt && !config.seedBackupLab && config.workload === "manufacturing"
  && config.historySpanSeconds === 0 ? { version: 1, seed: [], live: [] } : undefined;

async function seedHistory(state, diskCheck) {
  command(binary, ["init", state]);
  const base = config.startEpochMs === undefined ? nowNs() : BigInt(config.startEpochMs) * 1_000_000n;
  if (receiptTrace) receiptTrace.historyBaseNs = String(base);
  return await session(binary, state, async send => {
    assert.equal(await send({ op: "measurement_backend" }), config.backend);
    await send({ op: "register_source", source: 1, epoch: 1 });
    for (let id = 1; id <= config.tags; id++) {
      if (id % 1024 === 0) await diskCheck();
      await send({ op: "register_tag", tag: { id, source: 1, kind: workload.kind(id) } });
    }
    const span = BigInt(config.seconds) * 1_000_000_000n;
    const retention = BigInt(config.retentionSeconds) * 1_000_000_000n;
    const historySpan = BigInt(config.historySpanSeconds) * 1_000_000_000n;
    for (let first = 0; first < config.history; first += 1024) {
      const events = [];
      for (let index = first; index < Math.min(first + 1024, config.history); index++) {
        const aging = retention > 0n && index % 4 === 0;
        const spread = span * BigInt(index) / BigInt(config.history);
        const instant = historySpan > 0n ? base - historySpan + historySpan * BigInt(index) / BigInt(config.history)
          : aging ? base - retention - 1_000_000_000n + spread : base - 500_000_000n + 16n * BigInt(index);
        events.push(localEvent(workload.observation("historical", index, instant)));
      }
      const receipts = await send({ op: "ingest", batch: { source: 1, epoch: 1, events } });
      assert.equal(receipts.length, events.length);
      assert(receipts.every(receipt => !receipt.replayed));
      receiptTrace?.seed.push(witnessGroup(first / 1024, receipts));
    }
    let archived;
    do { archived = await send({ op: "flush" }); } while (archived.rows > 0);
    const status = await send({ op: "storage_status" });
    assert.equal(status.archived_rows, config.history);
    return status;
  });
}

function distribution(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const percentile = fraction => sorted[Math.ceil(sorted.length * fraction) - 1] ?? null;
  return { count: sorted.length, p50: percentile(0.5), p95: percentile(0.95),
    p99: percentile(0.99), max: sorted.at(-1) ?? null };
}

async function exercise(service, collector, reader, operator, seconds, prefix, signal) {
  const scheduledRows = config.rate * seconds;
  const plannedBatches = Math.ceil(scheduledRows / config.batch);
  const intervalMs = config.batch * 1000 / config.rate;
  const windowMs = seconds * 1000;
  const started = performance.now() + 200;
  const eventBase = config.startEpochMs === undefined ? nowNs() : BigInt(config.startEpochMs) * 1_000_000n;
  if (receiptTrace) receiptTrace.liveBaseNs = String(eventBase);
  const deadline = started + windowMs;
  const acknowledgementMs = [], scheduleLagMs = [], scheduledAcknowledgements = [];
  // Only keep slot numbers while waiting. Capture bounded examples of tail latency.
  const slowSlots = { count: 0, examples: [] };
  const queryMeasurements = Object.fromEntries(config.queryModes.map(mode => [mode, { latencyMs: [], returned: 0 }]));
  const encodeMs = [], decodeMs = [], beforeHeadersMs = [], bodyTransferMs = [];
  const telemetry = [], polls = failureLog(started);
  const writes = failureLog(started), reads = failureLog(started);
  const resets = failureLog(started);
  const rotations = collector.rotations();
  let retryRows = 0, retrySuccess = 0, priorCommits = 0;
  const commitSequences = new Map();
  const acknowledgedPerSecond = Array(seconds).fill(0);
  const clientStart = process.cpuUsage();
  const clientLoopStart = performance.eventLoopUtilization();
  let transmitted = 0, drainSubmitted = 0, unique = 0, duplicates = 0, unknown = 0, last;
  async function submit(slot) {
      const due = started + intervalMs * slot;
      const dispatched = performance.now();
      const batch = workload.liveBatch(slot, { total: scheduledRows, batch: config.batch, rate: config.rate,
        base: eventBase, backfillSeconds: config.backfillSeconds, prefix });
      const sent = performance.now();
      scheduleLagMs.push(Math.max(0, sent - due));
      transmitted += batch.events.length;
      if (sent >= deadline) drainSubmitted += batch.events.length;
      let reply, retried = false;
      try {
        reply = await sendBatch(batch, (data, ms) => collector.post(service.address, "/v2/ingest", data, ms),
          Math.min(deadline, sent + config.deadlineMs), error => {
            retried = true;
            resets.record(error.code, "ingest", sent);
            retryRows += batch.events.length;
          });
      } catch (error) {
        if (!TRANSPORT.has(error.code)) throw error;
        writes.record(error.code, "ingest", sent);
        unknown += new Set(batch.events.map(row => row.event_id)).size;
        return;
      }
      if (reply.status !== 200) {
        writes.record(reply.status + "/" + reply.data.code, "ingest", sent);
        if (retried || (reply.status >= 500 && reply.data.code !== "busy")) {
          unknown += new Set(batch.events.map(row => row.event_id)).size;
        }
        return;
      }
      const received = performance.now();
      acknowledgementMs.push(received - sent);
      scheduledAcknowledgements.push(received - due);
      if (received - due >= 250) {
        slowSlots.count++;
        if (slowSlots.examples.length < 64) slowSlots.examples.push({
          slot, dueMs: due - started, dispatchLagMs: dispatched - due, generateMs: sent - dispatched,
          requestMs: received - sent, beforeHeadersMs: reply.timing.beforeHeadersMs,
          scheduledAckMs: received - due, retried,
        });
      }
      encodeMs.push(reply.timing.encodeMs);
      decodeMs.push(reply.timing.decodeMs);
      beforeHeadersMs.push(reply.timing.beforeHeadersMs);
      bodyTransferMs.push(reply.timing.bodyTransferMs);
      const { receipts } = reply.data;
      const observed = inspectReceipts(batch, receipts, retried);
      const { sequence } = observed;
      assert(!commitSequences.has(sequence), "Each input batch must get its own commit sequence");
      if (retried) retrySuccess++;
      if (observed.recovered) priorCommits++;
      duplicates += observed.duplicates;
      commitSequences.set(sequence, observed.unique);
      receiptTrace?.live.push(witnessGroup(slot, receipts));
      unique += observed.unique;
      const second = Math.floor((received - started) / 1000);
      if (second >= 0 && second < seconds) acknowledgedPerSecond[second] += observed.unique;
      last = { batch, receipts };
  }

  async function lane(laneIndex) {
    for (let slot = laneIndex; slot < plannedBatches && !signal.aborted; slot += config.parallel) {
      const wait = started + intervalMs * slot - performance.now();
      if (wait > 0) await sleep(Math.min(wait, Math.max(0, deadline - performance.now())));
      if (performance.now() >= deadline || signal.aborted) break;
      await submit(slot);
    }
  }

  async function queries(laneIndex) {
    await sleep(Math.max(0, started - performance.now() + config.queryMs * laneIndex / config.queryClients));
    let index = 0;
    while (performance.now() < deadline && !signal.aborted) {
      const begin = performance.now();
      const mode = config.queryModes[(index + laneIndex) % config.queryModes.length];
      const cohort = mode === "aggregate" ? numericReadTags : readTags;
      const tag = String(cohort[(index++ * 31 + laneIndex) % cohort.length]);
      const seconds = config.queryRangeSeconds ??
        (config.retentionSeconds > 0 ? Math.min(60, config.retentionSeconds / 2) : 60);
      const queryClock = config.startEpochMs === undefined ? nowNs()
        : eventBase + BigInt(Math.round(Math.max(0, performance.now() - started))) * 1_000_000n;
      const from = queryClock - BigInt(Math.floor(seconds * 1000)) * 1_000_000n;
      const end = queryClock + 1_000_000n;
      const range = { start_ns: String(from), end_ns: String(end) };
      try {
        const reply = await reader.post(service.address, "/v2/history/query", {
          mode, tag, range,
          ...(mode === "raw" ? { max_rows: 32 } : mode === "aggregate" ? { max_samples: 4096 } : {}),
        });
        if (reply.status === 200) {
          const metrics = queryMeasurements[mode];
          metrics.latencyMs.push(performance.now() - begin);
          const data = reply.data;
          if (mode === "aggregate") {
            assert.deepEqual(data.range, range);
            assert(data.eligible + data.excluded <= 4096);
            assert(data.average === null || Number.isFinite(data.average));
          }
          const observations = mode === "raw" ? data.rows : mode === "aggregate"
            ? [data.minimum, data.maximum].filter(Boolean) : [data.observation].filter(Boolean);
          let previous = from;
          for (const row of observations) {
            const instant = BigInt(row.event.event_time.unix_nanos);
            assert.equal(row.event.tag, tag);
            assert(instant >= from && instant < end);
            if (mode === "raw") assert(instant >= previous, "Raw observations are not ordered by event time");
            previous = instant;
            metrics.returned++;
          }
        } else {
          reads.record(reply.status + "/" + reply.data.code, mode, begin);
        }
      } catch (error) {
        if (!TRANSPORT.has(error.code)) throw error;
        reads.record(error.code, mode, begin);
      }
      const wait = Math.min(config.queryMs - (performance.now() - begin), deadline - performance.now());
      if (wait > 0) await sleep(wait);
    }
  }

  let readQueue;
  async function sampleTelemetry() {
    const startSample = performance.now();
    const sender = { ...readQueue?.(), transmitted, uniqueAcknowledged: unique, repeats: duplicates };
    try {
      const reply = await operator.get(service.address, "/v2/operations/status");
      if (reply.status === 200) {
        assert.equal(reply.data.storage.backend, config.backend);
        telemetry.push({ elapsedMs: startSample - started, latencyMs: performance.now() - startSample, ...reply.data, sender });
      } else {
        polls.record(reply.status + "/" + reply.data.code, "status", startSample);
      }
    } catch (error) {
      if (!TRANSPORT.has(error.code)) throw error;
      polls.record(error.code, "status", startSample);
    }
  }

  async function observe() {
    while (performance.now() < deadline && !signal.aborted) {
      await sampleTelemetry();
      const remaining = deadline - performance.now();
      if (remaining > 0) await sleep(Math.min(config.telemetryMs, remaining));
    }
  }

  let backup;
  async function captureBackup() {
    await sleep(Math.max(0, started + config.backupAt * 1000 - performance.now()), undefined, { signal })
      .catch(error => { if (!signal.aborted) throw error; });
    const requested = performance.now();
    const online = { completed: false, requestedAtMs: requested - started };
    backup = { online, witness: last, writes: commitSequences };
    if (signal.aborted || !last || requested >= deadline) {
      online.error = "no in-window witness";
      return;
    }
    try {
      const response = await backupClient.post(service.address, "/v2/operations/backup", { name: "midrun" });
      online.elapsedMs = performance.now() - requested;
      if (response.status !== 201) {
        online.error = response.status + "/" + response.data.code;
        return;
      }
      assert.equal(response.data.name, "midrun");
      Object.assign(online, response.data, { completed: true });
    } catch (error) {
      if (!TRANSPORT.has(error.code)) throw error;
      online.error = error.code;
    }
  }

  const ingestion = config.openLoop
    ? openLoop({ start: started, end: deadline, slots: plannedBatches, interval: intervalMs,
      capacity: config.pendingBatches, parallel: config.parallel, signal, onReady: read => { readQueue = read; } }, submit)
    : Promise.all(Array.from({ length: config.parallel }, (_, index) => lane(index))).then(() => null);
  const [[scheduler, ended]] = await Promise.all([
    ingestion.then(scheduler => [scheduler, performance.now()]),
    config.queryMs > 0 ? Promise.all(Array.from({ length: config.queryClients }, (_, lane) => queries(lane))) : Promise.resolve(),
    operator ? observe() : Promise.resolve(),
    config.backupAt ? captureBackup() : Promise.resolve(),
  ]);
  if (operator) await sampleTelemetry();
  const elapsedMs = Math.max(ended - started, windowMs);
  const withinWindow = acknowledgedPerSecond.reduce((sum, count) => sum + count, 0);
  if (!signal.aborted) assert(unique > 0, "Workload completed without a durable acknowledgement");
  return {
    last, unknown, backup,
    report: {
      startedUtcMs: Math.round(performance.timeOrigin + started),
      configuredRowsPerSecond: config.rate, scheduledRows,
      windowMs, elapsedMs, transmittedRows: transmitted, unsentScheduledRows: scheduledRows - transmitted,
      transport: { collectorRotations: collector.rotations() - rotations, resets: resets.report(),
        retryRows, retrySuccess, priorCommits, wireRows: transmitted + retryRows },
      drainSubmittedRows: drainSubmitted, scheduler, safetyStop: signal.reason?.message ?? null,
      uniqueDurable: unique, duplicatesReplayed: duplicates, uniqueDurableWithinWindow: withinWindow,
      uniqueDurablePerSecond: withinWindow / seconds, uniqueDurablePerSecondIncludingDrain: unique * 1000 / elapsedMs,
      uniqueDurablePerSecondSeries: acknowledgedPerSecond,
      scheduledAcknowledgementMs: distribution(scheduledAcknowledgements), slowSlots,
      scheduleLagMs: distribution(scheduleLagMs), durableAcknowledgementMs: distribution(acknowledgementMs),
      rawQueryMs: distribution(queryMeasurements.raw?.latencyMs ?? []),
      rawRowsReturned: queryMeasurements.raw?.returned ?? 0,
      ingestFailures: writes.counts, queryFailures: reads.counts,
      failureIntervals: { ingest: writes.report(), query: reads.report(), telemetry: polls.report() },
      historyQueries: Object.fromEntries(Object.entries(queryMeasurements).map(([mode, metrics]) => [mode, {
        successful: metrics.latencyMs.length, latencyMs: distribution(metrics.latencyMs),
        observationsReturned: metrics.returned, observationsPerSecond: metrics.returned / seconds,
      }])),
      client: { cpuMicroseconds: process.cpuUsage(clientStart), eventLoop: performance.eventLoopUtilization(clientLoopStart),
        encodeMs: distribution(encodeMs), decodeMs: distribution(decodeMs),
        beforeHeadersMs: distribution(beforeHeadersMs), bodyTransferMs: distribution(bodyTransferMs) },
      telemetry, telemetryFailures: polls.counts,
    },
  };
}

async function recover(state, lab, collector, reader, last) {
  const beginning = performance.now();
  let recoveryConfig = "server.json";
  if (config.queryTimeoutMs !== undefined) {
    recoveryConfig = "recovery.json";
    const original = JSON.parse(await readFile(join(lab, "server.json"), "utf8"));
    original.query_timeout_ms = 8000;
    await writeFile(join(lab, recoveryConfig), JSON.stringify(original), { flag: "wx" });
  }
  const recovered = await start(binary, lab, state, "reopened.stderr.log", false, recoveryConfig);
  const reopenMs = performance.now() - beginning;
  try {
    assert.equal(recovered.backend, config.backend);
    const replay = await collector.post(recovered.address, "/v2/ingest", last.batch);
    assert.equal(replay.status, 200);
    assert.deepEqual(replay.data.receipts, last.receipts.map(receipt => ({ ...receipt, replayed: true })));
    let checked = 0, expired = 0;
    const allowed = last.batch.events.filter(event => readable.has(event.tag));
    const candidates = allowed.filter((_, index) => index % Math.max(1, Math.floor(allowed.length / 5)) === 0);
    for (const event of candidates) {
      const timestamp = BigInt(event.event_time.unix_nanos);
      const reading = await reader.post(recovered.address, "/v2/history/query", {
        mode: "raw", tag: event.tag, range: { start_ns: String(timestamp), end_ns: String(timestamp + 1n) }, max_rows: 64,
      });
      if (reading.status === 410) {
        assert.equal(reading.data.code, "outside_retention");
        assert(BigInt(reading.data.retained_from_ns) > timestamp);
        expired++;
        continue;
      }
      assert.equal(reading.status, 200);
      const row = reading.data.rows.find(row => row.event.event_id === event.event_id);
      assert(row, "Acknowledged observation missing from Raw query after restart");
      assert.deepEqual(row.event, event);
      const receipt = last.receipts.find(receipt => receipt.event_id === event.event_id);
      assert.deepEqual(row.position, receipt.position);
      assert.equal(row.received_ns, receipt.received_ns);
      checked++;
    }
    return { reopenedBackend: recovered.backend, reopenMs, replayedRows: last.batch.events.length, checkedHistoricalRows: checked,
      expiredHistoricalChecks: expired };
  } finally {
    await recovered.terminate();
  }
}

const results = resultsRoot();
await mkdir(results, { recursive: true });
const reserveBytes = 8 * 1024 ** 3;
let prior;
if (config.seedBackupLab !== undefined) {
  assert.match(config.seedBackupLab, /^mixed-(win32|linux)-[A-Za-z0-9]{6}$/);
  assert(!fixture && config.history === 0 && config.backend === "native" && config.backupAt,
    "Use --history 0 and a new native backup profile without an external fixture");
  const directory = join(results, config.seedBackupLab);
  const reference = JSON.parse(await readFile(join(directory, "results.json"), "utf8"));
  assert.equal(reference.config.seedBackupLab, undefined, "Only one level of seeded backup trials is supported");
  assert.equal(reference.activeBackend, "native");
  assert.equal(reference.reopenedBackend, "native");
  assert.equal(reference.onlineBackup?.restoredBackend, "native");
  for (const key of ["tags", "workload", "seed"]) assert.equal(config[key], reference.config[key], key);
  const bytes = Number(reference.onlineBackup.copied_bytes);
  assert(Number.isSafeInteger(bytes) && bytes > 0 && bytes < 4 * 1024 ** 3);
  const root = join(directory, "backups", "backup-midrun");
  const digest = createHash("sha256").update(await readFile(join(root, "manifest.json"))).digest("hex");
  prior = { root, bytes, digest, identities: reference.onlineBackup.identities };
}
const liveBudget = fixture ? null : releaseBudget(config);
const estimatedFixtureBytes = liveBudget ?? (prior?.bytes ?? 0) * 5 + ((config.history + config.rate * (config.seconds + config.warmupSeconds)) * 512
  + config.tags * 2048 + 128 * 1024 ** 2) * (config.backupAt ? 3 : 1);
let minimumFreeBytes = Infinity;
async function diskCheck(extra = 0) {
  const { bavail, bsize } = await statfs(results);
  const available = bavail * bsize;
  minimumFreeBytes = Math.min(minimumFreeBytes, available);
  if (available < reserveBytes + extra) {
    throw new Error("Synthetic fixture would exceed the benchmark disk budget; reduce the workload or use a dedicated volume");
  }
}
await diskCheck(estimatedFixtureBytes);
const lab = await mkdtemp(join(results, "mixed-" + process.platform + "-"));
const state = join(lab, "state");
console.error("Synthetic workload directory " + lab);
let service, stopSampling, collector, reader, operator, diskMonitor, backupClient;
const guard = new AbortController();
const usage = storageSampler(lab);
let sizeTimer;
async function sampleSize() {
  const { logicalBytes } = await usage.sample();
  if (liveBudget && logicalBytes >= GiB) throw new Error("Synthetic live-copy limit reached");
}
try {
  await provisionTls(lab, readTags, config.archiveMs, config.retentionSeconds, values.openssl, undefined, config);
  let seeded;
  if (prior) {
    command(binary, ["restore", prior.root, state]);
    seeded = await session(binary, state, async send => {
      assert.equal(await send({ op: "measurement_backend" }), "native");
      return send({ op: "storage_status" });
    });
    assert.equal(seeded.journal_events + seeded.expired_identities, prior.identities);
  } else {
    seeded = await seedHistory(state, diskCheck);
  }
  collector = await createClient(lab, "collector", config.parallel, config.deadlineMs);
  reader = await createClient(lab, "reader", config.queryClients, config.deadlineMs);
  if (config.telemetry) operator = await createClient(lab, "operator", 1, config.deadlineMs);
  service = await start(binary, lab, state, "loaded.stderr.log", config.profile);
  const activeBackend = service.backend;
  assert.equal(activeBackend, config.backend);
  if (config.backupAt) backupClient = await createClient(lab, "backup", 1, config.deadlineMs);
  const rssBudget = config.rssMiB * 1024 ** 2;
  stopSampling = resourceSampler(service.pid, sample => {
    if (sample.rss_bytes > rssBudget || process.memoryUsage().rss > rssBudget) {
      guard.abort(new Error("A benchmark process exceeded the resident memory budget"));
    }
  }, config.threadProfile);
  const checkSpace = () => diskCheck(liveBudget ? 2 * GiB : 256 * 1024 ** 2);
  diskMonitor = setInterval(() => checkSpace().catch(error => guard.abort(error)), 1000);
  await sampleSize();
  sizeTimer = setInterval(() => sampleSize().catch(error => guard.abort(error)), 5000);
  const warmup = config.warmupSeconds
    ? await exercise(service, collector, reader, operator, config.warmupSeconds, "warmup", guard.signal)
    : null;
  const load = await exercise(service, collector, reader, operator, config.seconds, prior ? "resume" : "live", guard.signal);
  const resources = await stopSampling();
  clearInterval(sizeTimer);
  clearInterval(diskMonitor);
  await checkSpace();
  await sampleSize();
  guard.signal.throwIfAborted();
  stopSampling = undefined;
  const stateBytesDuringRun = await treeBytes(state);
  await service.terminate();
  service = undefined;
  const last = load.last ?? warmup?.last;
  const recovery = last ? await recover(state, lab, collector, reader, last) : null;
  const storage = await session(binary, state, send => send({ op: "storage_status" }));
  const acknowledged = seeded.journal_events + seeded.expired_identities + load.report.uniqueDurable + (warmup?.report.uniqueDurable ?? 0);
  const unknown = load.unknown + (warmup?.unknown ?? 0);
  const recoveredIdentities = storage.journal_events + storage.expired_identities;
  assert(recoveredIdentities >= acknowledged && recoveredIdentities <= acknowledged + unknown,
    "Recovered identities fall outside the acknowledged and transport-ambiguous counts");
  if (load.backup?.online.completed) await diskCheck(Number(load.backup.online.copied_bytes) + 128 * 1024 ** 2);
  const onlineBackup = load.backup ? await verifyBackup(binary, lab, seeded, load, localEvent) : undefined;
  await checkSpace();
  await sampleSize();
  const checksum = createHash("sha256");
  for await (const chunk of createReadStream(binary)) checksum.update(chunk);
  let receiptTraceSha256;
  if (receiptTrace) {
    const trace = JSON.stringify(receiptTrace) + "\n";
    assert(Buffer.byteLength(trace) <= 32 * 1024 ** 2);
    receiptTraceSha256 = createHash("sha256").update(trace).digest("hex");
    await writeFile(join(lab, "receipt-trace.json"), trace, { flag: "wx" });
  }
  await sampleSize();
  const evidence = {
    sampledStorage: usage.peak, liveBudget,
    activeBackend, onlineBackup, receiptTraceSha256, seedManifestSha256: prior?.digest, ...load.report, ...recovery, warmup: warmup?.report ?? null, seeded, storage,
    stateBytesDuringRun, stateBytesAfterRecovery: await treeBytes(state),
    compressedBytesPerArchivedValue: storage.archived_rows ? storage.active_archive_bytes / storage.archived_rows : null,
    transportAmbiguousUniqueRows: unknown, recoveredIdentities, resources,
    guards: { reserveBytes, estimatedFixtureBytes, minimumFreeBytes, rssBudget, temperatureSensor: null },
    host: { platform: process.platform, osRelease: release(), cpu: cpus()[0]?.model, logicalCpus: cpus().length, ramBytes: totalmem() },
    binary, binarySha256: checksum.digest("hex"), version: command(binary, ["--version"]),
    gitRevision: command("git", ["rev-parse", "HEAD"]), node: process.version,
    config, durability: "Native WAL v2 data and witness sync, visibility, FULL catalogue and verified Parquet",
    fixture: fixture ? { tagSha256: fixture.files.tags.sha256, observationSha256: fixture.files.events.sha256 } : null,
  };
  const json = JSON.stringify(evidence, null, 2) + "\n";
  await writeFile(join(lab, "results.json"), json, { flag: "wx" });
  console.log(json);
} finally {
  clearInterval(diskMonitor);
  clearInterval(sizeTimer);
  if (stopSampling) await stopSampling();
  if (service) await service.terminate();
  collector?.close();
  reader?.close();
  operator?.close();
  backupClient?.close();
  await Promise.all([...certificateNames, "operator", "backup"].map(name => unlink(join(lab, name + ".key")).catch(() => {})));
}
