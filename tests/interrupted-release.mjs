// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// A stopped 32k RC hour lab without a final client trace. Never use as a throughput result.
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {createReadStream} from "node:fs";
import {copyFile, lstat, mkdir, mkdtempDisposable, readdir, realpath, statfs, writeFile} from "node:fs/promises";
import {basename, dirname, join, resolve} from "node:path";
import {command, session} from "../benchmarks/sustained-lab.mjs";
import {resultsRoot} from "../benchmarks/harness/results-root.mjs";
import {industrial} from "../benchmarks/workloads/industrial.mjs";
import {localEvent} from "../benchmarks/harness/audit-cut.mjs";

const [exe,lab,...extra]=process.argv.slice(2);
assert(exe && !extra.length && /^mixed-(win32|linux)-[A-Za-z0-9]{6}$/.test(lab));
const binary=await realpath(exe);
const root=await realpath(resultsRoot());
const original=join(root,lab);
assert.equal(await realpath(original),original);
const names=await readdir(original);
assert(!names.includes("results.json") && !names.includes("receipt-trace.json"),
  "Use the normal audit for completed runs");
const live=join(original,"state"), backup=join(original,"backups","backup-midrun");
const GiB=1024**3;
async function space() {
  const {bavail,bsize}=await statfs(root);
  assert(bavail*bsize>10*GiB,"Keep 8 GiB reserve and 2 GiB recovery workspace");
}
async function sha(file) {
  const hash=createHash("sha256");
  for await (const bytes of createReadStream(file)) hash.update(bytes);
  return hash.digest("hex");
}
async function tree(source,dest) {
  let total=0, entries=0;
  const hash=createHash("sha256");
  async function visit(relative,depth) {
    const path=resolve(source,relative);
    assert(depth<=4 && await realpath(path)===path);
    if(dest) await mkdir(join(dest,relative));
    for (const name of (await readdir(path)).sort()) {
      assert(++entries<=32768);
      const item=join(path,name), file=await lstat(item);
      assert(!file.isSymbolicLink());
      const key=relative+name;
      if(file.isDirectory()) await visit(key+"/",depth+1);
      else {
        assert(file.isFile());
        total+=file.size;
        assert(total<256*1024**2);
        hash.update(JSON.stringify([key,file.size,await sha(item)])+"\n");
        if(dest) await copyFile(item,join(dest,key));
      }
    }
  }
  await visit("",0);
  return {bytes:total,sha256:hash.digest("hex")};
}
const source=industrial({tags:1000,profile:"manufacturing",seed:1701,processV2:true});
const total=32000*3600;
const regenerate=(phase,index,base)=>{
  if(phase==="live") return source.liveBatch(index,{batch:1,rate:32000,total,backfillSeconds:3,base}).events[0];
  const instant=index%4===0
    ? base-16_000_000_000n+3_600_000_000_000n*BigInt(index)/8192n
    : base-500_000_000n+16n*BigInt(index);
  return source.observation("historical",index,instant);
};
const clocks=new Map();
async function inspect(dir,version) {
  return session(binary,dir,async send=>{
    assert.equal(await send({op:"measurement_backend"}),"native");
    const storage=await send({op:"storage_status"});
    const cutoff=BigInt(storage.retained_from_ns);
    const identities=storage.journal_events+storage.expired_identities;
    // 8 full seed batches. Every full live batch contains 60 intentional repeats.
    assert.equal(identities,8192+(storage.committed_sequence-8)*964);
    const digest=createHash("sha256"), tags=createHash("sha256");
    let visible=0, nullValues=0, sample;
    for(let tag=1;tag<=1000;tag++) {
      if(tag%100===0) await space();
      const meta=await send({op:"tag",tag});
      assert.deepEqual(meta.definition,{id:tag,source:1,kind:source.kind(tag)});
      assert.equal(meta.revision,1);
      assert.equal(meta.retired,false);
      assert.equal(meta.metadata.name,"tag-"+tag);
      tags.update(JSON.stringify(meta)+"\n");
      const rows=await send({op:"raw",version,tag,max_rows:4096,
        range:{start_ns:JSON.rawJSON(String(cutoff)),end_ns:null}});
      let last=cutoff-1n;
      for(const row of rows) {
        const {event,position}=row;
        assert(++visible<=1_000_000);
        assert.equal(row.operation,"process");
        assert.equal(row.source,1);
        assert.equal(row.epoch,1);
        assert.equal(row.metadata_revision,1);
        const t=BigInt(event.event_time.unix_nanos);
        assert(t>last);
        last=t;
        const id=/^(historical|live)-(\d+)$/.exec(event.event_id);
        assert(id);
        const phase=id[1], index=Number(id[2]);
        assert(Number.isSafeInteger(index) && index>=0 && index<(phase==="live"?total:8192));
        assert.equal(event.tag,tag);
        assert.equal(position.row,index%1024);
        if(phase==="live") {
          assert(!position.row || position.row%17!==0);
          assert(position.sequence>8 && position.sequence<=storage.committed_sequence);
        } else assert.equal(position.sequence,1+Math.floor(index/1024));
        if(!clocks.has(phase)) {
          const base=1_000_000_000_000_000_000n;
          const inferredBase=base+t-BigInt(regenerate(phase,index,base).event_time.unix_nanos);
          clocks.set(phase,inferredBase);
          assert.equal(inferredBase%1_000_000n,0n);
        }
        const generated=regenerate(phase,index,clocks.get(phase));
        const expected=localEvent(generated);
        expected.event_time.unix_nanos=generated.event_time.unix_nanos;
        assert.deepEqual(event,expected);
        if(event.value===null) nullValues++;
        if(phase==='live') sample??=row;
        digest.update(JSON.stringify(row)+"\n");
      }
    }
    assert(sample && visible<=storage.journal_events);
    const event=localEvent(regenerate('live',Number(sample.event.event_id.slice(5)),clocks.get('live')));
    const [receipt]=await send({op:"ingest",batch:{source:1,epoch:1,events:[event]}});
    assert.equal(receipt.replayed,true);
    assert.deepEqual(receipt.position,sample.position);
    assert.equal(receipt.received_ns,sample.received_ns);
    assert.deepEqual(await send({op:"storage_status"}),storage);
    return {storage,identities,visible,nullValues,rowsSha256:digest.digest("hex"),tagsSha256:tags.digest("hex")};
  });
}
await space();
const temp=await mkdtempDisposable(join(root,"interrupted-check-"));
const work=temp.path;
const safe=async()=>assert(dirname(work)===root && /^interrupted-check-[a-zA-Z0-9]{6}$/.test(basename(work))
  && await realpath(work)===work);
