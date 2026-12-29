// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Exercise the installed-service client on a disposable foreground store.
// No installation, privileged service operations or persistent trust changes.
import { mkdtempDisposable, statfs } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';
import { command, provisionTls, session, start } from '../benchmarks/sustained-lab.mjs';

const [exe,openssl='openssl',...extra]=process.argv.slice(2);
assert(exe && !extra.length);
const binary=resolve(exe);
const volume=await statfs(resolve('.'));
assert(volume.bavail*volume.bsize>=9*1024**3);
process.umask(0o077);
await using temp=await mkdtempDisposable(join(process.cwd(),'.tls-rotation-'));
const lab=temp.path;
const client=fileURLToPath(new URL('./installed-client.mjs',import.meta.url));
const state=join(lab,'state');
command(binary,['init',state]);
await session(binary,state,send=>send({op:'register_source',source:1,epoch:1}));
await provisionTls(lab,[8],500,0,openssl,'127.0.0.1:0',{telemetry:true,backupAt:1,administration:true});
for(const phase of ['seed','restart','restore']) {
  const reopened=join(lab,'reopened');
  if(phase==='restore') command(binary,['restore',join(lab,'backups','backup-installed'),reopened]);
  const server=await start(binary,lab,phase==='restore'?reopened:state,phase+'.log',false);
  try {
    const message=command(process.execPath,[client,phase,lab,server.address.split(':')[1]]);
    assert.match(message,/verified/);
  } finally { await server.terminate(); }
}
console.log('Installed-service client passed its foreground rehearsal for seed, reopen and restore.');
