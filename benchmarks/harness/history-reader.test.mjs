// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { runInNewContext } from "node:vm";

// Exercise the pure presentation functions from the same script shipped by the server.
const script = new URL("../../crates/rustyhistorian/src/https/console/history.js", import.meta.url);
const code = await readFile(script, "utf8");
const { formatNs, groups, valueText, interval } = runInNewContext(code +
  "\n({ formatNs, groups, valueText, interval })", {});

test("reader keeps signed UTC nanoseconds, signed zero, NULL and large integer text", () => {
  assert.equal(formatNs("-1"), "1969-12-31 23:59:59.999999999");
  assert.equal(formatNs("1"), "1970-01-01 00:00:00.000000001");
  assert.equal(valueText({ type: "float", value: -0 }), "-0");
  assert.equal(valueText(null), "NULL");
  assert.equal(valueText({ type: "text", value: "NULL" }), '"NULL"');
  assert.equal(valueText({ type: "unsigned", value: "18446744073709551615" }), "18446744073709551615");
  assert.throws(() => interval("0","9223372036854775808"));
  assert.throws(() => interval("9","8"));
});

test("reader groups same-time occurrences without rounding the next nanosecond", () => {
  const row = (time, sequence) => ({ event: { event_time: { unix_nanos: time } }, position: { sequence, row: 0 } });
  const a = row("1777777777000000000", "1"), b = row("1777777777000000000", "2");
  const c = row("1777777777000000001", "3");
  const merged = groups({ original: [a,b,c], latest: [c] });
  assert.equal(merged.length, 2);
  assert.equal(merged[0].original.length, 2);
  assert.equal(merged[0].latest.length, 0);
  assert.equal(merged[0].changed, true);
  assert.equal(merged[1].changed, false);
  assert.doesNotMatch(code, /innerHTML|insertAdjacentHTML|document\.write|\/v2\/history\/write/);
});
