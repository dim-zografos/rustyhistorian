// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// node read.mjs <private PEM directory> [port] • Node 26, no external dependencies
import { readFileSync } from 'node:fs';
import { request } from 'node:https';
import { join } from 'node:path';
import { once } from 'node:events';

const [directory, port='8086', ...extra]=process.argv.slice(2);
if (!directory || extra.length || !/^[1-9]\d{0,4}$/.test(port) || Number(port)>65535) {
  throw new Error('Supply the PEM directory and optional port');
}
const pem=name=>readFileSync(join(directory,name));
const body=readFileSync(new URL('./query.json',import.meta.url));
const query=request({
  host:'127.0.0.1',port:Number(port),method:'POST',path:'/v2/history/query',
  ca:pem('ca.pem'),cert:pem('reader.pem'),key:pem('reader.key'),
  rejectUnauthorized:true,minVersion:'TLSv1.3',agent:false,signal:AbortSignal.timeout(15000),
  headers:{'content-type':'application/json','content-length':body.length},
});
const received=once(query,'response');
query.end(body);
const [response]=await received;
if (response.statusCode!==200) {
  response.destroy();
  throw new Error('History unavailable, HTTP '+response.statusCode);
}
const chunks=[];
let bytes=0;
for await (const chunk of response) {
  bytes+=chunk.length;
  if (bytes>8*1024*1024) throw new Error('History response too large');
  chunks.push(chunk);
}
const json=Buffer.concat(chunks).toString('utf8');
const {original,latest}=JSON.parse(json);
if (!Array.isArray(original) || !Array.isArray(latest)) throw new Error('Expected both historical views');
process.stdout.write(json);
