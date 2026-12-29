// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from "node:test";
import assert from "node:assert/strict";
import { releaseBudget, category } from "./release-budget.mjs";

const settings = { backend:"native", processV2:true, workload:"manufacturing", rate:32000, seconds:3600,
  tags:1000, batch:1024, retentionSeconds:15, backupAt:1800, history:8192, warmupSeconds:0,
  historySpanSeconds:0, profile:false, openLoop:true, backfillSeconds:3, telemetry:true };

test("only bounded, unprofiled release fixtures may budget on live working set", () => {
  assert.equal(releaseBudget(settings), 3 * 1024 ** 3);
  for (const change of [{rate:32001},{seconds:7200},{batch:512},{profile:true},{tags:2000},
    {history:10000},{backupAt:null},{retentionSeconds:0},{retentionSeconds:120},{seedBackupLab:"other"}]) {
    assert.equal(releaseBudget({...settings,...change}), null);
  }
});
test("private fixture storage categories do not count backup content twice", () => {
  for (const [file, value] of [["backups/backup-midrun/wal/commits.rhi","backup"],
    ["state/wal/commits.rhi","wal"],["state/catalogue/segments/x.parquet","history"],
    ["state/catalogue/forgehistorian.sqlite3-wal","catalogue"],["restored/a.parquet","restore"],
    ["receipt-trace.json","artifacts"]]) assert.equal(category(file),value);
});

test("operational soak budget is limited to the explicit rolling 90-minute profile", () => {
  const operation = { ...settings, rate:3200, seconds:5400, backupAt:2700, retentionSeconds:120,
    batch:256, archiveMs:500, seed:1701, pendingBatches:32, scheduledLatency:true };
  assert.equal(releaseBudget(operation), 3 * 1024 ** 3);
  assert(operation.rate * operation.retentionSeconds <= settings.rate * settings.retentionSeconds);
  assert(operation.rate * operation.seconds / operation.batch <= settings.rate * settings.seconds / settings.batch);
  for (const change of [{rate:3201},{seconds:5401,backupAt:2700.5},{archiveMs:60000},{batch:1024},
    {history:0},{retentionSeconds:121},{backfillSeconds:4},{warmupSeconds:15},{profile:true},
    {tags:2000},{workload:"energy"},{telemetry:false},{seedBackupLab:"other"},{backupAt:0}]) {
    assert.equal(releaseBudget({...operation,...change}), null);
  }
});
