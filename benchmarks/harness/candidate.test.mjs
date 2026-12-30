// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { verifyTrial } from './verify-trial.mjs';
import { assess } from './capacity.mjs';
import { releaseBudget,GiB } from './release-budget.mjs';

const screens=[10,20,30].map(k=>JSON.parse(readFileSync(new URL(
  '../evidence/windows-rc1-'+k+'k-screen-2026-12-29.json',import.meta.url),'utf8')).runs[0]);

test('RC diagnostic windows account for delivery but cannot certify sustained performance',()=>{
  const [reference]=screens;
  for (const [i,trial] of screens.entries()) {
    const target=(i+1)*10000;
    assert.equal(trial.version,'rustyhistorian 1.0.0-rc.1');
    assert.equal(trial.binarySha256,reference.binarySha256);
    assert.equal(trial.config.witnessPolicy,'anchored');
    assert.equal(trial.config.seconds,90);
    assert.equal(trial.config.rate,[10800,21400,32000][i]);
    assert.equal(trial.guards.reserveBytes,8*GiB);
    assert(trial.guards.minimumFreeBytes>=trial.guards.reserveBytes);
    assert.equal(releaseBudget(trial.config),trial.liveBudget);
    assert.equal(trial.scheduledRows,trial.uniqueDurable+trial.duplicatesReplayed);
    assert(trial.duplicatesReplayed>0);
    assert(trial.uniqueDurableWithinWindow>=target*90);
    assert.equal(trial.transportAmbiguousUniqueRows,0);
    assert.equal(trial.drainSubmittedRows,0);
    assert.equal(trial.unsentScheduledRows,0);
    assert.deepEqual(assess(trial,target),trial.screen);
    assert.deepEqual(trial.screen.failures,
      ['unprofiled mixed window','raw latency','latest latency','aggregate latency']);
  }
});

test('delivery checks cannot count retries or work finished after the deadline as new durable observations',()=>{
  const trial=structuredClone(screens[2]);
  const failures=()=>assess(trial,30000).failures;
  trial.uniqueDurableWithinWindow=30000*90-1;
  assert(failures().includes('durable rate'));
  trial.drainSubmittedRows=1;
  assert(failures().includes('delivery'));
  trial.reopenedBackend='other';
  assert(failures().includes('journal selection'));
  trial.samples.at(-1).unarchived=trial.config.rate*2+1;
  assert(failures().includes('unarchived backlog'));
});

const evidence = name => JSON.parse(readFileSync(new URL(
  '../evidence/windows-rc1-'+name+'-2026-12-29.json',import.meta.url),'utf8'));

test('RC failed half hour stays failed after successful recovery of the submitted subset',()=>{
  const [failed]=evidence('half').runs;
  const result=verifyTrial(failed,evidence('half-audit'),30000);
  assert.deepEqual(result.failures,['delivery','omitted slots']);
  assert.equal(failed.unsentScheduledRows,14336);
  assert.equal(result.recovered,54219696);
});

test('the 30-minute RC evidence passes full schedule, recovery and settled storage checks',()=>{
  const [run]=evidence('half-repeat').runs;
  const audit=evidence('half-repeat-audit');
  assert.equal(run.windowMs,1800000);
  assert.equal(run.config.scheduledLatency,true);
  assert.equal(run.durableAcknowledgementMs.count,56250);
  assert.equal(run.scheduledRows,57600000);
  assert.equal(run.uniqueDurableWithinWindow,54225000);
  assert.equal(run.duplicatesReplayed,3375000);
  const result=verifyTrial(run,audit,30000);
  assert.deepEqual(result.failures,[]);
  assert.equal(result.recovered,54233192);
  assert.equal(result.retained,432380);
  assert.equal(result.expired,53800812);
  assert.equal(result.settledBytes,3758174);
  assert.equal(result.settledWitnessBytes,104);
  assert.throws(()=>verifyTrial(run,evidence('half-audit'),30000));
});

