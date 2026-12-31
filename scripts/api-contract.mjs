// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Schema source. Run with --write to regenerate docs/openapi.json.
import { readFileSync,writeFileSync } from 'node:fs';
import assert from 'node:assert/strict';
const ref = name=>({$ref:'#/components/schemas/'+name});
const shape = (properties,optional=[])=>({type:'object',additionalProperties:false,properties,
  required:Object.keys(properties).filter(k=>!optional.includes(k))});
const list = (items,bounds={})=>({type:'array',items,...bounds});
const alt = (...oneOf)=>({oneOf});
const nullable = schema=>alt(schema,{type:'null'});
const text={type:'string'}, integer={type:'integer'}, number={type:'number'}, bool={type:'boolean'};
const id={...text,pattern:'^[1-9][0-9]{0,18}$',description:'Positive signed 64-bit identifier'};
const decimal={...text,pattern:'^(0|-?[1-9][0-9]{0,18})$',description:'Signed 64-bit decimal'};
const count={...text,pattern:'^(0|[1-9][0-9]{0,19})$',description:'Unsigned decimal'};
const limit={...integer,minimum:1,maximum:4096};
const status={enum:['valid','partial','missing','invalid']};
const versions={enum:['original','latest'],default:'latest'};
const name={...text,pattern:'^[a-z0-9-]{1,64}$'};
const kinds={float:number,signed:decimal,unsigned:count,text:{...text,description:'At most 16384 UTF-8 bytes'},boolean:bool};
const identifier={...text,pattern:'^[a-zA-Z0-9_.:-]+$'};
const range=ref('Range'), tag=id, position=ref('Position'), batch=ref('Batch'), metadata=ref('Metadata');
const row=ref('Observation'), rows=list(row), kind={enum:Object.keys(kinds)};
const action=(operation,p,o)=>shape({operation:{const:operation},...p},o);
const query=(m,p,o=[])=>shape({mode:{const:m},...p,version:versions},[...o,'version']);
const counters={type:'object',additionalProperties:true};
const period=maximum=>nullable({...integer,minimum:1,maximum});
const configuration={...counters,description:'A single global expiry period. All null disables automatic advancement.',
  properties:{retention_seconds:period(9223372036),retention_months:period(3600),retention_years:period(300)}};
const storage={...counters,properties:{available_bytes:count,recovery_reserve_bytes:count,
  low_space:{...bool,description:'True at or below the recovery reserve. A proposed write can be refused sooner if it does not fit.'}}};
