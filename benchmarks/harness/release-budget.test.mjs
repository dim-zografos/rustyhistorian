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

test("daily calendar references count once and only known pairs may enter a stopped copy",async()=>{
  const {mkdtempDisposable,mkdir,link,writeFile}=await import("node:fs/promises");
  const {join}=await import("node:path");
  const {storageSampler}=await import("./release-budget.mjs");
  const {treeBytes}=await import("../sustained-lab.mjs");
  const {inventory}=await import("./storage-cut.mjs");
  await using lab=await mkdtempDisposable(join(process.cwd(),".links-test-"));
  const state=join(lab.path,"state");
  for(const name of ["archive/1970/01","catalogue/segments","wal"])await mkdir(join(state,name),{recursive:true});
  for(const name of ["catalogue/forgehistorian.sqlite3","wal/1.rhw","wal/commits.rhi"])await writeFile(join(state,name),"x");
  const gen=join(state,"catalogue/segments/segment-1-2-0-3-0.parquet");
  await writeFile(gen,"abc");
  await link(gen,join(state,"archive/1970/01/1970-01-01-unsigned.parquet"));
  assert.equal(await treeBytes(state),6);
  const bytes=await storageSampler(lab.path).sample();
  assert.equal(bytes.logicalBytes,6);
  assert.equal(bytes.history,3);
  assert.equal((await inventory(state)).segments,3);
  await link(gen,join(lab.path,"foreign"));
  await assert.rejects(inventory(state));
});