test('one-hour qualification uses the same executable and workload as the passed 30-minute repeat',()=>{
  const [half]=evidence('half-repeat').runs;
  const [hour]=evidence('hour-repeat').runs;
  const audit=evidence('hour-repeat-audit');
  assert.equal(hour.windowMs,3600000);
  assert.equal(hour.binarySha256,half.binarySha256);
  assert.deepEqual(hour.host,half.host);
  assert.deepEqual(hour.config,{...half.config,seconds:3600,backupAt:1800});
  assert.equal(hour.scheduledRows,115200000);
  assert.equal(hour.scheduledAcknowledgementMs.count,112500);
  assert.equal(hour.uniqueDurableWithinWindow,108450000);
  assert.equal(hour.duplicatesReplayed,6750000);
  assert.equal(hour.guards.reserveBytes,8*GiB);
  assert(hour.guards.minimumFreeBytes>=hour.guards.reserveBytes);
  const check=verifyTrial(hour,audit,30000);
  assert.deepEqual(check.failures,[]);
  assert.equal(check.recovered,108458192);
  assert.equal(check.retained,402320);
  assert.equal(check.expired,108055872);
  assert.equal(check.settledBytes,3521829);
  assert.equal(check.settledWitnessBytes,104);
  assert.equal(evidence('hour-interrupted').qualification,false);
});

test('90-minute operating trial retains its own digest and exact midpoint replay subdivisions',()=>{
  const [run]=evidence('operations').runs;
  const audit=evidence('operations-audit');
  assert.equal(run.windowMs,5400000);
  assert.equal(run.binarySha256,'d280afaa8890ccb491828ed166d37a7a14ea3593acac57a85db133693bc88ef6');
  assert.equal(run.config.rate,3200);
  assert.equal(run.config.retentionSeconds,120);
  assert.equal(run.config.batch,256);
  assert.equal(run.scheduledRows,17280000);
  assert.equal(run.scheduledAcknowledgementMs.count,67500);
  assert.equal(run.uniqueDurableWithinWindow,16267500);
  assert.equal(run.duplicatesReplayed,1012500);
  assert.equal(releaseBudget(run.config),3*GiB);
  assert.equal(run.guards.reserveBytes,8*GiB);
  assert(run.guards.minimumFreeBytes>=run.guards.reserveBytes);
  assert.deepEqual(audit.seedProbeSplits,[255,127,63,31].map(rows=>({cut:33758,sequence:5,rows})));
  assert.equal(audit.backup.visibleRows,363121);
  const check=verifyTrial(run,audit,3000);
  assert.deepEqual(check.failures,[]);
  assert.equal(check.recovered,16275692);
  assert.equal(check.retained,359005);
  assert.equal(check.expired,15916687);
  assert.equal(check.settledBytes,3798125);
  assert.equal(check.settledWitnessBytes,104);
});

const packagedDigest='d280afaa8890ccb491828ed166d37a7a14ea3593acac57a85db133693bc88ef6';

test('package diagnostics preserve the initial late dispatch even though every row was eventually sent',()=>{
  for (const stage of ['screen','screen-repeat']) {
    for (const k of [10,20,30]) {
      const [run]=evidence('package-'+stage+'-'+k+'k').runs;
      const late=stage==='screen' && k===30;
      assert.equal(run.windowMs,90000);
      assert.equal(run.binarySha256,packagedDigest);
      assert.equal(run.drainSubmittedRows,late?512:0);
      assert.equal(run.unsentScheduledRows,0);
      assert.equal(run.scheduledRows,run.uniqueDurable+run.duplicatesReplayed);
      const screen=assess(run,k*1000);
      assert.deepEqual(screen,run.screen);
      assert.equal(screen.failures.includes('delivery'),late);
      assert(screen.failures.includes('unprofiled mixed window'));
    }
  }
});

test('half-hour package qualification excludes late acknowledgements and reconciles every submitted batch',()=>{
  const [run]=evidence('package-half').runs;
  const audit=evidence('package-half-audit');
  assert.equal(run.binarySha256,packagedDigest);
  assert.equal(run.windowMs,1800000);
  assert.equal(run.scheduledRows,57600000);
  assert.equal(run.scheduledAcknowledgementMs.count,56250);
  assert.equal(run.uniqueDurableWithinWindow,54224036);
  assert.equal(run.uniqueDurable-run.uniqueDurableWithinWindow,964);
  assert.equal(run.duplicatesReplayed,3375000);
  const check=verifyTrial(run,audit,30000);
  assert.deepEqual(check.failures,[]);
  assert.equal(check.recovered,54233192);
  assert.equal(check.retained,437744);
  assert.equal(check.expired,53795448);
  assert.equal(check.settledBytes,3796671);
  assert.equal(check.settledWitnessBytes,104);
  assert.equal(audit.storageTrial.operations.orphanBytes,26384);
});

