// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Run the Windows fixture client against two disposable foreground processes.
// This never registers, inspects, stops or qualifies an installed service.
import assert from "node:assert/strict";
import { mkdtemp, readFile, unlink } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { certificateNames, command, createClient, session, start } from "../benchmarks/sustained-lab.mjs";
import { inspectReceipts, sendBatch } from "../benchmarks/harness/reset.mjs";

const [executable, openssl = "openssl"] = process.argv.slice(2);
assert(executable, "Supply the local executable and optionally OpenSSL");
const binary = resolve(executable);
const backend = process.env.RUSTYHISTORIAN_LAB_BACKEND ?? "native";
assert.equal(backend, "native");
const client = fileURLToPath(new URL("scm-fixture.mjs", import.meta.url));
const lab = await mkdtemp(join(tmpdir(), "rustyhistorian-client-"));
// Isolated client fault only. Drop a successful reply before the scheduler
// sees it, then check the retried receipt against the real restored VTQ.
async function lostReply() {
  const state = join(lab, "state");
  const recovered = JSON.parse(await readFile(join(lab, "recovered.json"), "utf8"));
  const event = { ...recovered.event, event_id: "lost-reply",
    event_time: { ...recovered.event.event_time, unix_nanos: "7" } };
  const batch = { source: "1", epoch: "1", events: [event, event] };
  const collector = await createClient(lab, "collector", 1, 10000);
  const service = await start(binary, lab, state, "retry.log", false);
  let original;
  try {
    let retries = 0;
    const retried = await sendBatch(batch, async (input, budget) => {
      const reply = await collector.post(service.address, "/v2/ingest", input, budget);
      assert.equal(reply.status, 200);
      if (original) return reply;
      original = reply.data.receipts;
      inspectReceipts(batch, original, false);
      throw Object.assign(new Error("synthetic dropped response"), { code: "ECONNRESET" });
    }, performance.now() + 10000, () => { retries++; });
    assert.equal(retries, 1);
    assert.deepEqual(retried.data.receipts, original.map(r => ({ ...r, replayed: true })));
    assert.deepEqual(inspectReceipts(batch, retried.data.receipts, true),
      { sequence: original[0].position.sequence, unique: 1, duplicates: 1, recovered: true });
  } finally {
    collector.close();
    await service.terminate();
  }
  await session(binary, state, async send => {
    assert.equal(await send({ op: "measurement_backend" }), "native");
    const rows = await send({ op: "raw", version: "original", tag: 8, range: { start_ns: 7 }, max_rows: 4 });
    assert.equal(rows.length, 1);
    assert.equal(rows[0].received_ns, original[0].received_ns);
    assert.equal(String(rows[0].position.sequence), original[0].position.sequence);
    assert.equal(rows[0].event.event_id, event.event_id);
    assert.equal(rows[0].event.event_time.unix_nanos, 7);
    assert.deepEqual(rows[0].event.quality, event.quality);
    assert.deepEqual(rows[0].event.value, event.value);
  });
}
const run = (action, port) => command(process.execPath, [client, action, lab, port, binary, openssl], { timeout: 60000 });
try {
  run("prepare", "0");
  for (const action of ["write", "verify"]) {
    const service = await start(binary, lab, join(lab, "state"), action + ".log", false);
    try {
      assert.equal(service.backend, backend);
      run(action, service.address.split(":").at(-1));
      const observed = JSON.parse(await readFile(join(lab, action + "-status.json"), "utf8"));
      assert.equal(observed.storage.backend, backend);
      assert.equal(observed.storage.live_rows, "1");
      assert.equal(observed.ingest.new_observations, action === "write" ? "1" : "0");
      assert.equal(observed.ingest.replayed_observations, action === "write" ? "0" : "1");
    } finally {
      await service.terminate();
    }
  }
  run("reopen", "0");
  await lostReply();
  console.log(process.platform, backend, "foreground service fixture passed", lab);
} finally {
  for (const name of [...certificateNames, "operator"]) {
    await unlink(join(lab, name + ".key")).catch(error => {
      if (error.code !== "ENOENT") throw error;
    });
  }
}
