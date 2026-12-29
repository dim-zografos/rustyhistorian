// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import {isAbsolute, parse, resolve} from "node:path";

// A dedicated parent for fresh synthetic labs, never the state of a server.
export function resultsRoot(env=process.env) {
  const value = env.RUSTYHISTORIAN_BENCHMARK_DIR;
  if (value === undefined) return resolve("benchmarks", "results");
  assert(isAbsolute(value) && !/[\r\n\0]/.test(value), "Expected absolute benchmark directory");
  const path = resolve(value);
  assert.notEqual(path, parse(path).root, "Use a dedicated benchmark directory");
  return path;
}
