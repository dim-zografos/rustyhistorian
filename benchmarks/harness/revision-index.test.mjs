// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";
import { compareIndexes } from "./revision-index.mjs";

test("both candidate indexes preserve captured sequences, overlap and nanoseconds", () => {
  const result = compareIndexes(4, 2);
  assert.equal(result.rows, 512);
  assert.deepEqual(result.probes.map(p => p.rows), [256, 4, 2, 1, 1, 0]);
  assert(result.layouts.every(l => l.indexBytes > 0));
  for (const probe of result.probes) {
    assert.equal(probe.original.length, 2);
    assert.equal(probe.covering.length, 2);
  }
  assert.throws(() => compareIndexes(257, 1));
  assert.throws(() => compareIndexes(4, 0));
});
