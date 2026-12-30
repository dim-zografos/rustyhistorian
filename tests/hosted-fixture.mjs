// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Prepare synthetic clients on a fresh hosted machine before service registration.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { join, resolve } from 'node:path';
import { once } from 'node:events';
import { command, provisionTls, session } from '../benchmarks/sustained-lab.mjs';

const env=process.env;
assert(env.GITHUB_ACTIONS==='true' && env.RUNNER_ENVIRONMENT==='github-hosted' &&
  env.GITHUB_REPOSITORY==='dim-zografos/rustyhistorian' && env.GITHUB_ACTOR==='dim-zografos' &&
  env.GITHUB_TRIGGERING_ACTOR===env.GITHUB_ACTOR &&
  (env.GITHUB_REF==='refs/heads/main' ||
    (env.GITHUB_REF==='refs/tags/v1.0.0-rc.2' && env.GITHUB_REF_PROTECTED==='true')) &&
  env.GITHUB_EVENT_NAME==='workflow_dispatch', 'Requires an isolated hosted runner');
const [file,lab,...extra]=process.argv.slice(2);
assert(file && lab && !extra.length);
const binary=resolve(file);
const state=join(lab,'state');
const listener=createServer();
listener.listen(0,'127.0.0.1');
await once(listener,'listening');
const { port }=listener.address();
listener.close();
await once(listener,'close');
await provisionTls(lab,[8],500,0,'openssl','127.0.0.1:'+port,
  {telemetry:true,backupAt:1,administration:true});
if (process.platform==='linux') {
  const path=join(lab,'server.json');
  const config=JSON.parse(await readFile(path,'utf8'));
  config.backup_directory='/var/backups/rustyhistorian';
  await writeFile(path,JSON.stringify(config));
}
command(binary,['init',state]);
await session(binary,state,send=>send({op:'register_source',source:1,epoch:1}));
console.log(port);
