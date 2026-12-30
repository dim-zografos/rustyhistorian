// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from "node:test";
import assert from "node:assert/strict";
import { resolve } from "node:path";
import { session } from "../sustained-lab.mjs";

test("the large fixture stops before opening a child after the volume guard trips", async () => {
  const reason = new Error("reserve");
  const signal = AbortSignal.abort(reason);
  await assert.rejects(session(resolve("no-such-fixture-binary"), "fixture", assert.fail, { signal }),
    error => error === reason);
});

test("local response deadlines must be positive bounded integer milliseconds", async () => {
  for (const timeoutMs of [0, -1, 0.1, NaN, 600_001]) {
    await assert.rejects(session(resolve("no-such-fixture-binary"), "fixture", assert.fail, { timeoutMs }),
      /Invalid local session deadline/);
  }
});
