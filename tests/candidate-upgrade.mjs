// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Trusted foreground binaries only. Never open a live installation or downgrade its store.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { mkdtempDisposable, realpath, statfs } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { command, session } from "../benchmarks/sustained-lab.mjs";

const [oldPath, newPath, privateRoot, ...extra] = process.argv.slice(2);
assert(privateRoot && !extra.length, "Supply RC1, RC2 and an existing private lab directory");
process.umask(0o077);
const [old, candidate, root] = await Promise.all([oldPath, newPath, privateRoot].map(p => realpath(p)));
assert.notEqual(old, candidate);
const volume = await statfs(root);
assert(volume.bavail * volume.bsize >= 9 * 1024 ** 3, "Preserve the 8 GiB reserve and fixture headroom");

async function identify(binary, version) {
  assert.equal(command(binary, ["--version"]), "rustyhistorian 1.0.0-rc." + version);
  const hash = createHash("sha256");
  for await (const block of createReadStream(binary)) hash.update(block);
  return hash.digest("hex");
}
const rc1 = await identify(old, 1);
const rc2 = await identify(candidate, 2);
await using lab = await mkdtempDisposable(join(root, "upgrade-"));
const path = name => join(lab.path, name);
const exchange = fileURLToPath(new URL("./native-backup-exchange.mjs", import.meta.url));
const before = (mode, binary, name) =>
  command(process.execPath, [exchange, mode, binary, path("pre-change"), path(name)]);
before("produce", old, "original");
before("verify", candidate, "upgrade");

// Exercise the steam flow example on a separate tag, preserving the old tags.
const definition = { id: 3, source: 1, kind: "float" };
const metadata = { name: "Boiler.SteamFlow", engineering_unit: "kg/h", description: "Main steam line" };
const recording = { rule: { mode: "percentage_delta", percent: 0.5, low: 0, high: 1200 }, heartbeat_ms: 60_000 };
const schedule = [[0, 600], [10, 604], [20, 606], [30, 607], [95, 607], [96, 607]];
const events = schedule.map(([seconds, value], i) => ({
  tag: 3, event_id: "steam-" + (i + 1),
  event_time: { unix_nanos: (seconds + 1) * 1_000_000_000, precision: 9, offset_minutes: 0 },
  value: { type: "float", value }, quality: { class: "good", original: null }
}));
const live = number => ({
  op: "ingest_live", sample: { source: 1, epoch: 1, number, event: events[number - 1] }
});
const create = { op: "create_tag", tag: definition, metadata };
const selected = [events[0], events[3], events[4]];
const lossless = { op: "ingest", batch: { source: 1, epoch: 1, events: selected } };
async function verifyHistory(send) {
  assert.equal(await send({ op: "measurement_backend" }), "native");
  const tag = await send({ op: "tag", tag: 3 });
  assert.deepEqual(tag.definition, definition);
  assert.deepEqual(tag.metadata, metadata);
  const read = (tag, version) => send({ op: "raw", version, tag, range: { start_ns: 0 }, max_rows: 16 });
  for (const version of ["original", "latest"]) {
    const rows = await read(3, version);
    assert.deepEqual(rows.map(row => row.event), selected);
    const oldRows = await read(1, version);
    assert.deepEqual(oldRows.map(r => r.event.event_id), ["tail", version === "original" ? "archived" : "revision"]);
    assert.equal(oldRows[0].event.quality.class, "bad");
    assert.equal(oldRows[1].event.quality.original.code, 4294967291);
  }
  const replays = await send(lossless);
  assert.equal(replays.length, selected.length);
  assert(replays.every(r => r.replayed));
}

await session(candidate, path("upgrade"), async send => {
  await send(create);
  await send({ op: "set_recording", tag: 3, expected_revision: 1, recording });
  for (let n = 1; n <= events.length; ++n) {
    const reply = await send(live(n));
    if (selected.includes(events[n - 1])) {
      assert.equal(reply.outcome, "stored");
      assert.equal((await send(live(n))).outcome, "replayed");
    } else {
      assert.deepEqual(reply, { outcome: "filtered" });
    }
  }
  await send({ op: "flush" });
  await verifyHistory(send);
});
const saved = command(candidate, ["backup", path("upgrade"), path("post-change")]);
assert.deepEqual(JSON.parse(command(candidate, ["restore", path("post-change"), path("restored")])), JSON.parse(saved));
for (const name of ["upgrade", "restored"]) {
  await session(candidate, path(name), async send => {
    assert.deepEqual(await send({ op: "recording", tag: 3 }), recording);
    assert.deepEqual(await send(live(events.length)), { outcome: "filtered" });
    await verifyHistory(send);
  });
}

// Rollback replays the operator's metadata change and selected source events from
// an independent fixture log. RC1 cannot reconstruct a live selection cursor.
before("verify", old, "rollback");
await session(old, path("rollback"), async send => {
  await send(create);
  const accepted = await send(lossless);
  assert.equal(accepted.length, selected.length);
  assert(accepted.every(r => !r.replayed));
});
await session(old, path("rollback"), verifyHistory);
console.log(JSON.stringify({ rc1, rc2, platform: process.platform, node: process.version,
  checks: ["upgrade", "policy", "restart", "candidate restore", "pre-change rollback", "source replay"],
  offered: events.length, selected: selected.length, filtered: events.length - selected.length }));
