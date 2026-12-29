// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import test from "node:test";
import {resolve, parse} from "node:path";
import {resultsRoot} from "./results-root.mjs";
test("synthetic run and audit use one dedicated results directory", () => {
  const alt=resolve("local fixtures");
  assert.equal(resultsRoot({}),resolve("benchmarks","results"));
  assert.equal(resultsRoot({RUSTYHISTORIAN_BENCHMARK_DIR:alt}),alt);
  for(const path of ["","relative",parse(alt).root,"bad\nname"]) {
    assert.throws(()=>resultsRoot({RUSTYHISTORIAN_BENCHMARK_DIR:path}));
  }
});
