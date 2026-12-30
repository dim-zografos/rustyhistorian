// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// The optional screenshot path is only for the separate QA build.
import assert from 'node:assert/strict';
import { join,resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { access,readFile,mkdtempDisposable,statfs,writeFile } from 'node:fs/promises';
import { command,provisionTls,session,start } from '../benchmarks/sustained-lab.mjs';

const [server,admin,openssl='openssl',png,...extra]=process.argv.slice(2);
assert(server && admin && !extra.length);
process.umask(0o077);
const volume=await statfs(process.cwd());
assert(volume.bavail*volume.bsize >= 9*1024**3);
await using lab=await mkdtempDisposable(join(process.cwd(),'.admin-test-'));
const state=join(lab.path,'state'),binary=resolve(server);
command(binary,['init',state]);
await session(binary,state,async send=>{
  for (const source of [1,2,3,4]) await send({op:'register_source',source,epoch:1});
  const tags=[
    ['Feed.FlowRate',1,'unsigned','L/min','Inlet flow'],
    ['Feed.Pressure',1,'float','bar','Delivery pressure'],
    ['Feed.ValveOpen',1,'boolean',null,'Inlet valve position'],
    ['Boiler.SteamFlow',2,'float','kg/h','Main steam line'],
    ['Boiler.Temperature',2,'float','°C','Steam outlet temperature'],
    ['Boiler.Mode',2,'text',null,'Current operating mode'],
    ['Reactor.AgitatorSpeed',3,'unsigned','rpm','Agitator motor'],
    ['Reactor.Level',3,'float','%','Fill level'],
    ['Reactor.Pressure',3,'float','bar','Vessel pressure'],
    ['Reactor.Temperature',3,'float','°C','Jacket temperature'],
    ['Cooling.PumpRunning',4,'boolean',null,'Circulation pump'],
    ['Cooling.ReturnTemp',4,'float','°C','Return water temperature'],
    ['Cooling.Setpoint',4,'signed','°C','Target temperature'],
    ['Cooling.FlowRate',4,'float','L/min','Chilled water flow'],
  ];
  for (const [index,[name,source,kind,engineering_unit,description]] of tags.entries())
    await send({op:'create_tag',tag:{id:index+1,source,kind},metadata:{name,description,engineering_unit}});
  const recording={rule:{mode:'percentage_delta',percent:0.5,low:0,high:1200},heartbeat_ms:60000};
  const rev=await send({op:'set_recording',tag:4,expected_revision:1,recording});
  assert.equal(rev.revision,2);
  assert.deepEqual(await send({op:'recording',tag:4}),recording);
  const live=number=>send({op:'ingest_live',sample:{source:2,epoch:1,number,event:{
    tag:4,event_id:'steam-'+number,event_time:{unix_nanos:JSON.rawJSON(String(1767225600000000000n+BigInt(number)*1000000000n)),precision:9},
    value:{type:'float',value:550+number},quality:{class:'good'}
  }}});
  assert.equal((await live(1)).outcome,'stored');
  assert.equal((await live(1)).outcome,'replayed');
  assert.deepEqual(await live(2),{outcome:'filtered'});
  for(let n=0;n<3;n++){
    const events=Array.from({length:512},(_,i)=>({
      tag:1,event_id:'s-'+n+'-'+i,event_time:{unix_nanos:JSON.rawJSON(String(1767225600000000000n+BigInt(n*512+i)*1000000000n)),precision:9,offset_minutes:null},
      value:{type:'unsigned',value:428+i%5},quality:{class:'good',original:null}
    }));
    await send({op:'ingest',batch:{source:1,epoch:1,events}});
    await send({op:'flush'});
  }
});
await provisionTls(lab.path,[1],1000,0,openssl,'127.0.0.1:0',{telemetry:true,backupAt:1,administration:true});
const serverFile=join(lab.path,'server.json');
await writeFile(serverFile,JSON.stringify({...JSON.parse(await readFile(serverFile)),retention_years:10}));
const app=await start(binary,lab.path,state,'server.log',false);
const port=Number(app.address.split(':').at(-1));
const profile={role:'operator',port,ca:'ca.pem',certificate:'operator.pem',key:'operator.key'};
const file=join(lab.path,'admin.json');
function call(action,success,settings={}){
  const child=spawnSync(resolve(admin),[action,file],{timeout:30000,windowsHide:true,encoding:'utf8',...settings});
  assert.ifError(child.error);
  assert.equal(child.status,success?0:1,child.stderr);
}
try {
  assert.equal(app.backend,'native');
  for(const candidate of [
    {...profile,additional:[{role:'operator',certificate:'operator.pem',key:'operator.key'}]},
    {...profile,additional:[{role:'reader',certificate:'../reader.pem',key:'reader.key'}]},
    {...profile,host:'remote.invalid'},
    {...profile,certificate:'reader.pem',key:'reader.key'},
    {...profile,key:'reader.key'},
    {...profile,ca:'reader.pem'},
  ]) {
    await writeFile(file,JSON.stringify(candidate));
    call('--probe',false);
  }
  await writeFile(file,JSON.stringify(profile));
  call('--probe',true);
  // Startup must find only the per-user profile, even with a different current directory.
  const env={...process.env,LOCALAPPDATA:lab.path,XDG_CONFIG_HOME:lab.path};
  const config=join(lab.path,process.platform==='win32'?'RustyHistorian':'rustyhistorian');
  const {mkdir,copyFile}=await import('node:fs/promises');
  await mkdir(config);
  for (const name of ['admin.json','ca.pem','operator.pem','operator.key'])
    await copyFile(join(lab.path,name),join(config,name));
  // A file with the same name in the working directory must have no influence.
  await writeFile(file,JSON.stringify({...profile,host:'remote.invalid'}));
  const auto=spawnSync(resolve(admin),['--probe'],{env,cwd:lab.path,windowsHide:true,encoding:'utf8',timeout:15000});
  assert.equal(auto.status,0,auto.stderr);
  await writeFile(file,JSON.stringify(profile));
  console.log('Native console verified loopback mTLS, server identity, mismatched key and role denial.');
  if(png){
    const dest=resolve(png);
    await assert.rejects(access(dest),{code:'ENOENT'});
    if(dest.endsWith('.png')) {
      call('--capture-operator',true,{env:{...process.env,RUSTYHISTORIAN_TEST_CAPTURE:dest}});
      await access(dest);
    } else {
      await mkdir(dest);
      const additional=['tag_admin','reader','backup'].map(role=>({role,certificate:role+'.pem',key:role+'.key'}));
      await writeFile(file,JSON.stringify({...profile,additional}));
      call('--probe',true);
      for(const view of ['tags','overview','sources','storage','backup','settings','history','properties','setup']) {
        const path=join(dest,view+'.png');
        const capture=spawnSync(resolve(admin),['--capture',file,view],{
          timeout:30000,windowsHide:true,encoding:'utf8',env:{...process.env,RUSTYHISTORIAN_TEST_CAPTURE:path}
        });
        assert.ifError(capture.error);
        assert.equal(capture.status,0,capture.stderr);
        await access(path);
        console.log('Captured '+view);
      }
    }
  }
  // An existing profile remains valid and the service still responds after window exit.
  call('--probe',true);
} finally {
  await app.terminate();
}
command(binary,['run',state],{input:'{"op":"storage_status"}\n'});
console.log('After desktop exit the store still opens independently.');
