// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync } from "node:fs";
import { verifyTrial } from "./verify-trial.mjs";

const evidence = name => JSON.parse(readFileSync(new URL("../evidence/windows-native-" + name +
  "-1800s-2026-12-28.json", import.meta.url), "utf8"));

test("a full recovery audit cannot turn a refused request into a delivery pass", () => {
  const run = evidence("traced").runs[0];
  const audit = evidence("storage-traced");
  assert.deepEqual(verifyTrial(run, audit, 1000).failures, ["errors", "delivery", "omitted slots"]);
});

test("settled state must account for the original witness, receipts and every retained byte", () => {
  const run = evidence("traced").runs[0];
  const audit = evidence("storage-traced");
  for (const change of [
    x => x.receiptTraceSha256 = "f".repeat(64),
    x => x.binarySha256 = "0".repeat(64),
    x => x.origin = "reconstructed",
    x => x.backup.identities--,
    x => x.recovered.prefixSha256 = "0".repeat(64),
    x => x.storageTrial.verified.visibleRows++,
    x => x.storageTrial.before.totalBytes--,
    x => x.storageTrial.compacted.rows.expired--,
    x => x.storageTrial.compacted.files.witness -= 56,
    x => x.storageTrial.compacted.receiptIndexes--,
    x => x.storageTrial.drained.files.walData++,
    x => x.storageTrial.drained.files.segments++,
  ]) {
    const changed = structuredClone(audit);
    change(changed);
    assert.throws(() => verifyTrial(run, changed, 1000), change.toString());
  }
});

test("reclaimed witness must retain exactly the header and the last frontier", () => {
  const run = evidence("traced").runs[0];
  const audit = evidence("storage-traced");
  run.config.witnessPolicy="anchored";
  audit.storageTrial.witnessPolicy="anchored";
  // Marking an old unchanged witness as reclaimed must fail, even though its
  // byte counts and internal ledger add up.
  assert.throws(()=>verifyTrial(run,audit,1000),/witness/);
});

test("the complete database ratio excludes expired observations from its denominator", () => {
  const load = part => JSON.parse(readFileSync(new URL("../evidence/windows-v7-soak-" +
    part + "1800s-2026-12-28.json", import.meta.url), "utf8"));
  const trial = verifyTrial(load("").runs[0], load("audit-"), 1000);
  assert.equal(trial.totalBytesPerRetained, 1362561 / 30655);
  assert(trial.totalBytesPerRetained > trial.totalBytesPerIdentity);
});
