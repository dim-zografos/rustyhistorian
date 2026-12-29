// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { readFile } from "node:fs/promises";

const paths = process.argv.slice(2);
if (paths.length === 0) throw new Error("Provide one or more RustyHistorian benchmark results.json files");
const number = (value, fraction = 0) => Number.isFinite(value)
  ? new Intl.NumberFormat("en-US", { maximumFractionDigits: fraction }).format(value) : "—";
const cell = value => String(value ?? "—").trim().replaceAll("|", "\\|").replaceAll("\n", " ");

function table(headings, rows) {
  const width = headings.length;
  console.log("| " + headings.map(cell).join(" | ") + " |");
  console.log("| " + Array(width).fill("---").join(" | ") + " |");
  for (const row of rows) console.log("| " + row.map(cell).join(" | ") + " |");
  console.log();
}

for (const path of paths) {
  const run = JSON.parse((await readFile(path, "utf8")).replace(/^\uFEFF/, ""));
  console.log("## " + cell(path) + "\n");
  console.log("Executable SHA-256 " + cell(run.binarySha256 ?? run.executableSha256) + ".");
  console.log("Source revision " + cell(run.gitRevision ?? run.sourceRevision ?? run.revision) + ".");
  console.log("Host " + cell(run.host.platform) + " " + cell(run.host.osRelease) + ", " + cell(run.host.cpu) + ".\n");
  if (Array.isArray(run.results)) {
    table(["Backend", "Repeat", "Batch rows", "Group", "Durable/s", "Ack p95 ms", "Bytes/value", "Reopen ms"],
      run.results.map(trial => [trial.backend ?? "unrecorded", trial.repeat, trial.batch_rows, trial.group_batches,
        number(trial.engine_durable_values_s), number(trial.ack_ms?.p95, 1),
        number(trial.logicalStateBytesAfterClose / trial.durable_new, 1), number(trial.reopen_ms, 1)]));
    continue;
  }
  console.log("Active backend " + cell(run.activeBackend ?? "unrecorded") +
    ", reopened backend " + cell(run.reopenedBackend ?? "unrecorded") + ".");
  table(["Offered/s", "Durable/s", "Unsent", "Drain submissions", "Ack p50/p95/p99 ms", "Recovered identities"], [[
    number(run.configuredRowsPerSecond), number(run.uniqueDurablePerSecond), number(run.unsentScheduledRows),
    number(run.drainSubmittedRows), [0.5, 0.95, 0.99].map(rank =>
      number(run.durableAcknowledgementMs?.["p" + Math.round(rank * 100)], 1)).join(" / "),
    number(run.recoveredIdentities),
  ]]);
  const seconds = run.uniqueDurablePerSecondSeries ?? [];
  if (seconds.length > 3) {
    const quarters = Array.from({ length: 4 }, (_, index) => {
      const slice = seconds.slice(Math.floor(seconds.length * index / 4), Math.floor(seconds.length * (index + 1) / 4));
      return slice.reduce((sum, count) => sum + count, 0) / slice.length;
    });
    console.log("Durable observations per second by quarter " + quarters.map(value => number(value)).join(", ") + ".");
  }
  const observed = (run.telemetry ?? []).filter(sample => sample.elapsedMs >= 0);
  if (observed.length) {
    const backlog = observed.map(sample => Number(sample.storage.unarchived_rows));
    console.log("Unarchived observations at the first and final samples " + number(backlog[0]) + " and "
      + number(backlog.at(-1)) + ". Sampled peak " + number(Math.max(...backlog)) + ".");
  }
  const rss = (run.resources ?? []).map(sample => sample.peak_rss_bytes ?? sample.rss_bytes).filter(Number.isFinite);
  if (rss.length) console.log("Peak sampled RSS " + number(Math.max(...rss) / 1024 ** 2, 1) + " MiB.");
  console.log("Ingest errors " + cell(JSON.stringify(run.ingestFailures ?? {})) + ".");
  console.log("History errors " + cell(JSON.stringify(run.queryFailures ?? {})) + ".");
  if (run.safetyStop) console.log("Safety stop " + cell(run.safetyStop) + ".");
  console.log();
}
