// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { createReadStream } from "node:fs";
import { createInterface } from "node:readline";

const log = process.argv[2];
if (!log || process.argv.length !== 3) {
  throw new Error("Usage: node benchmarks/profile-summary.mjs <engine stderr log>");
}

const timings = new Map();
const memory = new Map();
for await (const line of createInterface({ input: createReadStream(log), crlfDelay: Infinity })) {
  const [, unit, stage, amount] = line.match(/(?:rustyhistorian|forgehistorian)-profile(-bytes)?\t([a-z_]+)\t(\d+)$/) ?? [];
  if (!stage) continue;
  const destination = unit ? memory : timings;
  const samples = destination.get(stage) ?? [];
  samples.push(unit ? Number(amount) : Number(amount) / 1e6);
  destination.set(stage, samples);
}
if (timings.size === 0) throw new Error("The log contains no profile timings.");

function summarize(measurements, totals) {
  return Object.fromEntries([...measurements.entries()].sort().map(([stage, samples]) => {
    samples.sort((left, right) => left - right);
    const percentile = rank => samples[Math.ceil(rank * samples.length) - 1];
    return [stage, {
      count: samples.length,
      ...(totals ? { totalMs: samples.reduce((sum, sample) => sum + sample, 0) } : {}),
      p50: percentile(0.5),
      p95: percentile(0.95),
      p99: percentile(0.99),
      max: samples.at(-1),
    }];
  }));
}
console.log(JSON.stringify({
  unit: "milliseconds", stages: summarize(timings, true), arrowBufferBytes: summarize(memory, false),
}, null, 2));
