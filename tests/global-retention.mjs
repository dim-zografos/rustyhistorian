// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Exercise the real service clock, roles, startup fence and recovery in a disposable store.
import assert from 'node:assert/strict';
import { mkdtempDisposable, readFile, statfs, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { command, createClient, provisionTls, session, start } from '../benchmarks/sustained-lab.mjs';
import { checkWire } from './check-wire.mjs';

const [exe,openssl='openssl',...extra]=process.argv.slice(2);
assert(exe && extra.length===0);
const binary=resolve(exe);
process.umask(0o077);
const volume=await statfs(process.cwd());
assert(volume.bavail*volume.bsize >= 9*1024**3);
await using lab=await mkdtempDisposable(join(process.cwd(),'.global-retention-'));
const state=join(lab.path,'state'), tags=[1,2];
command(binary,['init',state]);
await session(binary,state,async send=>{
  await send({op:'register_source',source:1,epoch:1});
  for(const id of tags) await send({op:'create_tag',tag:{id,source:1,kind:'unsigned'},
    metadata:{name:'Synthetic '+id}});
});
await provisionTls(lab.path,tags,1000,0,openssl,'127.0.0.1:0',{telemetry:true,backupAt:1});
const base=JSON.parse(await readFile(join(lab.path,'server.json'),'utf8'));
const now=BigInt(Date.now())*1000000n, day=86400000000000n;
function batch(days){
  return {source:'1',epoch:'1',events:tags.map(tag=>({tag:String(tag),event_id:'day-'+days+'-'+tag,
    event_time:{unix_nanos:String(now-BigInt(days)*day),precision:9,offset_minutes:null},
    value:{type:'unsigned',value:String(days)},quality:{class:'good',original:null}}))};
}
async function phase(name,root,period,run) {
  const file=name+'.json';
  await writeFile(join(lab.path,file),JSON.stringify({...base,...period}),{flag:'wx'});
  command(binary,['check-config',join(lab.path,file)]);
  const server=await start(binary,lab.path,root,name+'.log',false,file);
  const clients=new Map();
  try {
    assert.equal(server.backend,'native');
    await run(async(role,path,body,status=200)=>{
      if(!clients.has(role)) clients.set(role,await createClient(lab.path,role,1,15000));
      const client=clients.get(role),route='/v2/'+path;
      const r=body?await client.post(server.address,route,body):await client.get(server.address,route);
      assert.equal(r.status,status,JSON.stringify(r.data));
      checkWire(path,body,r.status,r.data);
      return r.data;
    });
  } finally {
    for(const c of clients.values()) c.close();
    await server.terminate();
  }
}
let receipts,fence;
await phase('decade',state,{retention_years:10},async api=>{
  const st=await api('operator','operations/status');
  assert.equal(st.configuration.retention_years,10);
  assert(BigInt(st.storage.retained_from_ns)<now-3600n*day);
  await api('collector','ingest',batch(3700),410);
  await api('collector','ingest',batch(60));
  receipts=(await api('collector','ingest',batch(1))).receipts;
  assert(receipts.every(r=>!r.replayed));
});
async function verify(api) {
  for(const tag of tags) {
    await api('collector','ingest',{...batch(60),events:[batch(60).events[tag-1]]},410);
    const view=await api('reader','history/query',{mode:'compare',tag:String(tag),
      range:{start_ns:String(now-2n*day),end_ns:String(now)},max_rows:4});
    assert.equal(view.original.length,1);
    assert.deepEqual(view.original,view.latest);
    assert.deepEqual(view.original[0].event,batch(1).events[tag-1]);
  }
  const retried=await api('collector','ingest',batch(1));
  assert.deepEqual(retried.receipts,receipts.map(r=>({...r,replayed:true})));
}
await phase('month',state,{retention_months:1},async api=>{
  const st=await api('operator','operations/status');
  assert.equal(st.configuration.retention_months,1);
  fence=BigInt(st.storage.retained_from_ns);
  assert(fence>now-32n*day && fence<now-27n*day);
  await verify(api);
  await api('backup','operations/backup',{name:'month'},201);
});
const restored=join(lab.path,'restored');
command(binary,['restore',join(lab.path,'backups','backup-month'),restored]);
await phase('disabled',restored,{},async api=>{
  const st=await api('operator','operations/status');
  assert.equal(st.configuration.retention_months,null);
  assert(BigInt(st.storage.retained_from_ns)>=fence);
  await verify(api);
});
console.log('Two tags, ten years, one month, backup, restored fence and retained retries verified.');
