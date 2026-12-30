// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// A sparse calendar and skew correctness probe. Never a real-time throughput test.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { mkdtempDisposable,statfs,readdir,stat } from 'node:fs/promises';
import { join,resolve } from 'node:path';
import { cpus,totalmem,release,platform } from 'node:os';
import { command,session,resourceSampler } from './sustained-lab.mjs';

const [exe,base=process.cwd(),...extra]=process.argv.slice(2);
assert(exe && extra.length===0);
process.umask(0o077);
const volume=await statfs(base);
assert(volume.bavail*volume.bsize>=9*1024**3,'Keep 8 GiB free with 1 GiB fixture headroom');
const binary=resolve(exe);
const sha=createHash('sha256');
for await(const chunk of createReadStream(binary)) sha.update(chunk);
const result={schema:1,fixture:'calendar-history',started:new Date().toISOString(),
  binarySha256:sha.digest('hex'),host:{platform:platform(),release:release(),cpu:cpus()[0].model,
    logicalCpus:cpus().length,ram:totalmem(),node:process.version},backend:'native',
  types:['float','signed','unsigned','boolean','text'],frequency:'one monthly point per type plus unsigned skew and late backfill',
  retention:'disabled',timing:'one local control session, wall milliseconds including serialization, no warmup',
  ms:{},observations:{},bytes:{}};
await using lab=await mkdtempDisposable(join(resolve(base),'.calendar-history-'));
const state=join(lab.path,'state'),backup=join(lab.path,'copy'),restored=join(lab.path,'restored');
async function bytes(root){
  let total=0;
  for(const entry of await readdir(root,{withFileTypes:true})){
    const path=join(root,entry.name);
    assert(!entry.isSymbolicLink());
    total+=entry.isDirectory()?await bytes(path):(await stat(path)).size;
  }
  return total;
}
const stamp=month=>BigInt(Date.UTC(2015,month,1))*1000000n;
const ns=value=>JSON.rawJSON(String(value));
const event=(tag,key,instant,value)=>({tag,event_id:key,
  event_time:{unix_nanos:ns(instant),precision:9,offset_minutes:null},
  value:{type:result.types[tag-1],value},quality:{class:'good',original:null}});
const batch=events=>({op:'ingest',batch:{source:1,epoch:1,events}});
const monthly=Array.from({length:120},(_,i)=>[i/4,i===0?0:-i,i,i%2===0,'state-'+(i%8)]
  .map((value,k)=>event(k+1,'monthly-'+k+'-'+i,stamp(i),value))).flat();
const skew=Array.from({length:2048},(_,i)=>event(3,'skew-'+i,stamp(119)+BigInt(i+1),i+120));
const backfill=event(1,'late',stamp(2)+1n,123.5);
async function timed(key,task){
  const before=performance.now(),value=await task();
  result.ms[key]=Math.round((performance.now()-before)*100)/100;
  return value;
}
function verify(rows,reference){
  assert.equal(rows.length,reference.length);
  for(const [i,row] of rows.entries()){
    const item=reference[i];
    assert.equal(String(row.event.event_time.unix_nanos),item.event_time.unix_nanos.rawJSON);
    assert.deepEqual(row.event.value,item.value);
    assert.deepEqual(row.event.quality,item.quality);
    assert.equal(row.event.event_id,item.event_id);
  }
}
async function scan(send,label,tag,months,items){
  const range={start_ns:ns(stamp(120-months)),end_ns:ns(stamp(120))};
  const reference=items.filter(x=>x.tag===tag&&BigInt(x.event_time.unix_nanos.rawJSON)>=stamp(120-months))
    .sort((a,b)=>Number(BigInt(a.event_time.unix_nanos.rawJSON)-BigInt(b.event_time.unix_nanos.rawJSON)));
  const rows=await timed(label,()=>send({op:'raw',tag,range,max_rows:4096}));
  verify(rows,reference);
  result.observations[label]=rows.length;
  return rows;
}
command(binary,['init',state]);
async function sampled(label,root,operation){
  await session(binary,root,async(send,pid)=>{
    const stop=resourceSampler(pid);
    try {await operation(send);}
    finally {
      const samples=await stop();
      result[label]=samples.length ? {
        samples:samples.length, peakWorkingSet:Math.max(...samples.map(s=>s.peak_rss_bytes??s.rss_bytes)),
        cpuSecondsAtLastSample:samples.at(-1).cpu_seconds,
        processWriteTransferAtLastSample:samples.at(-1).write_transfer_bytes,
      } : null;
    }
  });
}
await sampled('writerSamples',state,async send=>{
  assert.equal(await send({op:'measurement_backend'}),'native');
  await send({op:'register_source',source:1,epoch:1});
  for(const [k,kind] of result.types.entries()){
    await send({op:'create_tag',tag:{id:k+1,source:1,kind},metadata:{name:'Synthetic '+kind}});
  }
  await send(batch(monthly));
  await timed('monthlyFlush',()=>send({op:'flush'}));
  await send(batch(skew));
  await timed('skewFlush',()=>send({op:'flush'}));
  const before=await send({op:'storage_status'});
  assert.equal(before.active_segments,601);
  result.bytes.beforeBackfill=before.active_archive_bytes;
  for(const years of [1,5,10]) await scan(send,'years'+years,1,years*12,monthly);
  const range={start_ns:ns(stamp(0)),end_ns:ns(stamp(120))};
  for(const op of ['first','latest']){
    const row=await timed(op,()=>send({op,tag:1,range}));
    verify([row],[monthly[op==='first'?0:595]]);
  }
  const [receipt]=await timed('lateCommit',()=>send(batch([backfill])));
  assert.equal(receipt.replayed,false);
  await scan(send,'lateVisible',1,120,[...monthly,backfill]);
  await timed('lateFlush',()=>send({op:'flush'}));
  const after=await send({op:'storage_status'});
  result.bytes.afterBackfill=after.active_archive_bytes;
  result.segments=after.active_segments;
  result.retained=after.archived_rows;
  assert.equal(result.retained,2649);
});
result.bytes.closedStore=await bytes(state);
await timed('backup',()=>command(binary,['backup',state,backup]));
await timed('restore',()=>command(binary,['restore',backup,restored]));
const begin=performance.now();
await sampled('readerSamples',restored,async send=>{
  result.ms.openRestored=Math.round((performance.now()-begin)*100)/100;
  const items=[...monthly,...skew,backfill];
  let verified=0;
  for(const [i,kind] of result.types.entries()) verified+=(await scan(send,'restore_'+kind,i+1,120,items)).length;
  assert.equal(verified,result.retained);
  const replay=await send(batch([backfill]));
  assert(replay[0].replayed);
  result.reconciled=verified;
});
console.log(JSON.stringify(result,null,2));
