// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Independent TLS client for a fresh synthetic installation only. No shared engine/client code.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {request,Agent} from 'node:https';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {checkWire} from './check-wire.mjs';

export async function exercise(root,phase) {
  const agents=new Map();
  let retries=0;
  const port=JSON.parse(readFileSync(join(root,'access/admin.json'))).port;
  async function api(role,path,body,status=200,attempt=0) {
    if(!agents.has(role)) {
      const file=name=>readFileSync(join(root,role==='collector'?'integration':'access',name));
      agents.set(role,new Agent({keepAlive:true,ca:file('ca.pem'),cert:file(role+'.pem'),
        key:file(role+'.key'),minVersion:'TLSv1.3',maxSockets:6}));
    }
    const result=await new Promise((resolve,reject)=>{
      const req=request({hostname:'127.0.0.1',port,path:'/v2/'+path,method:body?'POST':'GET',
        headers:{'content-type':'application/json'},agent:agents.get(role),signal:AbortSignal.timeout(15000)},res=>{
        let text='';
        res.setEncoding('utf8').on('data',chunk=>{
          if(text.length+chunk.length>1048576) res.destroy(new Error('Unexpected response size'));
          else text+=chunk;
        }).on('end',()=>resolve({code:res.statusCode,text})).on('error',reject);
      });
      req.on('error',reject).end(body?JSON.stringify(body):undefined);
    });
    const data=JSON.parse(result.text);
    if(path==='ingest/live'&&result.code===503&&data.code==='busy'&&attempt<6) {
      checkWire(path,body,result.code,data);
      retries++;
      await delay(5*2**attempt+Number(body.event.tag));
      return api(role,path,body,status,attempt+1);
    }
    assert.equal(result.code,status,path+' '+(data.code??''));
    checkWire(path,body,status,data);
    return data;
  }
  const signals=[
    ['Tank.Temperature','float',{mode:'absolute_delta',threshold:0.5},i=>20+Math.floor(i/5)],
    ['Pump.Pressure','float',{mode:'percentage_delta',percent:1,low:0,high:100},i=>4+2*Math.floor(i/4)],
    ['Pipe.Flow','float',{mode:'cyclic',interval_ms:500},i=>10+i/8],
    ['Motor.Running','boolean',{mode:'on_change'},i=>i%10<6],
    ['Tank.Constant','float',{mode:'on_change'},()=>42],
    ['Line.Count','unsigned',{mode:'all'},i=>String(9007199254740993n+BigInt(i))]
  ];
  const count=50;
  const event=(k,i)=>({
    event_id:'sample-'+k+'-'+i,tag:String(k+1),
    event_time:{unix_nanos:String(1767225600000000000n+BigInt(i)*100000000n),precision:9,offset_minutes:0},
    value:{type:signals[k][1],value:signals[k][3](i)},
    quality:{class:i===13?'uncertain':'good',original:{scheme:'synthetic',code:i===13?64:192,mapping_revision:1}}
  });
  // Four unfiltered inputs and six policy-controlled inputs per 100 ms acquisition.
  const unfiltered=signals.slice(0,4);
  const expected=[...signals,...unfiltered].map(()=>[]);
  const tag=payload=>api('tag_admin','admin/tags',payload,payload.operation==='create'?201:200);
  try {
    assert(['seed','restart','restore'].includes(phase));
    const status=await api('operator','operations/status');
    assert.equal(status.storage.backend,'native');
    assert.equal(status.storage.native_wal.requires_recovery,false);
    assert.equal(status.storage.low_space,false);
    assert.equal(status.configuration.retention_seconds,null);
    assert.equal(status.configuration.retention_months??null,null);
    assert.equal(status.configuration.retention_years??null,null);
    await api('reader','operations/status',undefined,403);
    if(phase==='seed'){
      assert.equal(status.storage.committed_sequence,'0');
      assert.deepEqual((await tag({operation:'search',contains:'',max_rows:1})).tags,[]);
      for(const [k,[name,kind,rule]] of [...signals,...unfiltered].entries())
        await tag({operation:'create',tag:String(k+1),source:'1',kind,metadata:{name:k<6?name:name+'.Raw'},
          recording:{rule:k<6?rule:{mode:'all'},heartbeat_ms:600}});
      await tag({operation:'create',source:'1',tag:'11',kind:'signed',metadata:{name:'Spare'}});
      await tag({operation:'update',tag:'11',expected_revision:'1',metadata:{name:'Offline'}});
      await tag({operation:'retire',tag:'11',expected_revision:'2'});
    }
    const begin=performance.now();
    for(let i=0;i<count;i++) {
      const events=unfiltered.map((_,k)=>{
        const value={...event(k,i),tag:String(k+7),event_id:'raw-'+k+'-'+i};
        expected[k+6].push(value);
        return value;
      });
      if(phase==='seed'){
        const wait=begin+i*100-performance.now();
        if(wait>0) await delay(wait);
        const batch=await api('collector','ingest',{source:'1',epoch:'1',events});
        assert.equal(batch.receipts.length,4);
        assert(batch.receipts.every(row=>!row.replayed));
      }
      for(const [k] of signals.entries()){
      const sample=event(k,i);
      const prev=expected[k].at(-1);
      const current=sample.value.value;
      const before=prev?.value.value;
      const force=i===3,reconnected=i===24;
      const selected=!prev||force||reconnected||sample.quality.class!==prev.quality.class||
        BigInt(sample.event_time.unix_nanos)-BigInt(prev.event_time.unix_nanos)>=600000000n||
        [Math.abs(current-before)>0.5,Math.abs(current-before)>1,
          Math.floor(i*100/500)!==Math.floor(Number(BigInt(prev.event_time.unix_nanos)%10000000000n)/500000000),
          before!==current,before!==current,true][k];
      if(selected) expected[k].push(sample);
      if(phase!=='seed') continue;
      const body={source:'1',epoch:'1',event:sample,number:String(i+1),force,reconnected};
      const live=()=>api('collector','ingest/live',body);
      assert.equal((await live()).outcome,selected?'stored':'filtered','signal '+k+' tick '+i);
      if(i===1) assert.equal((await live()).outcome,selected?'replayed':'filtered');
      }
    }
    const elapsed=performance.now()-begin;
    if(phase==='seed') assert(elapsed<10000,'Excessive backlog for the short functional test');
    const backfill={source:'1',epoch:'1',events:[event(0,-1)]};
    expected[0].unshift(backfill.events[0]);
    if(phase==='seed') assert.equal((await api('collector','ingest',backfill)).receipts[0].replayed,false);
    assert.equal((await api('collector','ingest',backfill)).receipts[0].replayed,true);
    for(const [k,rows] of expected.entries()) {
      const query=await api('reader','history/query',{mode:'compare',tag:String(k+1),max_rows:100,
        range:{start_ns:'1767225599000000000',end_ns:'1767225606000000000'}});
      assert.deepEqual(query.original.map(row=>row.event),rows);
      assert.deepEqual(query.latest,query.original);
    }
    if(phase==='restart') await api('backup','operations/backup',{name:'process'},201);
    console.log(phase,expected.flat().length,'exact retained observations',retries,'busy retries',
      phase==='seed'?((count*expected.length*1000)/elapsed).toFixed(1)+' submitted values/s':'reconciled');
  } finally {for(const agent of agents.values()) agent.destroy();}
}

if(import.meta.main) {
  assert(process.env.GITHUB_ACTIONS==='true'&&process.env.RUNNER_ENVIRONMENT==='github-hosted'&&
    process.env.GITHUB_REPOSITORY==='dim-zografos/rustyhistorian'&&process.env.GITHUB_REF_PROTECTED==='true'&&
    process.env.GITHUB_ACTOR==='dim-zografos'&&process.env.GITHUB_TRIGGERING_ACTOR===process.env.GITHUB_ACTOR&&
    process.env.GITHUB_EVENT_NAME==='workflow_dispatch');
  await exercise(process.argv[2],process.argv[3]);
}
