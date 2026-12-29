// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { verifyTrial } from './verify-trial.mjs';
import { releaseBudget, GiB } from './release-budget.mjs';

const read = name => JSON.parse(readFileSync(new URL(
  '../evidence/windows-rc1-branded-'+name+'-2026-12-29.json', import.meta.url), 'utf8'));
const binary = 'b5329782522db6d4a6c072f158df9f7ef875c650e2c900db7398d88b1922f1b2';
const trial = name => {
  const [r] = read(name).runs;
  assert.equal(r.binarySha256,binary);
  assert.equal(r.activeBackend,'native');
  assert.equal(r.reopenedBackend,'native');
  assert.equal(r.guards.reserveBytes,8*GiB);
  assert(r.guards.minimumFreeBytes>=r.guards.reserveBytes);
  assert.equal(releaseBudget(r.config),3*GiB);
  assert.equal(r.liveBudget,3*GiB);
  assert.equal(r.unsentScheduledRows,0);
  assert.equal(r.drainSubmittedRows,0);
  assert.equal(r.transportAmbiguousUniqueRows,0);
  assert.equal(r.transmittedRows,r.scheduledRows);
  assert.equal(r.scheduledRows,r.uniqueDurable+r.duplicatesReplayed);
  assert.equal(r.recoveredIdentities,8192+r.uniqueDurable);
  assert.equal(r.onlineBackup.restoredBackend,'native');
  return r;
};

test('the branded release screens account for delivery but cannot certify sustained throughput',()=>{
  for (const k of [10,20,30]) {
    const run=trial('screen-'+k+'k');
    assert.equal(run.windowMs,90000);
    assert(run.uniqueDurableWithinWindow>=k*1000*90);
    assert(run.screen.failures.includes('unprofiled mixed window'));
  }
});

test('both sustained windows reconcile the branded binary, recovery and settled retained bytes',()=>{
  for (const [name,seconds] of [['half',1800],['hour',3600]]) {
    const run=trial(name);
    assert.equal(run.windowMs,seconds*1000);
    assert.equal(run.config.tags,1000);
    assert.equal(run.config.retentionSeconds,15);
    assert.equal(run.scheduledRows,32000*seconds);
    assert.equal(run.duplicatesReplayed,1875*seconds);
    const result=verifyTrial(run,read(name+'-audit'),30000);
    assert.deepEqual(result.failures,[]);
    assert.equal(result.inWindowRate,run.uniqueDurableWithinWindow/seconds);
    assert.equal(result.retained+result.expired,result.recovered);
    assert.equal(result.totalBytesPerRetained,result.settledBytes/result.retained);
    assert.equal(result.settledWitnessBytes,104);
  }
});
