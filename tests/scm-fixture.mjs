// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { command, createClient, provisionTls, session } from "../benchmarks/sustained-lab.mjs";

const [action, lab, port, binary, openssl] = process.argv.slice(2);
const address = "127.0.0.1:" + port;
const offline = action === "prepare" || action === "reopen";
assert(/^\d+$/.test(port) && Number(port) >= (offline ? 0 : 1) && Number(port) < 65536);
const state = join(lab, "state");
const event = {
  tag: "8", event_id: "scm-fixture", event_time: { unix_nanos: "4", precision: 9, offset_minutes: null },
  value: { type: "unsigned", value: "18446744073709551615" },
  quality: { class: "uncertain", original: { scheme: "fixture", code: 4_294_967_291, mapping_revision: 1 } },
};

if (action === "prepare") {
  const backend = process.env.RUSTYHISTORIAN_LAB_BACKEND ?? "native";
  assert.equal(backend, "native");
  await provisionTls(lab, [8], 1000, 0, openssl, address, { backend, telemetry: true });
  command(binary, ["init", state]);
  await session(binary, state, async send => {
    assert.equal(await send({ op: "measurement_backend" }), backend);
    await send({ op: "register_source", source: 1, epoch: 1 });
    await send({ op: "register_tag", tag: { id: 8, source: 1, kind: "unsigned" } });
  });
} else if (action === "write" || action === "verify") {
  const monitor = await createClient(lab, "operator", 1, 10_000);
  const collector = await createClient(lab, "collector", 1, 10_000);
  const reader = await createClient(lab, "reader", 1, 10_000);
  try {
    const written = await collector.post(address, "/v2/ingest", { source: "1", epoch: "1", events: [event] });
    assert.equal(written.status, 200);
    const [receipt] = written.data.receipts;
    if (action === "write") {
      assert.equal(receipt.replayed, false);
      await writeFile(join(lab, "receipt.json"), JSON.stringify(receipt), { flag: "wx" });
    } else {
      const original = JSON.parse(await readFile(join(lab, "receipt.json"), "utf8"));
      assert.deepEqual(receipt, { ...original, replayed: true });
      const queried = await reader.post(address, "/v2/history/query", {
        mode: "raw", tag: "8", range: { start_ns: "0", end_ns: "5" }, max_rows: 2,
      });
      assert.equal(queried.status, 200);
      assert.equal(queried.data.rows.length, 1);
      const [row] = queried.data.rows;
      assert.deepEqual(row.event, event);
      assert.deepEqual(row.position, receipt.position);
      assert.equal(row.received_ns, receipt.received_ns);
      await writeFile(join(lab, "recovered.json"), JSON.stringify(row), { flag: "wx" });
    }
    const status = await monitor.get(address, "/v2/operations/status");
    assert.equal(status.status, 200);
    assert.equal(status.data.storage.backend, "native");
    assert.equal(status.data.storage.native_wal.requires_recovery, false);
    assert.equal(status.data.storage.live_rows, "1");
    assert.equal(status.data.ingest.new_observations, action === "write" ? "1" : "0");
    assert.equal(status.data.ingest.replayed_observations, action === "write" ? "0" : "1");
    await writeFile(join(lab, action + "-status.json"), JSON.stringify(status.data), { flag: "wx" });
  } finally {
    monitor.close();
    collector.close();
    reader.close();
  }
} else if (action === "reopen") {
  const config = JSON.parse(await readFile(join(lab, "server.json"), "utf8"));
  const recovered = await session(binary, state, async send => {
    assert.equal(await send({ op: "measurement_backend" }), "native");
    return send({ op: "event", source: 1, epoch: 1, event_id: event.event_id });
  });
  assert.equal(recovered.event.value.value, event.value.value);
  assert.equal(recovered.event.quality.original.code, event.quality.original.code);
} else {
  throw new Error("Unrecognized SCM fixture operation");
}
