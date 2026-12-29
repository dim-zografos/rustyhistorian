// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Operator-invoked, loopback-only integration check on a dedicated synthetic service.
// Trust only the lab CA. Do not copy client credentials into the service data tree.
import assert from 'node:assert/strict';
import { readFile,writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { get } from 'node:https';
import { createClient } from '../benchmarks/sustained-lab.mjs';
import { checkWire } from './check-wire.mjs';

const [phase,lab,port,...extra]=process.argv.slice(2);
assert(['seed','restart','restore'].includes(phase) && lab && /^[1-9]\d{0,4}$/.test(port)
  && Number(port)<=65535 && !extra.length,'Expected seed|restart|restore, private lab and port');
const address='127.0.0.1:'+port;
const witness=join(lab,'installed-witness.json');
const clients=new Map();
async function call(role,path,body,status=200) {
  if(!clients.has(role)) clients.set(role,await createClient(lab,role,1,15000));
  const client=clients.get(role);
  const r=body ? await client.post(address,'/v2/'+path,body) : await client.get(address,'/v2/'+path);
  assert.equal(r.status,status,path+' '+(r.data.code??''));
  checkWire(path,body,r.status,r.data);
  return r.data;
}
async function checkConsole(role,path) {
  const [ca,key,cert]=await Promise.all(['ca.pem',role+'.key',role+'.pem'].map(f=>readFile(join(lab,f))));
  return new Promise((ok,fail)=>{
    get('https://'+address+path,{ca,key,cert,agent:false,minVersion:'TLSv1.3',signal:AbortSignal.timeout(10000)},res=>{
      let text='';
      res.setEncoding('utf8').on('data',part=>{
        if(text.length+part.length>512*1024) res.destroy(new Error('Unexpected console size'));
        else text+=part;
      }).on('error',fail).on('end',()=>ok(res.statusCode===200 && text.includes('RustyHistorian')
        && res.headers['content-security-policy']?.includes("frame-ancestors 'none'")));
    }).on('error',fail);
  });
}
const sample=(n,value)=>({
  event_id:'installed-'+n,tag:'8',event_time:{unix_nanos:String(n),precision:9,offset_minutes:0},
  value:{type:'signed',value:String(value)},
  quality:{class:'uncertain',original:{scheme:'synthetic',code:64,mapping_revision:1}}
});
const batch={source:'1',epoch:'1',events:[sample(2,-7),sample(1,8)]};
const comparison={mode:'compare',tag:'8',range:{start_ns:'0',end_ns:'3'},max_rows:8};
const tag=()=>call('tag_admin','admin/tags',{operation:'read',tag:'8'});
const compare=()=>call('reader','history/query',comparison);
const status=()=>call('operator','operations/status');
try {
  assert.deepEqual(await call('reader','health'),{status:'ready'});
  const before=await status();
  assert.equal(before.storage.backend,'native');
  assert.equal(before.storage.native_wal.requires_recovery,false);
  assert.equal(before.configuration.retention_seconds,null);
  assert(await checkConsole('operator','/admin'));
  assert(await checkConsole('reader','/history'));
  if(phase==='seed') {
    assert.equal(before.storage.committed_sequence,'0','Use a fresh dedicated store');
    assert(before.configuration.backup_enabled);
    assert.deepEqual(await call('tag_admin','admin/tags',{operation:'search',contains:'',max_rows:1}),{tags:[]});
    const created=await call('tag_admin','admin/tags',{operation:'create',tag:'8',source:'1',kind:'signed',
      metadata:{name:'Qualification signal',engineering_unit:'kPa'}},201);
    const original=await call('collector','ingest',batch);
    assert.equal(original.receipts.length,2);
    assert(original.receipts.every(row=>!row.replayed));
    const edit={operation:'correct',batch:{...batch,events:[sample(1,12)]},reason:'Lab correction',
      ...await call('history_editor','history/frontier')};
    const revised=await call('history_editor','history/write',edit);
    const history=await compare();
    assert.deepEqual(history.original.map(r=>r.event),[batch.events[1],batch.events[0]]);
    assert.deepEqual(history.latest.map(r=>r.event),[edit.batch.events[0],batch.events[0]]);
    assert.deepEqual(history.latest[0].position,revised.receipts[0].position);
    for(const [i,row] of history.original.entries()) {
      assert.deepEqual(row.position,original.receipts[1-i].position);
      assert.equal(row.received_ns,original.receipts[1-i].received_ns);
    }
    const cut=await call('backup','operations/backup',{name:'installed'},201);
    assert.equal(cut.committed_sequence,revised.receipts[0].position.sequence);
    await writeFile(witness,JSON.stringify({created,original,edit,revised,history,cut}),{flag:'wx',mode:0o600});
  }
  const expected=JSON.parse(await readFile(witness,'utf8'));
  assert.deepEqual(await tag(),expected.created);
  assert.deepEqual(await compare(),expected.history);
  assert.equal((await status()).storage.committed_sequence,expected.cut.committed_sequence);
  const replay=reply=>({receipts:reply.receipts.map(row=>({...row,replayed:true}))});
  assert.deepEqual(await call('collector','ingest',batch),replay(expected.original));
  assert.deepEqual(await call('history_editor','history/write',expected.edit),replay(expected.revised));
  assert.equal((await status()).storage.committed_sequence,expected.cut.committed_sequence);
  assert.deepEqual(await compare(),expected.history);
  console.log(phase,'verified native WAL, roles, consoles, tag, VTQ, commit and replay');
} finally { for(const client of clients.values()) client.close(); }
