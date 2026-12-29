// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { readFile, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import { parseArgs } from "node:util";

import { assess } from "./capacity.mjs";
import { threadProfile } from "./thread-profile.mjs";

const overrides = ["seed-backup-lab", "backup-at", "telemetry-ms", "query-clients", "query-range-seconds", "history-span-seconds", "query-timeout-ms",
  "warmup-seconds", "archive-ms", "parallel", "query-modes", "pending-batches"];
const { values, positionals } = parseArgs({ allowPositionals: true, options: {
  ...Object.fromEntries(overrides.map(name => [name, { type: "string" }])),
  "query-ms": { type: "string", default: "350" }, "target-rate": { type: "string" },
  "retention-seconds": { type: "string", default: "10" }, history: { type: "string", default: "8192" },
  binary: { type: "string" }, openssl: { type: "string", default: "openssl" },
  output: { type: "string" }, seconds: { type: "string", default: "15" },
  tags: { type: "string", default: "128" }, batch: { type: "string", default: "512" },
  profile: { type: "boolean", default: false },
  "thread-profile": { type: "boolean", default: false },
  "group-window-ms": { type: "string", default: "0" },
  rates: { type: "string", default: "10000,20000,30000,50000,75000,100000,150000,200000" },
} });
assert(values.output, "Supply --output with a new evidence filename");
const labs = [...positionals];
const target = values["target-rate"] === undefined ? null : Number(values["target-rate"]);
assert(target === null || (Number.isSafeInteger(target) && target > 0), "Expected a positive integer target");
if (!labs.length) {
  assert(values.binary, "Supply a measured executable or completed result directories");
  const rates = values.rates.split(",");
  assert(rates.length <= 12 && rates.every(r => /^\d+$/.test(r) && Number(r) <= 300000 && Number(r) >= 1));
  for (const rate of rates) {
    const result = spawnSync(process.execPath, ["benchmarks/sustained.mjs",
      "--binary", values.binary, "--openssl", values.openssl, "--workload", "manufacturing",
      "--tags", values.tags, "--seconds", values.seconds, "--batch", values.batch, "--rate", rate,
      "--history", values.history, "--retention-seconds", values["retention-seconds"],
      "--backfill-seconds", "3", "--query-ms", values["query-ms"], "--open-loop", "--telemetry",
      ...Object.entries({ parallel: "3", "archive-ms": "500", "query-modes": "raw,latest,aggregate",
        ...Object.fromEntries(overrides.filter(k => values[k] !== undefined).map(k => [k, values[k]])),
      }).flatMap(([k, v]) => ["--" + k, v]),
      "--group-window-ms", values["group-window-ms"], ...(values.profile ? ["--profile"] : []),
      ...(values["thread-profile"] ? ["--thread-profile"] : [])], {
      windowsHide: true, encoding: "utf8", stdio: ["ignore", "ignore", "pipe"],
    });
    process.stderr.write(result.stderr ?? "");
    if (result.error) throw result.error;
    assert.equal(result.status, 0, "Service run failed");
    const directory = result.stderr.match(/Synthetic workload directory ([^\r\n]+)/)?.[1];
    assert(directory);
    const raw = JSON.parse(await readFile(join(directory, "results.json"), "utf8"));
    assert.equal(raw.safetyStop, null);
    assert.equal(raw.activeBackend, "native");
    assert.equal(raw.reopenedBackend, "native");
    labs.push(directory);
  }
}

const evidence = { toolchain: execFileSync("rustc", ["-vV"], { encoding: "utf8" }).trim(),
  transport: "loopback mTLS", runs: [] };
