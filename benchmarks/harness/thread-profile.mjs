// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { readFile, readdir } from "node:fs/promises";

export const threadLimit = 64;

export function readLinuxThread(stat, status, ticks) {
  // Field 2 (comm) can contain spaces and closing parentheses. The suffix starts
  // with field 3. CPU uses fields 14 and 15 and the start time uses field 22.
  const fields = stat.slice(stat.lastIndexOf(")") + 2).trim().split(/\s+/);
  const tid = stat.split(" ", 1)[0];
  const cpuSeconds = (Number(fields[11]) + Number(fields[12])) / ticks;
  if (!/^\d+$/.test(tid) || !/^\d+$/.test(fields[19]) || !Number.isFinite(cpuSeconds) || cpuSeconds < 0) {
    throw new Error("Missing task lifetime or CPU counters");
  }
  const counter = match => match ? Number(match[1]) : null;
  return {
    id: tid + "/" + fields[19], cpuSeconds,
    voluntary: counter(status.match(/^voluntary_ctxt_switches:\s+(\d+)/m)),
    involuntary: counter(status.match(/^nonvoluntary_ctxt_switches:\s+(\d+)/m)),
  };
}

export async function linuxThreads(pid, ticks) {
  const root = "/proc/" + pid + "/task/";
  const ids = await readdir(root);
  const threads = [];
  for (const id of ids.slice(0, threadLimit)) {
    try {
      const [stat, status] = await Promise.all(["stat", "status"].map(key => readFile(root + id + "/" + key, "utf8")));
      threads.push(readLinuxThread(stat, status, ticks));
    } catch {
      // Threads can disappear mid-sample. Preserve coverage counters.
    }
  }
  return { threads, threadCount: ids.length };
}

export function threadProfile(records) {
  const totals = new Map();
  let previous = new Map(), coveredSamples = 0, partialSamples = 0;
  for (const record of records) {
    const current = new Map();
    const rows = record.threads ?? [];
    if (rows.length) coveredSamples++;
    if (rows.length !== record.threadCount) partialSamples++;
    for (const row of rows) {
      if (!Number.isFinite(row.cpuSeconds)) continue;
      current.set(row.id, row);
      const prior = previous.get(row.id);
      if (!prior || row.cpuSeconds < prior.cpuSeconds) continue;
      const total = totals.get(row.id) ?? { id: row.id, intervals: 0, cpuSeconds: 0, voluntary: 0, involuntary: 0 };
      total.intervals++;
      total.cpuSeconds += row.cpuSeconds - prior.cpuSeconds;
      for (const key of ["voluntary", "involuntary"]) {
        if (total[key] !== null && Number.isSafeInteger(prior[key]) && Number.isSafeInteger(row[key])
          && row[key] >= prior[key]) total[key] += row[key] - prior[key];
        else total[key] = null;
      }
      totals.set(row.id, total);
    }
    previous = current;
  }
  const busiest = [...totals.values()].sort((a, b) => b.cpuSeconds - a.cpuSeconds);
  const observedCpuSeconds = busiest.length ? busiest.reduce((sum, t) => sum + t.cpuSeconds, 0) : null;
  return { coveredSamples, partialSamples, observedCpuSeconds, measuredThreads: totals.size, busiest: busiest.slice(0, 16) };
}
