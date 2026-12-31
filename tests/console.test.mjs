// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { setImmediate } from 'node:timers/promises';

const directory=new URL('../crates/rustyhistorian/src/https/console/',import.meta.url);
const script=readFileSync(new URL('view.js',directory),'utf8');
const page=readFileSync(new URL('index.html',directory),'utf8');

function consoleView(view,fetch) {
  const elements=new Map();
  for(const [,id] of page.matchAll(/\bid="([^"]+)"/g)) {
    const button={};
    elements.set(id,{
      textContent:'',value:'',classList:{toggle(){}},querySelector:()=>button,
      addEventListener(type,fn){this[type]=fn;},
      prepend(child){this.first=child;},
    });
  }
  function element(id) {
    assert(elements.has(id),'Unknown element '+id);
    return elements.get(id);
  }
  const document={body:{dataset:{view}},getElementById:element,addEventListener(){},createElement:()=>({})};
  runInNewContext(script,{document,fetch,AbortSignal,performance,setInterval(){}},{timeout:2000});
  return element;
}

test('operator view reports fenced writer, stale snapshots and draft-only settings',async()=>{
  const snapshot={
    uptime_seconds:'7',
    configuration:{listen:'127.0.0.1:8086',archive_interval_ms:500,query_timeout_ms:8000,
      clients:4,retention_seconds:null,backup_enabled:true},
    load:{queued_ingest_batches:0,busy_responses:'0',active_history_jobs:0,max_history_jobs:2},
    ingest:{successful_transactions:'0',new_observations:'0',replayed_observations:'0'},
    queries:{successful:'0',timed_out:'0'},
    maintenance:{compactions:'2',archive_errors:'0',maintenance_errors:'1'},
    storage:{backend:'native',live_rows:'20',archived_rows:'15',unarchived_rows:'5',
      journal_file_bytes:'100',wal_file_bytes:'70',shm_file_bytes:'80',
      native_wal:{bytes:'10',limit_bytes:'2048',requires_recovery:true},
      active_archive_bytes:'500',active_segments:'2',expired_identities:'3',
      retained_from_ns:'-9223372036854775808',pending_expiration:'1'}
  };
  let requests=0;
  const get=consoleView('operations',async(path,options)=>{
    requests++;
    assert.equal(path,'/v2/operations/status');
    assert.equal(options.method,'GET');
    if(requests===2) throw new Error('offline');
    return Response.json(snapshot);
  });
  await setImmediate();
  assert.equal(get('connection').textContent,'Recovery required');
  assert.equal(get('writer-state').textContent,'Recovery required');
  assert.equal(get('archive-meter').value,75);
  assert.equal(get('maintenance-errors').textContent,'1');
  assert.equal(get('retained-from').textContent,'No time cutoff');
  get('settings-form').submit({preventDefault(){}});
  assert.equal(JSON.parse(get('patch').textContent).retention_seconds,null);
  assert.equal(requests,1);
  await get('refresh').click();
  assert.equal(get('connection').textContent,'Connection unavailable');
  assert.match(get('event-list').first.textContent,/stale/);
  snapshot.storage.native_wal.requires_recovery=false;
  await get('refresh').click();
  assert.equal(get('connection').textContent,'Connected');
  snapshot.storage.low_space=true;
  snapshot.configuration.retention_years=10;
  await get('refresh').click();
  assert.equal(get('writer-state').textContent,'Stopped · low disk space');
  assert.equal(get('retention').textContent,'10 years');
  get('retention-unit').value='months';
  get('retention-setting').value='1';
  get('settings-form').submit({preventDefault(){}});
  const patch=JSON.parse(get('patch').textContent);
  assert.equal(patch.retention_seconds,null);
  assert.equal(patch.retention_months,1);
  assert.equal(patch.retention_years,null);
});

test('history remains a table without a plot',()=>{
  const html=readFileSync('crates/rustyhistorian/src/https/console/history.html','utf8');
  assert.match(html,/<table/);
  assert.doesNotMatch(html,/id="(?:plot|trend)"/);
});

test('backup view clears a previous restore command after ambiguous or rejected capture',async()=>{
  const replies=[Response.json({name:'one',copied_bytes:'4096',committed_sequence:'42',archived_sequence:'41'}),
    null,Response.json({code:'backup_exists'},{status:409})];
  const get=consoleView('backup',async(path,options)=>{
    assert.equal(path,'/v2/operations/backup');
    assert.equal(options.method,'POST');
    const reply=replies.shift();
    if(!reply) throw new Error('connection lost');
    return reply;
  });
  const submit=()=>get('backup-form').submit({preventDefault(){}});
  get('backup-name').value='one';
  await submit();
  assert.match(get('restore-command').textContent,/backup-one/);
  await submit();
  assert.match(get('backup-result').textContent,/unknown/);
  assert.doesNotMatch(get('restore-command').textContent,/backup-one/);
  await submit();
  assert.match(get('backup-result').textContent,/already exists/);
  assert.equal(get('backup-name').disabled,false);
  assert.equal(replies.length,0);
});