const milliseconds={...integer,minimum:1,maximum:4294967295};
const recording=ref('Recording');
const receipt=shape({event_id:text,position,received_ns:decimal,replayed:bool});
const schemas={
  Recording:shape({rule:alt(
    shape({mode:{enum:['all','on_change']}}),
    shape({mode:{const:'cyclic'},interval_ms:milliseconds}),
    shape({mode:{const:'absolute_delta'},threshold:{...number,minimum:0}}),
    shape({mode:{const:'percentage_delta'},percent:{...number,minimum:0,maximum:100},low:number,high:number})),
    heartbeat_ms:milliseconds},['heartbeat_ms']),
  Range:shape({start_ns:decimal,end_ns:nullable(decimal)},['end_ns']),
  Position:shape({sequence:id,row:integer}),
  Metadata:shape({name:text,description:nullable(text),engineering_unit:nullable(text)},['description','engineering_unit']),
  Tag:shape({definition:shape({id,source:id,kind}),revision:id,metadata,recording,retired:bool,changed_ns:nullable(decimal)}),
  TagRequest:alt(action('search',{contains:text,max_rows:limit}),action('read',{tag,revision:nullable(id)},['revision']),
    action('create',{tag,source:id,kind,metadata,recording},['recording']),action('update',{tag,expected_revision:id,metadata,recording},['recording']),
    action('retire',{tag,expected_revision:id})),
  Value:alt(...Object.entries(kinds).map(([type,value])=>shape({type:{const:type},value}))),
  Quality:shape({class:{enum:['good','bad','uncertain','unknown']},original:nullable(shape({
    scheme:{...identifier,maxLength:64},code:{...integer,minimum:0,maximum:4294967295},
    mapping_revision:{...integer,minimum:1,maximum:4294967295}}))},['original']),
  Event:shape({tag,event_id:{...identifier,maxLength:128},event_time:shape({unix_nanos:decimal,
    precision:{...integer,minimum:0,maximum:9},offset_minutes:nullable({...integer,minimum:-1439,maximum:1439})},['offset_minutes']),
    value:nullable(ref('Value')),quality:ref('Quality')},['value']),
  Batch:shape({source:id,epoch:id,events:list(ref('Event'),{minItems:1,maxItems:4096})}),
  Receipts:shape({receipts:list(receipt)}),
  Edit:alt(action('import_original',{batch}),action('correct',{batch,expected_sequence:count,
    end_ns:nullable(decimal),reason:text},['end_ns'])),
  Observation:shape({source:id,epoch:id,event:ref('Event'),position,received_ns:decimal,metadata_revision:decimal,
    operation:alt(shape({kind:{const:'import'}}),shape({kind:{const:'revision'},actor:text,reason:text,last_ns:decimal,rows:integer}))},['operation']),
  Query:alt(shape({mode:{const:'compare'},tag,range,max_rows:limit}),
    query('multi_raw',{tags:list(id,{minItems:1,maxItems:4,uniqueItems:true}),range,max_rows_per_tag:limit}),
    query('raw',{tag,range,max_rows:limit,after:nullable(text)},['after']),
    query('intervals',{tag,range:shape({start_ns:decimal,end_ns:decimal}),width_ns:id}),
    query('first',{tag,range}),query('latest',{tag,range}),query('aggregate',{tag,range,max_samples:limit}),
    query('time_weighted',{tag,range,max_hold_ns:id,max_samples:limit}),
    query('interpolated',{tag,at_ns:decimal,max_gap_ns:id,max_samples:limit})),
  Interval:shape({range,status,count,good:count,uncertain:count,bad:count,unknown:count,first:nullable(row),last:nullable(row),minimum:nullable(row),maximum:nullable(row),average:nullable(number)}),
  History:alt(shape({buckets:list(ref('Interval'),{minItems:1,maxItems:1024})}),shape({original:rows,latest:rows}),shape({series:list(rows)}),shape({rows,next:nullable(text)}),
    shape({observation:nullable(row)}),shape({at_ns:decimal,status,value:nullable(number),observed:nullable(row)}),
    shape({range,status,average:nullable(number),covered_ns:count,invalid_ns:count,missing_ns:count}),
    shape({range,status,eligible:integer,excluded:integer,minimum:nullable(row),maximum:nullable(row),average:nullable(number)})),
  Status:shape({uptime_seconds:count,configuration,load:counters,ingest:counters,
    queries:counters,maintenance:counters,storage}),
  Error:shape({code:text,retained_from_ns:decimal},['retained_from_ns']),
};
const paths={};
const json=schema=>({'application/json':{schema}});
const reply=(description,schema)=>({description,content:json(schema)});
function route(path,operationId,role,summary,input,output) {
  paths['/v2/'+path]={[input?'post':'get']:{operationId,summary,'x-role':role,
    ...(input?{requestBody:{required:true,content:json(input)}}:{}),
    responses:{...(path==='operations/backup'?{}:{200:reply('Success',output)}),
      ...(path==='admin/tags'?{201:reply('Created',ref('Tag'))}:{}),
      ...(path==='operations/backup'?{201:reply('Captured',output)}:{}),
      ...(path==='history/query'?{422:reply(
        'The entire request failed. Capacity includes row, payload and revision work limits. Narrow the time range. No partial series or continuation token.',
        shape({code:{enum:['capacity','response_limit']}}))}:{}),
      default:reply('Rejected request. Inspect code and retained_from_ns. See api-v2.md for retry rules.',ref('Error'))}}};
}
route('health','health','registered','Authenticated listener readiness. Use operations/status for writer health.',null,shape({status:{const:'ready'}}));
route('admin/tags','tags','tag_admin','Manage tag revisions',ref('TagRequest'),alt(ref('Tag'),shape({tags:list(ref('Tag'))})));
route('ingest','ingest','collector','Commit process originals atomically for one source',batch,ref('Receipts'));
route('ingest/live','ingestLive','collector','Record one per-tag delivery. A filtered outcome has no receipt. Retry only the last identical delivery.',
  shape({source:id,epoch:id,number:id,event:ref('Event'),force:bool,reconnected:bool},['force','reconnected']),
  alt(shape({outcome:{const:'filtered'}}),shape({outcome:{enum:['stored','replayed']},receipt})));
route('history/frontier','frontier','history_editor','Read the expected commit sequence',null,shape({expected_sequence:count}));
route('history/write','edit','history_editor','Import originals or correct a point or exclusive range',ref('Edit'),ref('Receipts'));
route('history/query','query','reader','Read authorized tags at one snapshot',ref('Query'),ref('History'));
route('operations/status','status','operator','Read resource and maintenance counters',null,ref('Status'));
route('operations/backup','backup','backup','Create an online backup under the configured directory',shape({name}),
  shape({name,committed_sequence:count,archived_sequence:count,copied_bytes:count}));
const spec={openapi:'3.1.0',info:{title:'RustyHistorian HTTP v2',version:'1.0.0-rc.2',
  contact:{name:'Dimitrios Zografos'},license:{name:'Apache License 2.0',identifier:'Apache-2.0'},
  description:'HTTP/1.1 over TLS 1.3 with a pinned client certificate role per request. A fresh managed installation registers source 1 at epoch 1. Create tags before writing. Send identifiers, integer values and nanosecond timestamps as decimal strings. Read api-v2.md before retrying a delivery.'},
  servers:[{url:'https://127.0.0.1:8086'}],security:[{certificate:[]}],paths,
  components:{securitySchemes:{certificate:{type:'mutualTLS'}},schemas}};
const file='docs/openapi.json',data=JSON.stringify(spec,null,2)+'\n';
if(process.argv[2]==='--write') writeFileSync(file,data);
else assert.equal(readFileSync(file,'utf8'),data,'OpenAPI has drifted');
const source=readFileSync('crates/rustyhistorian/src/https/mod.rs','utf8');
assert.deepEqual([...source.matchAll(/"([^"]*?\/v2\/[a-z/]+)"/g)].map(m=>m[1]).sort(),Object.keys(paths).sort());
console.log(Object.keys(paths).length,'API routes checked');