await safe();
try {
  const clone=join(work,"live"), mid=join(work,"mid");
  assert.equal(await realpath(join(original,"backups")),join(original,"backups"));
  const sourceState=await tree(live,clone);
  assert.deepEqual(await tree(clone),sourceState);
  const sourceBackup=await tree(backup);
  command(binary,["restore",backup,mid]);
  const midpoint=await inspect(mid,"original");
  const first=await inspect(clone,"original");
  const reopened=await inspect(clone,"latest");
  assert.deepEqual(first,reopened);
  assert.equal(first.tagsSha256,midpoint.tagsSha256);
  assert(first.identities>=midpoint.identities);
  assert.deepEqual(await tree(live),sourceState);
  assert.deepEqual(await tree(backup),sourceBackup);
  const evidence={qualification:false,lab,scope:"Surviving rows only. Missing client trace. No delivery or throughput claim.",
    binarySha256:await sha(binary),node:process.version,platform:process.platform,
    sourceState,sourceBackup,inferredBaseNs:Object.fromEntries([...clocks].map(([key,value])=>[key,String(value)])),midpoint,reopened};
  await writeFile(join(root,lab+"-interrupted.json"),JSON.stringify(evidence,null,2)+"\n",{flag:"wx"});
  console.log("Verified surviving VTQ only",midpoint.visible,reopened.visible);
} finally {
  await safe();
  await temp.remove();
}
