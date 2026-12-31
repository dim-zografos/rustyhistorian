// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// From the source tree. Fresh synthetic keys, loopback and an empty disposable root only.
import { checkWire, allRoutes } from '../tests/check-wire.mjs';
import assert from 'node:assert/strict';
import { unlinkSync } from 'node:fs';
import { mkdtemp, writeFile, readFile, mkdir } from 'node:fs/promises';
import { get } from 'node:https';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { command, createClient, provisionTls, session, start } from '../benchmarks/sustained-lab.mjs';

const localBuild = join(process.env.CARGO_TARGET_DIR || 'target','release',
  process.platform==='win32' ? 'rustyhistorian.exe' : 'rustyhistorian');
const [exe=localBuild, openssl='openssl', mode, ...extra] = process.argv.slice(2);
assert(exe && !extra.length && [undefined,'--capture','--serve','--clients'].includes(mode));
const binary = resolve(exe);
process.umask(0o077);
const lab = await mkdtemp(join(tmpdir(),'rustyhistorian-first-'));
// Remove only private keys created in this process's fresh synthetic directory.
process.once('exit',()=>{
  for(const name of ['server','ca','reader','operator','collector','backup','history_editor','tag_admin']) {
    try { unlinkSync(join(lab,name+'.key')); }
    catch(error) { if(error.code!=='ENOENT') console.warn('Check the temporary key directory'); }
  }
});
const state = join(lab,'state');
command(binary,['init',state]);
await session(binary,state,send => send({op:'register_source',source:1,epoch:1}));
await provisionTls(lab,[8],500,0,openssl,'127.0.0.1:0',{telemetry:true,backupAt:1,administration:true});
command(binary,['check-config',join(lab,'server.json')]);
const template=JSON.parse(await readFile(new URL('./server.example.json',import.meta.url),'utf8'));
const testConfig=JSON.parse(await readFile(join(lab,'server.json'),'utf8'));
assert.equal(template.listen,'127.0.0.1:8086');
assert.equal(template.clients.length,2);
for(const name of ['server_certificate','server_key','client_ca']) template[name]=testConfig[name];
for(const client of template.clients) {
  const identity=testConfig.clients.find(c=>c.permission.role===client.permission.role);
  assert.deepEqual(client.permission,identity.permission);
  client.certificate_sha256=identity.certificate_sha256;
}
const samplePath=join(lab,'example.json');
await writeFile(samplePath,JSON.stringify(template),{flag:'wx'});
command(binary,['check-config',samplePath]);
let app = await start(binary,lab,state,'run.log',false);
const clients = new Map();
async function api(name,path,body,status=200) {
  if (!clients.has(name)) clients.set(name,await createClient(lab,name,1,15000));
  const client = clients.get(name);
  const r = body ? await client.post(app.address,'/v2/'+path,body) : await client.get(app.address,'/v2/'+path);
  assert.equal(r.status,status,path+' '+JSON.stringify(r.data));
  checkWire(path,body,status,r.data);
  return r.data;
}
async function asset(identity,path) {
  const [ca,key,cert] = await Promise.all(['ca.pem',identity+'.key',identity+'.pem'].map(f=>readFile(join(lab,f))));
  return new Promise((ok,fail)=>{
    get('https://'+app.address+path,{ca,key,cert,agent:false,minVersion:'TLSv1.3',signal:AbortSignal.timeout(10000)},res=>{
      if (res.statusCode!==200 || !res.headers['content-security-policy']?.includes("frame-ancestors 'none'")) {
        res.resume();
        return fail(new Error('Invalid asset response '+path));
      }
      let data='';
      res.setEncoding('utf8').on('data',chunk=>{data+=chunk;}).on('end',()=>ok(data)).on('error',fail);
    }).on('error',fail);
  });
}
async function capture(identity,route,payload,dir) {
  const html = await asset(identity,'/'+route);
  const css = await asset(identity,'/'+route+'/style.css');
  const js = await asset(identity,'/'+route+'/view.js');
  assert(html.includes('RustyHistorian') && css.length>500 && js.length>500);
  const mark = (await readFile(new URL('../assets/brand/mark.svg', import.meta.url), 'utf8')).trim();
  assert(html.replaceAll('\r\n', '\n').includes(mark.replaceAll('\r\n', '\n')),
    route + ' must display the project mark offline');
  if (mode!=='--capture') return;
  // Render the verified assets offline with this specific synthetic response. Never save a key.
  const snapshot = JSON.stringify(payload).replaceAll('<','\\u003c');
  const fill = route==='history' ? `
    document.getElementById('tag').value='8';
    document.getElementById('start').value='1735689600000000000';
    document.getElementById('end').value='1735689660000000000';
    document.getElementById('history-query').requestSubmit();` : '';
  const script = '<script>window.fetch=async()=>new Response(JSON.stringify('+snapshot+'));<\/script>'+
    '<script>'+js+'<\/script><script>'+fill+'<\/script>';
  await writeFile(join(dir,route+'.html'),html
    .replace(/<link rel="stylesheet"[^>]+>/,()=>'<style>'+css+'</style>')
    .replace(/<script src="[^"]+" defer><\/script>/,'')
    .replace('</body>',()=>script+'</body>'),{flag:'wx'});
}
const event = (i,value) => ({tag:'8',event_id:'line-8-'+i,
  event_time:{unix_nanos:String(1735689600000000000n+BigInt(i)*1000000000n),precision:9,offset_minutes:0},
  value:{type:'float',value},quality:{class:'good',original:{scheme:'source',code:192,mapping_revision:1}}});