test('only the uninterrupted hour on the half-hour package and workload qualifies',()=>{
  const interrupted=evidence('package-hour-interrupted');
  assert.equal(interrupted.qualification,false);
  assert.equal(interrupted.binarySha256,packagedDigest);
  assert.equal(interrupted.reopened.visible,451084);
  const [prior]=evidence('package-half').runs;
  const [run]=evidence('package-hour').runs;
  const audit=evidence('package-hour-audit');
  assert.equal(run.binarySha256,packagedDigest);
  assert.deepEqual(run.host,prior.host);
  assert.deepEqual(run.config,{...prior.config,seconds:3600,backupAt:1800});
  assert.equal(run.windowMs,3600000);
  assert.equal(run.scheduledRows,115200000);
  assert.equal(run.scheduledAcknowledgementMs.count,112500);
  assert.equal(run.uniqueDurableWithinWindow,108449036);
  assert.equal(run.uniqueDurable,108450000);
  assert.equal(run.duplicatesReplayed,6750000);
  assert.equal(run.unsentScheduledRows,0);
  assert.equal(run.drainSubmittedRows,0);
  assert.equal(run.guards.reserveBytes,8*GiB);
  assert(run.guards.minimumFreeBytes>=run.guards.reserveBytes);
  assert.deepEqual(audit.seedProbeSplits,[]);
  assert.equal(audit.backup.visibleRows,470124);
  const check=verifyTrial(run,audit,30000);
  assert.deepEqual(check.failures,[]);
  assert.equal(check.recovered,108458192);
  assert.equal(check.retained,404692);
  assert.equal(check.expired,108053500);
  assert.equal(check.settledBytes,3559575);
  assert.equal(check.settledWitnessBytes,104);
});

const rc2 = name => JSON.parse(readFileSync(new URL(
  '../evidence/windows-rc2-' + name + '-2026-12-30.json', import.meta.url), 'utf8'));
const rc2Digest = '7866b1b0c613e3aecea0e08d4913788ed9319d9f3b3ebb96b539766e5406770b';

test('RC2 preserves the failed expiry measurement and the unchanged bounds', () => {
  const [failed] = rc2('9c2b55a-half').runs;
  const [brief] = rc2('854da53-screen-30k').runs;
  assert.deepEqual(verifyTrial(failed, rc2('9c2b55a-half-audit'), 30000).failures, ['pendingExpiry backlog']);
  assert.equal(brief.binarySha256, rc2Digest);
  assert(assess(brief, 30000).failures.includes('pendingExpiry backlog'));
  assert(assess(brief, 30000).failures.includes('unprofiled mixed window'));
});

test('both sustained RC2 captures bind the same executable, workload and independent audits', () => {
  const [base] = rc2('9c2b55a-half').runs;
  for (const [phase, seconds, visible, bytes] of [
    ['half', 1800, 432874, 2598434], ['hour', 3600, 421359, 2526484]
  ]) {
    const name = '854da53-' + phase;
    const [run] = rc2(name).runs;
    assert.equal(run.binarySha256, rc2Digest);
    assert.deepEqual(run.config, { ...base.config, seconds, backupAt: seconds / 2 });
    assert.equal(run.windowMs, 1000 * seconds);
    assert.equal(run.scheduledRows, 32000 * seconds);
    assert.equal(run.uniqueDurable, 30125 * seconds);
    assert.equal(run.duplicatesReplayed, 1875 * seconds);
    assert.equal(run.uniqueDurable - run.uniqueDurableWithinWindow, 964);
    assert.equal(run.guards.reserveBytes, 8 * GiB);
    assert(run.guards.minimumFreeBytes >= run.guards.reserveBytes);
    const audit = rc2(name + '-audit');
    assert.equal(audit.auditRevision, run.gitRevision);
    const check = verifyTrial(run, audit, 30000);
    assert.deepEqual(check.failures, []);
    assert.equal(check.recovered, 8192 + run.uniqueDurable);
    assert.equal(check.retained, visible);
    assert.equal(check.settledBytes, bytes);
    assert.equal(check.settledWitnessBytes, 104);
  }
});

test('retained text exceeded one GiB before and after the late replacement on the same RC2 build', () => {
  const r = rc2('854da53-daily-text');
  assert.equal(r.binarySha256, rc2Digest);
  assert.equal(r.backend, 'native');
  assert.equal(r.retention, 'disabled');
  assert.equal(r.rows, r.checkpoints * r.batch * 2 + 1);
  assert(r.bytes.minimumFree >= 8 * GiB);
  assert(r.bytes.initial > GiB && r.bytes.replacement > GiB);
  assert.match(r.archiveSha256, /^[0-9a-f]{64}$/);
});
