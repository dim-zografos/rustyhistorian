// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Explicitly send one synthetic original to an isolated local evaluation service.
// No redirects, ambient credentials, automatic retries or SDK dependencies.
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {request} from 'node:https';
import {once} from 'node:events';

const [flag,folder,port='8086',...extra]=process.argv.slice(2);
if (flag!=='--send-example'||!folder||extra.length||!/^[1-9]\d{0,4}$/.test(port)||Number(port)>65535)
  throw new Error('Usage: node send.mjs --send-example COLLECTOR_DIRECTORY [PORT]');
const read=name=>readFileSync(join(folder,name));
const body=readFileSync(new URL('./original.json',import.meta.url));
const req=request({hostname:'127.0.0.1',port,method:'POST',path:'/v2/ingest',agent:false,
  ca:read('ca.pem'),cert:read('collector.pem'),key:read('collector.key'),
  rejectUnauthorized:true,minVersion:'TLSv1.3',signal:AbortSignal.timeout(15000),
  headers:{'content-type':'application/json','content-length':body.length}});
const pending=once(req,'response');
req.end(body);
const [response]=await pending;
let text='';
response.setEncoding('utf8');
for await(const chunk of response){
  if(text.length+chunk.length>64*1024) throw new Error('Oversized response. Check the original before retrying.');
  text+=chunk;
}
if(response.statusCode!==200) throw new Error('HTTP '+response.statusCode+'. Preserve original.json and follow api-v2.md.');
const {receipts}=JSON.parse(text);
if(receipts?.length!==1||receipts[0].event_id!=='line-8-0'||typeof receipts[0].replayed!=='boolean'||
    typeof receipts[0].position?.sequence!=='string'||typeof receipts[0].received_ns!=='string')
  throw new Error('Unexpected receipt. Keep the original unchanged.');
process.stdout.write(text);
