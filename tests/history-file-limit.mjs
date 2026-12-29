// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Run against a trusted native binary only. Use a fresh private lab on the result volume.
import assert from 'node:assert/strict';
import { join, resolve } from 'node:path';
import { mkdtempDisposable, statfs } from 'node:fs/promises';
import { command, createClient, provisionTls, session, start } from '../benchmarks/sustained-lab.mjs';
import { checkWire } from './check-wire.mjs';

const [exe,openssl='openssl',...extra]=process.argv.slice(2);
assert(exe && !extra.length);
const binary=resolve(exe);
process.umask(0o077);
const volume=await statfs(process.cwd());
assert(volume.bavail*volume.bsize >= 9*1024**3, 'Need 8 GiB reserve and 1 GiB fixture headroom');
await using lab=await mkdtempDisposable(join(process.cwd(),'.history-limit-'));
const state=join(lab.path,'state');
command(binary,['init',state]);
await session(binary,state,async send=>{
  assert.equal(await send({op:'measurement_backend'}),'native');
  await send({op:'register_source',source:1,epoch:1});
  await send({op:'create_tag',tag:{id:1,source:1,kind:'unsigned'},metadata:{name:'File limit'}});
  for(let n=1;n<=513;n++) {
    const event={tag:1,event_id:'row-'+n,event_time:{unix_nanos:n,precision:9,offset_minutes:null},
      value:{type:'unsigned',value:n},quality:{class:'good',original:null}};
    const [receipt]=await send({op:'ingest',batch:{source:1,epoch:1,events:[event]}});
    assert.equal(receipt.position.sequence,n);
    await send({op:'flush'});
  }
  assert.equal((await send({op:'storage_status'})).active_segments,513);
  await assert.rejects(send({op:'raw',tag:1,range:{start_ns:1},max_rows:1}),
    {engineCode:'capacity',engineMessage:'capacity exceeded: query exceeds its historical file budget'});
});
await provisionTls(lab.path,[1],60000,0,openssl,'127.0.0.1:0',{queryTimeoutMs:30000});
const reader=await createClient(lab.path,'reader',1,35000);
const server=await start(binary,lab.path,state,'server.log',false);
try {
  const request=async (start,end,limit,status)=>{
    const body={mode:'raw',tag:'1',version:'original',range:{start_ns:String(start),end_ns:String(end)},max_rows:limit};
    const r=await reader.post(server.address,'/v2/history/query',body);
    assert.equal(r.status,status);
    checkWire('history/query',body,r.status,r.data);
    return r.data;
  };
  assert.deepEqual(await request(1,514,1,422),{code:'capacity'});
  const first=await request(1,513,513,200);
  const last=await request(513,514,1,200);
  assert.equal(first.next,null);
  assert.equal(last.next,null);
  const rows=first.rows.concat(last.rows);
  assert.equal(rows.length,513);
  for(const [i,row] of rows.entries()) {
    assert.equal(row.position.sequence,String(i+1));
    assert.equal(row.event.event_time.unix_nanos,String(i+1));
    assert.equal(row.event.value.value,String(i+1));
    assert.equal(row.event.quality.class,'good');
  }
  console.log('513 files rejected with HTTP 422 capacity. Split intervals verified all 513 observations.');
} finally {
  reader.close();
  await server.terminate();
}
