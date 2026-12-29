// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Join a timed matrix capture and an independent offline --storage audit.
// An audit proves what survived, not that every scheduled request succeeded.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { assess } from "./capacity.mjs";
import { summarizeStorage } from "./storage-accounting.mjs";

export function verifyTrial(run, audit, targetRate) {
  const screen = assess(run, targetRate);
  assert.equal(audit.origin, "client");
  assert.equal(audit.backend, "native");
  assert.equal(audit.lab, run.lab);
  for (const k of ["binarySha256", "receiptTraceSha256"]) {
    assert.match(audit[k], /^[a-f0-9]{64}$/);
    assert.equal(audit[k], run[k]);
  }
  const { backup, recovered, storageTrial: trial } = audit;
  assert.equal(backup.identities, run.onlineBackup.identities);
  assert.equal(backup.committedSequence, Number(run.onlineBackup.committed_sequence));
  assert.equal(recovered.committedSequence, run.storage.committed_sequence);
  assert.equal(recovered.identities, run.recoveredIdentities);
  assert.equal(recovered.retryAttempts, run.duplicatesReplayed);
  assert.equal(recovered.expiredIdentities, run.storage.expired_identities);
  assert.equal(recovered.retainedFromNs, String(run.storage.retained_from_ns));
  assert.equal(recovered.tags, run.config.tags);
  assert.equal(backup.tags, recovered.tags);
  assert.equal(backup.tagSha256, recovered.tagSha256);
  assert.equal(backup.receiptGroupsSha256, recovered.prefixSha256);
  assert.deepEqual(trial.verified, { ...recovered, expiredIdentities: recovered.beforeCutoff });
  assert.equal(trial.before.totalBytes, run.stateBytesAfterRecovery);
  assert.equal(trial.before.rows.archived, run.storage.archived_rows);
  assert.equal(trial.before.activeSegmentBytes, run.storage.active_archive_bytes);
  assert.equal(recovered.visibleRows + recovered.beforeCutoff, recovered.identities);
  for (const step of [trial.before, trial.drained, trial.compacted]) {
    const { rows, files, btrees, activeSegmentBytes } = step;
    assert.equal(rows.identities, recovered.identities);
    assert.equal(rows.visible, recovered.visibleRows);
    const status = { journal_events: rows.live, expired_identities: rows.expired,
      archived_rows: rows.archived, active_archive_bytes: activeSegmentBytes };
    const ledger = summarizeStorage({ status, visibleRows: recovered.visibleRows, files, btrees });
    for (const key of Object.keys(ledger)) assert.deepEqual(step[key], ledger[key], key);
    if (step === trial.before) {
      assert.equal(rows.expired, recovered.expiredIdentities);
      assert.equal(step.inactiveSegmentBytes, step.retiredCatalogBytes + trial.operations.orphanBytes);
      continue;
    }
    assert.equal(rows.expired, recovered.beforeCutoff);
    assert.equal(rows.archived, recovered.visibleRows);
    assert.equal(step.retiredCatalogBytes, 0);
    assert.equal(step.inactiveSegmentBytes, 0);
    assert.equal(files.walData, 48);
    assert.equal(trial.witnessPolicy, run.config.witnessPolicy, "witness policy mismatch");
    if (trial.witnessPolicy === "anchored") {
      assert.equal(files.witness, recovered.committedSequence ? 104 : 48, "settled witness");
      assert(files.witness <= trial.before.files.witness);
    } else {
      assert.equal(trial.witnessPolicy, undefined, "unknown witness policy");
      assert.equal(files.witness, trial.before.files.witness);
    }
  }
  if (audit.omittedSlots !== 0) screen.failures.push("omitted slots");
  return { ...screen, recovered: recovered.identities, retained: recovered.visibleRows,
    expired: recovered.beforeCutoff, settledBytes: trial.compacted.totalBytes,
    archiveBytesPerRow: trial.compacted.bytesPer.archivedRow,
    totalBytesPerRetained: trial.compacted.bytesPer.totalPerVisible,
    settledWitnessBytes: trial.compacted.files.witness,
    totalBytesPerIdentity: trial.compacted.bytesPer.totalPerIdentity };
}

if (import.meta.main) {
  const [matrix, audit, target, ...extra] = process.argv.slice(2);
  assert(matrix && audit && target && !extra.length, "Supply the matrix, storage audit and durable rate target");
  const read = path => JSON.parse(readFileSync(path, "utf8"));
  const { runs } = read(matrix);
  assert.equal(runs.length, 1);
  const result = verifyTrial(runs[0], read(audit), Number(target));
  console.log(JSON.stringify(result, null, 2));
  if (result.failures.length) process.exitCode = 1;
}
