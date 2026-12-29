// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Run "produce" on the originating host, then "verify" against the copied package
// and a fresh local state path on the second host. Never inspect a live installation.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { resolve, join } from "node:path";
import { command, session } from "../benchmarks/sustained-lab.mjs";

const [mode, executable, packagePath, storePath] = process.argv.slice(2);
assert(["produce", "verify"].includes(mode) && storePath,
  "Usage: node tests/native-backup-exchange.mjs produce|verify executable package new-state");
const binary = resolve(executable), root = resolve(packagePath), state = resolve(storePath);
const backup = join(root, "backup");
async function witnessDigest() {
  // This fixture archives three physical writes together, then appends one.
  const witness = await readFile(join(state, "wal", "commits.rhi"));
  assert.equal(witness.length, 48 + 2 * 56);
  assert.equal(witness.toString("ascii", 0, 8), "RHIDX002");
  assert.equal(witness.readBigUInt64LE(8), 1n);
  for (const [offset, segment, sequence] of [[48, 1n, 3n], [104, 2n, 4n]]) {
    assert.equal(witness.readBigUInt64LE(offset), segment);
    assert.equal(witness.readBigUInt64LE(offset + 16), sequence);
    assert.deepEqual(createHash("sha256").update(witness.subarray(offset, offset + 24)).digest(),
      witness.subarray(offset + 24, offset + 56));
  }
  return createHash("sha256").update(witness).digest("hex");
}
const measurement = (event_id, time, value) => ({
  event_id, tag: 1, event_time: { unix_nanos: time, precision: 9, offset_minutes: -180 },
  value: value === null ? null : { type: "unsigned", value: JSON.rawJSON(value) },
  quality: { class: value === null ? "bad" : "uncertain",
    original: { scheme: "synthetic", code: 4294967291, mapping_revision: 2 } },
});
const events = [
  measurement("expired", -1, "1"),
  measurement("archived", 3, "18446744073709551615"),
  measurement("tail", 1, null),
];
const packedEvents = [
  ["negative-zero", "-0.0"], ["subnormal", "5e-324"], ["adjacent", "1.0000000000000002"],
].map(([id, value], i) => ({ ...measurement(id, 7 + i, "0"), tag: 2,
  value: { type: "float", value: JSON.rawJSON(value) } }));
const ingest = events => ({ op: "ingest", batch: { source: 1, epoch: 1, events } });
const correction = { ...ingest([measurement("revision", 3, "25")]), op: "correct",
  expected_sequence: 2, end_ns: 7, reason: "exchange boundary" };
async function reconcile(send) {
  assert.equal(await send({ op: "measurement_backend" }), "native");
  const status = await send({ op: "storage_status" });
  assert.equal(status.expired_identities, 1);
  assert.equal(status.journal_events, 6);
  assert.equal(status.archived_rows, 5);
  await assert.rejects(send(ingest(events)), {engineCode:"outside_retention"});
  const receipts = await send(ingest(events.slice(1)));
  assert(receipts.every(r => r.replayed));
  const tag = await send({ op: "tag", tag: 1 });
  const rows = await send({ op: "raw", version:"original", tag: 1, range: { start_ns: 0 }, max_rows: 8 });
  assert.deepEqual(rows.map(row => row.event.event_id), ["tail", "archived"]);
  assert.equal(rows[1].event.value.value, "18446744073709551615");
  assert.equal(rows[0].event.value, null);
  const retry = await send(correction);
  assert.equal(retry[0].replayed, true);
  const effective = await send({ op:"raw", tag:1, range:{start_ns:0}, max_rows:8 });
  assert.deepEqual(effective.map(r => r.event.event_id), ["tail","revision"]);
  assert.equal(effective[1].event.value.value,25);
  assert.equal(effective[1].operation.revision.last_ns,6);
  assert.equal(effective[1].operation.revision.reason,"exchange boundary");
  assert.deepEqual(effective[1].position, retry[0].position);
  const repeats = await send(ingest(packedEvents));
  assert(repeats.every(r => r.replayed));
  const floats = await send({ op: "raw", tag: 2, range: { start_ns: 0 }, max_rows: 8 });
  assert.equal(floats.length, 3);
  assert.deepEqual(floats.map(r => r.event.event_id), ["negative-zero", "subnormal", "adjacent"]);
  const bits = floats.map(row => {
    const bytes = Buffer.alloc(8);
    assert.equal(row.event.value.type, "float");
    bytes.writeDoubleBE(row.event.value.value);
    return bytes.toString("hex");
  });
  assert.deepEqual(bits, ["8000000000000000", "0000000000000001", "3ff0000000000001"]);
  // JSON.stringify would normalize -0 to 0. Persist its original bits instead.
  for (const [i, row] of floats.entries()) row.event.value = { type: "float", bits: bits[i] };
  return { status, receipts, tag, rows, floats, repeats, effective, retry };
}
if (mode === "produce") {
  await mkdir(root);
  command(binary, ["init", state]);
  const expected = await session(binary, state, async send => {
    await send({ op: "register_source", source: 1, epoch: 1 });
    await send({ op: "create_tag", tag: { id: 1, source: 1, kind: "unsigned" },
      metadata: { name: "Exchange", engineering_unit: "L/s", description: "Δ" } });
    await send({ op: "create_tag", tag: { id: 2, source: 1, kind: "float" },
      metadata: { name: "Binary64", engineering_unit: "V" } });
    await send(ingest(events.slice(0, 2)));
    await send(ingest(packedEvents));
    await send(correction);
    await send({ op: "flush" });
    await send({ op: "advance_retention", retained_from_ns: 0 });
    await send({ op: "reclaim_expired" });
    await send(ingest(events.slice(2)));
    return reconcile(send);
  });
  const report = JSON.parse(command(binary, ["backup", state, backup]));
  const witness = await witnessDigest();
  await writeFile(join(root, "expected.json"), JSON.stringify({ report, expected, witness }), { flag: "wx" });
} else {
  const { report, expected, witness } = JSON.parse(await readFile(join(root, "expected.json"), "utf8"));
  assert.deepEqual(JSON.parse(command(binary, ["restore", backup, state])), report);
  assert.equal(await witnessDigest(), witness);
  assert.deepEqual(await session(binary, state, reconcile), expected);
  assert.equal(await witnessDigest(), witness);
}
console.log(process.platform, mode, "native backup", root);
