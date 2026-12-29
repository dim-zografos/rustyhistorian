// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// A necessary screen for mixed-load trials. Even a pass needs longer repetitions,
// a verified resource envelope and an independent VTQ audit before qualification.
export function assess(run, targetRate) {
  const failures = [];
  const require = (condition, name) => { if (!condition) failures.push(name); };
  const nonnegative = n => Number.isFinite(n) && n >= 0;
  const { config, maintenance, monitor, samples, windowMs } = run;
  const actual = 1000 * run.uniqueDurableWithinWindow / windowMs;
  if (config.retryReset) {
    const t = run.transport;
    require(t && [t.retrySuccess, t.priorCommits, t.retryRows, t.wireRows].every(n => Number.isSafeInteger(n) && n >= 0)
      && t.resets?.total === t.retrySuccess && t.priorCommits <= t.retrySuccess
      && t.retryRows >= t.retrySuccess && t.retryRows <= run.transmittedRows
      && (t.retrySuccess > 0) === (t.retryRows > 0) && t.wireRows === run.transmittedRows + t.retryRows,
      "transport retries");
  }
  require(config.backend === "native" && run.activeBackend === "native" && run.reopenedBackend === "native", "journal selection");
  require(Number.isSafeInteger(targetRate) && targetRate > 0 && targetRate <= config.rate
    && Number.isFinite(actual) && actual >= targetRate, "durable rate");
  require(windowMs >= 900000 && config.openLoop && !config.profile && config.retentionSeconds > 0,
    "unprofiled mixed window");
  require(run.safetyStop === null && [run.ingestFailures, run.queryFailures, run.telemetryFailures]
    .every(map => map && Object.keys(map).length === 0)
    && maintenance.archive_errors === "0" && maintenance.maintenance_errors === "0", "errors");
  require(run.scheduler?.overflowSlots === 0 && run.scheduler.unofferedSlots === 0
    && run.scheduler.cancelledQueuedSlots === 0 && run.unsentScheduledRows === 0 && run.drainSubmittedRows === 0 && run.transportAmbiguousUniqueRows === 0
    && run.scheduledRows === config.rate * windowMs / 1000 && run.scheduledRows === run.transmittedRows
    && run.transmittedRows === run.uniqueDurable + run.duplicatesReplayed && run.uniqueDurableWithinWindow <= run.uniqueDurable,
    "delivery");
  require(run.recoveredIdentities === run.seeded.journal_events + (run.seeded.expired_identities ?? 0)
    + (run.warmup?.uniqueDurable ?? 0) + run.uniqueDurable
    && run.checkedHistoricalRows > 0 && run.replayedRows > 0, "restart reconciliation");
  if (config.backupAt) {
    const b = run.onlineBackup;
    require(b?.completed && b.restoredBackend === "native" && b.checkedRows > 0 && b.replayedRows > 0
      && b.identities > 0 && nonnegative(b.restoreMs) && nonnegative(b.elapsedMs)
      && b.requestedAtMs >= config.backupAt * 1000 - 2 && b.requestedAtMs + b.elapsedMs <= windowMs,
      "online backup");
  }
  const bounded = (latency, p95, p99) => latency?.count >= 100 && nonnegative(latency.p99) && nonnegative(latency.p95)
    && latency.p95 <= p95 && latency.p99 >= latency.p95 && latency.p99 <= p99;
  require(bounded(run.durableAcknowledgementMs, 250, 500), "ack latency");
  if (config.scheduledLatency) {
    require(bounded(run.scheduledAcknowledgementMs, 250, 500)
      && run.scheduledAcknowledgementMs.count === run.durableAcknowledgementMs?.count, "scheduled ack latency");
  }
  for (const mode of ["raw", "latest", "aggregate"]) {
    require(bounded(run.historyQueries[mode]?.latencyMs, 500, 1000), mode + " latency");
  }
  require(nonnegative(monitor.cpuSeconds) && monitor.durationMs >= windowMs * 0.95
    && monitor.peakRssBytes > 0 && monitor.peakRssBytes <= config.rssMiB * 1024 ** 2, "resource coverage");
  require(samples.every(s => s.requiresRecovery === false), "native writer recovery state");
  require(samples.length > 1 && Math.abs(samples[0].ms) <= 12000 && Math.abs(samples.at(-1).ms - windowMs) <= 12000
    && samples.every((s, i) => (i === 0 || (s.ms > samples[i - 1].ms && s.ms - samples[i - 1].ms <= 12000))
      && s.rssBytes > 0 && s.rssBytes <= monitor.peakRssBytes && nonnegative(s.queuedBatches)
      && nonnegative(s.unarchived) && nonnegative(s.pendingExpiry)), "telemetry coverage");
  require(Number(maintenance.compactions) > 0 && Number(maintenance.reclaimed_observations) > 0
    && samples.at(-1)?.archived > samples[0]?.archived, "active maintenance");
  const width = Math.max(1, Math.floor(samples.length / 5));
  const growth = key => {
    const mean = points => points.reduce((sum, s) => sum + s[key], 0) / points.length;
    return mean(samples.slice(-width)) - mean(samples.slice(0, width));
  };
  const changes = Object.fromEntries(["unarchived", "pendingExpiry", "rssBytes", "queuedBatches"].map(k => [k, growth(k)]));
  for (const [key, seconds] of [["unarchived", 2], ["pendingExpiry", 3]]) {
    require(changes[key] <= config.rate / 2 && samples.every(s => s[key] <= config.rate * seconds), key + " backlog");
  }
  require(changes.queuedBatches <= 1, "queue growth");
  require(changes.rssBytes <= 64 * 1024 ** 2, "memory growth");
  return { targetRate, inWindowRate: actual, changes, failures };
}