const batch = events => ({source:'1',epoch:'1',events});
const compare = {mode:'compare',tag:'8',range:{start_ns:'1735689600000000000',end_ns:'1735689660000000000'},max_rows:512};
let versions;
try {
  assert.equal(app.backend,'native');
  await api('reader','health');
  await api('tag_admin','admin/tags',{operation:'create',tag:'8',source:'1',kind:'float',
    metadata:{name:'Line 8 discharge pressure',description:'Synthetic process',engineering_unit:'bar'}},201);
  const first = batch([event(0,5.2)]);
  const saved = await api('collector','ingest',first);
  console.log('First receipt',saved.receipts[0]);
  assert.equal(saved.receipts[0].replayed,false);
  assert.equal((await api('collector','ingest',first)).receipts[0].replayed,true);
  const submission=JSON.parse(command(process.execPath,['examples/send.mjs','--send-example',lab,app.address.split(':')[1]]));
  assert.deepEqual(submission.receipts,[{...saved.receipts[0],replayed:true}]);
  await api('reader','ingest',first,403);
  const other = Array.from({length:59},(_,j)=>event(j+1,
    Number((5.2+0.12*Math.sin(j/5)+0.04*Math.sin(j/2)+(j>=19&&j<27?0.35:0)).toFixed(3))));
  await api('collector','ingest',batch(other.reverse()));
  const intervals={mode:'intervals',tag:'8',range:compare.range,width_ns:'10000000000',version:'original'};
  const {buckets}=await api('reader','history/query',intervals);
  assert.equal(buckets.length,6);
  assert(buckets.every(b=>b.good==='10' && b.count==='10' && b.status==='valid'));
  assert.equal(buckets[0].first.event.event_id,'line-8-0');
  assert.equal(buckets[5].last.event.event_id,'line-8-59');
  await api('reader','history/query',{...intervals,tag:'9'},403);
  const point = await api('reader','history/query',{mode:'first',version:'original',tag:'8',range:compare.range});
  assert.deepEqual(point.observation.event,first.events[0]);
  console.log('First ORIGINAL',point.observation.event);
  const frontier = await api('history_editor','history/frontier');
  const correction = {operation:'correct',batch:batch(Array.from({length:8},(_,j)=>event(j+20,
    Number((5.2+0.12*Math.sin((j+19)/5)).toFixed(3))))),
    end_ns:event(28,0).event_time.unix_nanos,reason:'Synthetic calibration',...frontier};
  await api('history_editor','history/write',correction);
  await api('collector','history/write',correction,403);
  versions=await api('reader','history/query',compare);
  assert.equal(versions.original.length,60);
  assert.equal(versions.latest.length,60);
  assert.notDeepEqual(versions.original[20].event.value,versions.latest[20].event.value);
  // Separate occurrence before the displayed window, then a point correction.
  const prior=event(-1,4.7);
  const original={operation:'import_original',batch:batch([prior])};
  await api('history_editor','history/write',original);
  const pointEdit={operation:'correct',batch:batch([event(-1,4.8)]),reason:'Prior calibration',
    ...await api('history_editor','history/frontier')};
  await api('history_editor','history/write',pointEdit);
  assert.equal((await api('history_editor','history/write',pointEdit)).receipts[0].replayed,true);
  await api('history_editor','history/write',{...pointEdit,reason:'Stale guard'},409);
  const checkPoint=await api('reader','history/query',{...compare,range:{start_ns:prior.event_time.unix_nanos,end_ns:compare.range.start_ns}});
  assert.equal(checkPoint.original[0].event.value.value,4.7);
  assert.equal(checkPoint.latest[0].event.value.value,4.8);
  const status=await api('operator','operations/status');
  await api('reader','operations/status',undefined,403);
  const tags=body=>api('tag_admin','admin/tags',body);
  const created=await api('tag_admin','admin/tags',{operation:'create',tag:'9',source:'1',
    kind:'boolean',metadata:{name:'Auxiliary contact'}},201);
  const updated=await tags({operation:'update',tag:'9',expected_revision:created.revision,
    metadata:{name:'Spare contact'},recording:{rule:{mode:'on_change'},heartbeat_ms:5000}});
  assert.equal(created.recording.rule.mode,'all');
  assert.equal(updated.recording.rule.mode,'on_change');
  const live=(i,flags={})=>({source:'1',epoch:'1',number:String(i),
    event:{...event(i,1),tag:'9',value:{type:'boolean',value:true}},...flags});
  const sendLive=body=>api('collector','ingest/live',body);
  await api('reader','ingest/live',live(1,{force:true}),403);
  await api('collector','ingest/live',{...live(1),source:'2'},403);
  assert.equal((await sendLive(live(1))).outcome,'stored');
  assert.equal((await sendLive(live(1))).outcome,'replayed');
  assert.deepEqual(await sendLive(live(2)),{outcome:'filtered'});
  assert.deepEqual(await sendLive(live(2)),{outcome:'filtered'});
  await api('collector','ingest/live',live(2,{force:true}),409);
  assert.equal((await sendLive(live(3,{force:true}))).outcome,'stored');
  assert.equal((await sendLive(live(4,{reconnected:true}))).outcome,'stored');
  assert.equal((await tags({operation:'search',contains:'Spare',max_rows:8})).tags[0].definition.id,'9');
  await api('reader','history/query',{...compare,tag:'9'},403);
  assert.equal((await tags({operation:'retire',tag:'9',expected_revision:updated.revision})).retired,true);
  await api('backup','operations/backup',{name:'sample'},201);
  const invalid=await clients.get('backup').post(app.address,'/v2/operations/backup',{name:'../invalid'});
  assert.equal(invalid.status,400);
  assert.deepEqual(invalid.data,{code:'invalid_backup_name'});
  await api('backup','operations/backup',{name:'sample'},409);
  await api('operator','operations/backup',{name:'denied'},403);
  allRoutes();
  const dir=join(lab,'screens');
  if (mode==='--capture') await mkdir(dir);
  await capture('reader','history',versions,dir);
  await capture('operator','admin',status,dir);
  await asset('backup','/admin');
  await asset('tag_admin','/admin');
  console.log('Synthetic lab',lab);
  if (mode==='--clients') {
    const curlExe=process.env.RH_CURL??'curl';
    assert(!command(curlExe,['-q','--version']).includes('Schannel'),
      'This PEM fixture requires an OpenSSL or LibreSSL curl build. Set RH_CURL to its full path.');
    function curl(identity,body,path) {
      const result=command(curlExe,[
        '-q','--noproxy','*','--fail-with-body','--silent','--show-error','--http1.1','--tlsv1.3','--max-time','15',
        '--cacert','ca.pem','--cert',identity+'.pem','--key',identity+'.key',
        '--json','@'+resolve('examples',body),'https://'+app.address+'/v2/'+path
      ],{cwd:lab});
      return JSON.parse(result);
    }
    assert.equal(curl('collector','original.json','ingest').receipts[0].replayed,true);
    assert.deepEqual(curl('reader','query.json','history/query'),versions);
    const output=command(process.env.RH_PYTHON??'python3',['-I','examples/read.py',lab,app.address.split(':')[1]]);
    assert.match(output,/original 60/);
    assert.match(output,/latest 60/);
    const port=app.address.split(':')[1];
    assert.deepEqual(JSON.parse(command(process.execPath,['examples/read.mjs',lab,port])),versions);
    console.log('curl, JavaScript and Python confirmed both views');
    if(process.platform==='win32') {
      const rows=JSON.parse(command('pwsh',['-NoProfile','-NonInteractive','-File','examples/Read-History.ps1',
        '-PemDirectory',lab,'-CurlPath',curlExe,'-Port',port,'-AsJson']));
      assert.deepEqual(rows,versions.original);
      console.log('PowerShell with a PEM-capable curl confirmed the original history');
    }
  }
  if (mode==='--serve') {
    console.log('https://'+app.address+' • press Enter to finish and verify restore');
    await new Promise(resolve=>process.stdin.once('data',resolve));
    process.stdin.pause();
  }
} finally {
  for (const client of clients.values()) client.close();
  await app.terminate();
}
const restored=join(lab,'restored');
command(binary,['restore',join(lab,'backups','backup-sample'),restored]);
app=await start(binary,lab,restored,'restore.log',false);
try {
  clients.clear();
  assert.deepEqual(await api('reader','history/query',compare),versions);
  const tag=await api('tag_admin','admin/tags',{operation:'read',tag:'8'});
  assert.equal(tag.metadata.engineering_unit,'bar');
  console.log('Restored tag and both 60-row views match.');
} finally {
  for (const client of clients.values()) client.close();
  await app.terminate();
}
