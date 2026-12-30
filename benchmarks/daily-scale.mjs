// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Exact history and rewrite probe. Elapsed times include local CLI serialization.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {createReadStream} from "node:fs";
import {mkdtempDisposable, statfs, stat, readdir} from "node:fs/promises";
import {join, resolve} from "node:path";
import {cpus, totalmem, release, platform} from "node:os";
import {command, session, resourceSampler, treeBytes} from "./sustained-lab.mjs";

const [exe,base,...extra] = process.argv.slice(2);
assert(exe && base && !extra.length);
process.umask(0o077);
async function guard() {
  const v = await statfs(base);
  assert(v.bsize*v.bavail >= 9*1024**3, "8 GiB reserve and 1 GiB fixture headroom required");
}
await guard();
const binary = resolve(exe);
const sha = createHash("sha256");
for await (const chunk of createReadStream(binary)) sha.update(chunk);
const day = 86400_000_000_000n;
const days = 513, blocks = 64, rows = 4096, dense = blocks*rows;
const report = {schema:1,fixture:"daily-scale", started:new Date().toISOString(),
  binarySha256:sha.digest("hex"),host:{platform:platform(),release:release(),cpu:cpus()[0].model.trim(),
    logicalCpus:cpus().length,ram:totalmem(),node:process.version},backend:"native",
  days,dense,retention:"disabled",type:"unsigned",clock:"single wall measurement in ms, includes control protocol",
  ms:{},bytes:{}};
async function time(k, op) {
  const start = performance.now(), value = await op();
  report.ms[k] = Math.round((performance.now()-start)*100)/100;
  return value;
}
const ns = n => JSON.rawJSON(String(n));
function event(time,n) {
  return {tag:1,event_id:"counter-"+n,event_time:{unix_nanos:ns(time),precision:9,offset_minutes:null},
    value:{type:"unsigned",value:n},quality:{class:"good",original:null}};
}
const range = (start,end) => ({start_ns:ns(start),end_ns:ns(end)});
const batch = events => ({op:"ingest",batch:{source:1,epoch:1,events}});
const late = event(1n,dense);
const daily = {op:"intervals",tag:1,range:range(0n,BigInt(days)*day),width_ns:ns(day)};
const point = {op:"raw",tag:1,range:range(1n,2n),max_rows:1};
function check(intervals) {
  assert.equal(intervals.length,days);
  for (const [i,r] of intervals.entries()) {
    const count = i===0 ? dense+1 : 1;
    assert.equal(r.count,count);
    assert.equal(r.good,count);
    assert.equal(r.minimum.event.value.value,i===0 ? 0 : dense+i);
    assert.equal(r.maximum.event.value.value,dense+i);
    assert.equal(r.average,i===0 ? dense/2 : dense+i);
  }
}
async function settle(send) {
  for (let i=0;i<days+4;i++) {
    const report = await send({op:"compact"});
    if (!report) return i;
    while (await send({op:"collect_retired"})) await guard();
  }
  assert.fail("Did not converge to one generation per day");
}
await using lab=await mkdtempDisposable(join(resolve(base),".daily-scale-"));
const state=join(lab.path,"store"),backup=join(lab.path,"snapshot"),restored=join(lab.path,"restored");
const path=join(state,"archive/1970/01/1970-01-01-unsigned.parquet");
command(binary,["init",state]);
await session(binary,state,async(send,pid)=>{
  assert.equal(await send({op:"measurement_backend"}),"native");
  await send({op:"register_source",source:1,epoch:1});
  await send({op:"create_tag",tag:{id:1,source:1,kind:"unsigned"},metadata:{name:"Synthetic counter"}});
  const stop = resourceSampler(pid);
  try {
    await time("denseCheckpoints",async()=>{
      for(let b=0;b<blocks;b++) {
        await guard();
        const events=Array.from({length:rows},(_,j)=>{
          const n=b*rows+j;
          return event(BigInt(2*n),n);
        });
        const receipts=await send(batch(events));
        assert.equal(receipts.length,rows);
        assert(receipts.every(r=>!r.replayed));
        assert.equal((await send({op:"flush"})).rows,rows);
      }
    });
    await time("denseConsolidation",()=>settle(send));
    report.bytes.beforeLate=(await stat(path)).size;
    await time("otherDays",async()=>{
      for(let start=1;start<days;start+=64){
        await guard();
        const events=Array.from({length:64},(_,i)=>event(BigInt(start+i)*day,dense+start+i));
        await send(batch(events));
        await send({op:"flush"});
      }
      assert.equal(await settle(send),days-1);
    });
    assert.equal((await send({op:"storage_status"})).active_segments,days);
    const unaffected=join(state,"archive/1970/01/1970-01-02-unsigned.parquet");
    const id=async()=>(await stat(unaffected,{bigint:true})).ino;
    const before=await id();
    assert(!(await send(batch([late])))[0].replayed);
    assert.equal((await send(point))[0].event.value.value,dense);
    await send({op:"flush"});
    const replacement=await time("lateReplacement",()=>send({op:"compact"}));
    assert.equal(replacement.rows,dense+1);
    assert.equal(replacement.retired_segments,2);
    report.bytes.overlap=(await treeBytes(join(state,"catalogue/segments")));
    while (await send({op:"collect_retired"})) await guard();
    assert.equal(await settle(send),0);
    assert.equal(before,await id());
    report.bytes.afterLate=(await stat(path)).size;
    report.bytes.active=(await send({op:"storage_status"})).active_archive_bytes;
    const names=await readdir(join(state,"archive"),{recursive:true});
    assert.equal(names.filter(n=>n.endsWith(".parquet")).length,days);
    assert.equal((await time("point",()=>send(point)))[0].event.value.value,dense);
    check(await time("intervals",()=>send(daily)));
  } finally {
    const samples=await stop();
    report.writerSampleCount=samples.length;
    report.peakWorkingSet=samples.length?Math.max(...samples.map(s=>s.peak_rss_bytes??s.rss_bytes)):null;
  }
});
await guard();
report.bytes.store=await treeBytes(state);
await time("backup",()=>command(binary,["backup",state,backup]));
await time("restore",()=>command(binary,["restore",backup,restored]));
const begin=performance.now();
await session(binary,restored,async send=>{
  report.ms.reopenRestored=Math.round((performance.now()-begin)*100)/100;
  assert.equal((await send({op:"storage_status"})).archived_rows,dense+days);
  assert((await send(batch([late])))[0].replayed);
  check(await time("restoredIntervals",()=>send(daily)));
  report.reconciledByBucket=dense+days;
});
console.log(JSON.stringify(report,null,2));
