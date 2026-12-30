// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// The optional screenshot path is only for the separate QA build.
import assert from 'node:assert/strict';
import { join,resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { access,mkdtempDisposable,statfs,writeFile } from 'node:fs/promises';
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
  await send({op:'register_source',source:1,epoch:1});
  await send({op:'create_tag',tag:{id:1,source:1,kind:'unsigned'},metadata:{name:'Synthetic flow'}});
  for(let n=0;n<3;n++){
    const events=Array.from({length:512},(_,i)=>({
      tag:1,event_id:'s-'+n+'-'+i,event_time:{unix_nanos:1+n*512+i,precision:9,offset_minutes:null},
      value:{type:'unsigned',value:i},quality:{class:'good',original:null}
    }));
    await send({op:'ingest',batch:{source:1,epoch:1,events}});
    await send({op:'flush'});
  }
});
await provisionTls(lab.path,[1],1000,0,openssl,'127.0.0.1:0',{telemetry:true,backupAt:1,administration:true});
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
  console.log('Native console verified loopback mTLS, server identity, mismatched key and role denial.');
  if(png){
    const dest=resolve(png);
    await assert.rejects(access(dest),{code:'ENOENT'});
    call('--capture-operator',true,{env:{...process.env,RUSTYHISTORIAN_TEST_CAPTURE:dest}});
    await access(dest);
  }
} finally {
  await app.terminate();
}
command(binary,['run',state],{input:'{"op":"storage_status"}\n'});
console.log('After desktop exit the store still opens independently.');
