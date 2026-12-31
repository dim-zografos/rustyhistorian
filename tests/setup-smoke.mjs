// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from 'node:assert/strict';
import {mkdtempDisposable,mkdir,statfs} from 'node:fs/promises';
import {createServer} from 'node:net';
import {once} from 'node:events';
import {join,resolve} from 'node:path';
import {start,command} from '../benchmarks/sustained-lab.mjs';
import {exercise} from './installed-process.mjs';

const [bundle,helper]=process.argv.slice(2);
assert(process.platform==='win32'&&bundle&&helper);
const server=resolve(bundle,'rustyhistorian.exe');
const admin=resolve(bundle,'rustyhistorian-admin.exe');
const stat=await statfs('.');
assert(stat.bavail*stat.bsize>=9*1024**3);
await mkdir('dist',{recursive:true});
await using lab=await mkdtempDisposable(resolve('dist/setup-smoke-'));
const root=join(lab.path,'root');
const listener=createServer();
listener.listen(0,'127.0.0.1');
await once(listener,'listening');
const port=listener.address().port;
listener.close();
await once(listener,'close');
command(resolve(helper),[root,server,String(port)]);
for(const phase of ['seed','restart','restore']){
  const state=join(root,phase==='restore'?'restored':'data');
  if(phase==='restore') command(server,['restore',join(root,'backups/backup-process'),state]);
  const instance=await start(server,root,state,phase+'.log',false,'config/server.json');
  try {
    assert.equal(instance.address,'127.0.0.1:'+port);
    command(admin,['--probe',join(root,'access/admin.json')]);
    await exercise(root,phase);
  } finally {await instance.terminate();}
}
