// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { readdir, lstat } from "node:fs/promises";
import { join } from "node:path";
import assert from "node:assert/strict";

export const GiB = 1024 ** 3;
export function releaseBudget(c) {
  // The operational case has 384,000 nominal rows in the rolling horizon
  // and 67,500 trace slots, both below the high-rate hour's envelope.
  const operational = c.rate === 3200 && c.seconds === 5400 && c.retentionSeconds === 120 &&
    c.batch === 256 && c.archiveMs === 500 && c.seed === 1701 && c.pendingBatches === 32 &&
    c.scheduledLatency === true;
  const target = c.batch === 1024 && c.rate >= 10000 && c.rate <= 32000 &&
    c.seconds > 0 && c.seconds <= 3600 && c.retentionSeconds === 15;
  return (operational || target) && c.backend === "native" && c.processV2 && c.openLoop && !c.profile && c.telemetry &&
    c.workload === "manufacturing" && !c.seedBackupLab && !c.fixture && !c.warmupSeconds &&
    c.historySpanSeconds === 0 && c.history === 8192 && c.tags === 1000 &&
    c.backupAt === c.seconds / 2 && c.backfillSeconds === 3 ? 3 * GiB : null;
}

export function category(path) {
  if (path.startsWith("backups/")) return "backup";
  if (path.startsWith("restored/")) return "restore";
  if (path.startsWith("state/wal/")) return "wal";
  if (path.startsWith("state/catalogue/segments/") || path.startsWith("state/archive/")) return "history";
  if (path.startsWith("state/catalogue/")) return "catalogue";
  return "artifacts";
}

// Sample lengths. An overlapping compaction may unlink a file during inspection.
// Free-space guards are independent of this diagnostic and also see allocation slack.
export function storageSampler(directory) {
  const peak = {samples:0, logicalBytes:0, wal:0, history:0, catalogue:0, backup:0, restore:0, artifacts:0};
  let active;
  async function measure() {
    const totals = {logicalBytes:0, wal:0, history:0, catalogue:0, backup:0, restore:0, artifacts:0};
    const seen = new Set();
    let entries = 0;
    async function walk(relative) {
      for (const entry of await readdir(join(directory,relative), {withFileTypes:true})) {
        assert(++entries <= 32768, "Too many synthetic files");
        const path = relative + entry.name;
        try {
          const info = await lstat(join(directory,path),{bigint:true});
          if (info.isDirectory()) await walk(path + "/");
          else {
            assert(info.isFile(), "Unexpected synthetic file type");
            const id = info.dev + ":" + info.ino;
            if (info.nlink > 1n && seen.has(id)) continue;
            if (info.nlink > 1n) seen.add(id);
            totals[category(path)] += Number(info.size);
            totals.logicalBytes += Number(info.size);
          }
        } catch (error) {
          if (error.code !== "ENOENT") throw error;
        }
      }
    }
    await walk("");
    for (const [k,v] of Object.entries(totals)) peak[k] = Math.max(peak[k],v);
    peak.samples++;
    return totals;
  }
  return { peak, sample: () => active ??= measure().finally(() => {active = undefined;}) };
}