for (const lab of labs) {
  const { binary, resources, telemetry, ...run } = JSON.parse(await readFile(join(lab, "results.json"), "utf8"));
  assert.equal(run.config.backend, "native");
  assert.equal(run.activeBackend, "native");
  assert.equal(run.reopenedBackend, "native");
  assert(telemetry.length && telemetry.every(point => point.storage.backend === "native"));
  const observed = resources.filter(r => Number.isFinite(r.cpu_seconds));
  const first = observed[0], last = observed.at(-1);
  const durationMs = last?.utc_ms - first?.utc_ms;
  const delta = k => Number.isFinite(first?.[k]) && Number.isFinite(last?.[k]) && durationMs > 0
    ? last[k] - first[k] : null;
  const peaks = resources.map(r => r.peak_rss_bytes ?? r.rss_bytes).filter(Number.isFinite);
  // Match process samples to wall time across warmup. Missing or stale RSS
  // cannot support a capacity claim, including on older captures.
  let index = 0;
  function resident(elapsedMs) {
    const utc = run.startedUtcMs + elapsedMs;
    const distance = r => Math.abs(r.utc_ms - utc);
    while (index + 1 < resources.length && distance(resources[index + 1]) <= distance(resources[index])) index++;
    const sample = resources[index];
    return sample && distance(sample) <= 3000 ? sample.rss_bytes ?? null : null;
  }
  const samples = telemetry.map(({ elapsedMs, storage, maintenance, ingest, load, sender }) => ({
    sender,
    busyByLimit: load.busy_by_limit,
    directIngestWaits: load.direct_ingest_waits,
    directIngestTimeouts: load.direct_ingest_timeouts,
    waitingEngineJobs: load.waiting_engine_jobs,
    waitedEngineJobs: load.waited_engine_jobs,
    engineWaitTimeouts: load.engine_wait_timeouts,
    rssBytes: resident(elapsedMs), queuedBatches: load.queued_ingest_batches ?? null, activeIngestBuffers: load.active_ingest_buffers,
    lastIngestUs: ingest.last_ingest_us == null ? null : Number(ingest.last_ingest_us),
    ms: Math.round(elapsedMs), unarchived: Number(storage.unarchived_rows),
    pendingExpiry: Number(storage.pending_expiration), archived: Number(maintenance.archived_observations),
    reclaimed: Number(maintenance.reclaimed_observations), unique: Number(ingest.new_observations),
    compactions: maintenance.compactions == null ? null : Number(maintenance.compactions),
    compacted: maintenance.compacted_observations == null ? null : Number(maintenance.compacted_observations),
    live: Number(storage.live_rows), expired: Number(storage.expired_identities),
    activeSegments: Number(storage.active_segments), retiredSegments: Number(storage.retired_segments),
    archiveBytes: Number(storage.active_archive_bytes), catalogueBytes: Number(storage.journal_file_bytes),
    shmBytes: Number(storage.shm_file_bytes), walBytes: Number(storage.wal_file_bytes),
    requiresRecovery: storage.native_wal?.requires_recovery ?? null,
    nativeWalBytes: storage.native_wal ? Number(storage.native_wal.bytes) : null,
  }));
  const summary = { ...run, lab: basename(lab), executable: basename(binary),
    monitor: { samples: resources.length, durationMs: durationMs || null,
      readStorageBytes: delta("read_storage_bytes"), writeStorageBytes: delta("write_storage_bytes"),
      cpuSeconds: delta("cpu_seconds"), readBytes: delta("read_transfer_bytes"),
      writeBytes: delta("write_transfer_bytes"), peakRssBytes: peaks.length ? Math.max(...peaks) : null },
    samples, maintenance: telemetry.at(-1).maintenance, ingest: telemetry.at(-1).ingest };
  if (run.config.threadProfile) summary.threads = threadProfile(resources);
  if (run.config.profile) {
    summary.profile = JSON.parse(execFileSync(process.execPath, [
      "benchmarks/profile-summary.mjs", join(lab, "loaded.stderr.log"),
    ], { windowsHide: true, encoding: "utf8" }));
  }
  if (target !== null) {
    summary.screen = assess(summary, target);
    console.log("Screen failures", summary.screen.failures);
  }
  evidence.runs.push(summary);
  console.log(summary.lab, run.config.rate, run.uniqueDurablePerSecond.toFixed(1), run.durableAcknowledgementMs.p95,
    run.rawQueryMs.p95, run.unsentScheduledRows, samples.at(-1).unarchived, samples.at(-1).pendingExpiry);
}
await writeFile(values.output, JSON.stringify(evidence, null, 2) + "\n", { flag: "wx" });
