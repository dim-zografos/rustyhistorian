// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { resultsRoot } from "./results-root.mjs";
import { measure } from "./storage-cut.mjs";
import { revisionFootprint } from "./storage-accounting.mjs";
// Trusted local API, isolated state only. The Node clock includes pipe and JSON cost.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { mkdir, mkdtemp, realpath, statfs, writeFile } from "node:fs/promises";
import { arch, cpus, platform, release } from "node:os";
import { basename, join } from "node:path";
import { command, session } from "../sustained-lab.mjs";

const [executable, output] = process.argv.slice(2);
assert(executable && output, "Supply the release binary and a new evidence file");
const binary = await realpath(executable);
const results = resultsRoot();
await mkdir(results, {recursive:true});
async function space() {
  const { bavail, bsize } = await statfs(results);
  assert(bavail * bsize > 8 * 1024 ** 3 + 128 * 1024 ** 2, "Insufficient reserve for revision trial");
}
async function digest(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}
await space();
const lab = await mkdtemp(join(results, "density-"));
const state = join(lab, "state");
const report = {
  lab: basename(lab), started: new Date().toISOString(),
  gitRevision: command("git", ["rev-parse","HEAD"]), binarySha256: await digest(binary),
  harnessSha256: await digest(new URL(import.meta.url)),
  host: {platform:platform(), release:release(), arch:arch(), cpu:cpus()[0].model, node:process.version},
  backend:"native", cuts:[],
};
command(binary, ["init",state]);
const batch = generation => ({
  source:1, epoch:1, events:Array.from({ length:64 }, (_, i) => ({
    event_id:"v" + generation + "-" + i, tag:1,
    event_time:{ unix_nanos:i, precision:9, offset_minutes:0 },
    quality:{class:i % 11 === 0 ? "uncertain" : "good", original:{ scheme:"synthetic", code:i, mapping_revision:1 }},
    value:{type:"signed", value:generation * 100 + i},
  })),
});
const query = version => ({op:"raw", version, tag:1, range:{start_ns:0, end_ns:64}, max_rows:64});
function verify(rows, generation) {
  assert.equal(rows.length, 64);
  const expected = batch(generation).events;
  for (const [i,row] of rows.entries()) {
    assert.deepEqual(row.position, {sequence:generation + 1, row:i});
    assert.deepEqual(row.event, expected[i]);
    if (generation) assert.equal(row.operation.revision.last_ns, i);
  }
}
async function sample(send, generation, phase) {
  const storage = await send({op:"storage_status"});
  assert.equal(storage.committed_sequence, generation + 1);
  const ms = {original:[], latest:[]};
  for (let trial = 0; trial < 26; trial++) {
    for (const version of trial % 2 ? ["original","latest"] : ["latest","original"]) {
      const start = performance.now();
      const rows = await send(query(version));
      const elapsed = performance.now() - start;
      verify(rows, version === "original" ? 0 : generation);
      if (trial > 0) ms[version].push(Number(elapsed.toFixed(4)));
    }
  }
  report.cuts.push({phase, masks:generation * 64, storage, ms});
}
await session(binary, state, async send => {
  assert.equal(await send({op:"measurement_backend"}), "native");
  await send({op:"register_source", source:1, epoch:1});
  await send({op:"create_tag", tag:{id:1, source:1, kind:"signed"}, metadata:{name:"Calibration"}});
  await send({op:"ingest", batch:batch(0)});
  await send({op:"flush"});
  await sample(send, 0, "archive");
  for (let g = 1; g <= 256; g++) {
    const edit = {op:"correct", batch:batch(g), expected_sequence:g, reason:"density", end_ns:64};
    const ack = await send(edit);
    assert.equal(ack.length, 64);
    assert(ack.every((r,i) => !r.replayed && r.position.sequence === g + 1 && r.position.row === i));
    if (![1,4,16,64,65,128,256].includes(g)) continue;
    await space();
    await sample(send, g, "mixed");
    for (let n = 0; (await send({op:"flush"})).rows; n++) assert(n < 64);
    assert.equal((await send({op:"storage_status"})).archived_rows, (g + 1) * 64);
    await sample(send, g, "archive");
    const retry = await send(edit);
    assert.deepEqual(retry, ack.map(r => ({ ...r, replayed:true })));
  }
});
await session(binary, state, async send => {
  assert.equal(await send({op:"measurement_backend"}), "native");
  await sample(send, 256, "reopen");
});
// No expiry here. All physical correction rows are retained, even when only
// 64 values are visible in each view. Inspect only this quiescent fixture.
async function footprint(status) {
  assert.equal(status.archived_rows, 16448);
  assert.equal(status.expired_identities, 0);
  const ledger = await measure(state, status, status.archived_rows);
  assert.equal(ledger.files.witness, 104);
  assert.equal(ledger.files.walData, 48);
  assert.equal(ledger.inactiveSegmentBytes, 0);
  return { ledger, revision: revisionFootprint(ledger.btrees, 16384) };
}
report.before = await footprint(report.cuts.at(-1).storage);
await space();
await session(binary, state, async send => {
  report.compactions = 0;
  assert(report.cuts.at(-1).storage.active_segments < 32);
  while (await send({op:"compact"})) {
    assert(++report.compactions < 32);
    for (let i = 0; await send({op:"collect_retired"}); i++) assert(i < 2);
  }
  await sample(send, 256, "compacted");
});
report.after = await footprint(report.cuts.at(-1).storage);
const point = batch(257);
point.events.length = 1;
const overflow = {op:"correct", batch:point, expected_sequence:257, reason:"over-budget"};
async function checkOverflow(send) {
  await assert.rejects(send(query("latest")), {engineCode:"capacity"});
  verify(await send(query("original")), 0);
  const narrow = await send({...query("latest"), range:{start_ns:0, end_ns:1}});
  assert.equal(narrow.length, 1);
  assert.deepEqual(narrow[0].event, point.events[0]);
  assert.deepEqual(narrow[0].position, {sequence:258, row:0});
}
const ack = await session(binary, state, async send => {
  const committed = await send(overflow);
  await checkOverflow(send);
  assert.equal((await send({op:"flush"})).rows, 1);
  return committed;
});
await session(binary, state, async send => {
  assert.deepEqual(await send(overflow), ack.map(r => ({ ...r, replayed:true })));
  await checkOverflow(send);
  report.overflow = {masks:16385, latest:"capacity", originalRows:64, narrowSequence:258, archivedReplay:true};
});
assert.equal(await digest(binary), report.binarySha256);
await writeFile(output, JSON.stringify(report,null,2) + "\n", {flag:"wx"});
console.log(report.lab, report.cuts.length, "verified cuts");
