// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Private self-contained loopback lab. No system trust changes or clock adjustments.
import assert from 'node:assert/strict';
import { X509Certificate } from 'node:crypto';
import { get } from 'node:https';
import { mkdir, mkdtempDisposable, readFile, statfs, writeFile } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { command, provisionTls, start } from '../benchmarks/sustained-lab.mjs';

const [exe,openssl='openssl',...extra]=process.argv.slice(2);
assert(exe && !extra.length);
const binary=resolve(exe);
process.umask(0o077);
const volume=await statfs(process.cwd());
assert(volume.bavail*volume.bsize>=9*1024**3);
await using temp=await mkdtempDisposable(join(process.cwd(),'.tls-rotation-'));
const lab=temp.path, state=join(lab,'state');
const read=name=>readFile(join(lab,name));
await provisionTls(lab,[1],500,0,openssl);
command(binary,['init',state]);
const initial=JSON.parse((await read('server.json')).toString('utf8'));
const ca=await read('ca.pem'), key=await read('reader.key'), current=await read('reader.pem');
const options={cwd:lab,stdio:['ignore','pipe','pipe']};
await mkdir(join(lab,'issued'));
await writeFile(join(lab,'index.txt'),'');
await writeFile(join(lab,'serial'),'65\n');
await writeFile(join(lab,'ca.cnf'),`[ca]
default_ca=lab
[lab]
database=index.txt
serial=serial
new_certs_dir=issued
certificate=ca.pem
private_key=ca.key
default_md=sha256
policy=local
[local]
commonName=supplied
`);
command(openssl,['ca','-batch','-config','ca.cnf','-in','reader.csr','-notext',
  '-startdate','200101000000Z','-enddate','200102000000Z','-extfile','reader.extensions','-out','expired.pem'],options);
command(openssl,['x509','-req','-in','reader.csr','-CA','ca.pem','-CAkey','ca.key',
  '-set_serial','102','-days','2','-extfile','reader.extensions','-out','renewed.pem'],options);
const expired=await read('expired.pem'), renewed=await read('renewed.pem');
const fingerprint=der=>new X509Certificate(der).fingerprint256.replaceAll(':','').toLowerCase();
assert(new Date(new X509Certificate(expired).validTo)<new Date());
for(const leaf of [current,expired,renewed]) {
  assert(new X509Certificate(leaf).verify(new X509Certificate(ca).publicKey));
}
assert.notEqual(fingerprint(current),fingerprint(renewed));
const permission={role:'reader',tags:['1']};
const leaf=cert=>({certificate_sha256:fingerprint(cert),permission});
const accepted=async (address,cert)=>{
  return new Promise((ok,fail)=>{
    get('https://'+address+'/v2/health',{agent:false,ca,minVersion:'TLSv1.3',rejectUnauthorized:true,
      ...(cert?{cert,key}:{}),signal:AbortSignal.timeout(8000)},res=>{
      res.resume();
      ok(res.statusCode);
    }).on('error',fail);
  });
};
const denied=error=>error.code==='ECONNRESET' || /^ERR_SSL_.*ALERT_/.test(error.code);
for(const [name,active,retired] of [['before',current,renewed],['after',renewed,current]]) {
  const file=name+'.json';
  await writeFile(join(lab,file),JSON.stringify({...initial,clients:[leaf(active),leaf(expired)]}),{flag:'wx'});
  command(binary,['check-config',join(lab,file)]);
  const server=await start(binary,lab,state,name+'.log',false,file);
  try {
    assert.equal(await accepted(server.address,active),200);
    await assert.rejects(accepted(server.address,retired),denied);
    await assert.rejects(accepted(server.address,expired),denied);
    await assert.rejects(accepted(server.address,undefined),denied);
    assert.equal(await accepted(server.address,active),200);
  } finally { await server.terminate(); }
}
console.log('Loopback mTLS rotation verified. Missing, unpinned and expired clients received no HTTP response.');
