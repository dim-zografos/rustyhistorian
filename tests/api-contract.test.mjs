// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { checkWire } from './check-wire.mjs';
const spec=JSON.parse(readFileSync(new URL('../docs/openapi.json',import.meta.url)));
test('a bounded history read documents failure and cannot return partial rows with a capacity error',()=>{
  const responses=spec.paths['/v2/history/query'].post.responses;
  assert.match(responses[422]?.description??'',/row, payload and revision/);
  const body={mode:'raw',tag:'1',range:{start_ns:'0'},max_rows:1};
  checkWire('history/query',body,422,{code:'capacity'});
  assert.throws(()=>checkWire('history/query',body,422,{code:'capacity',rows:[]}));
  assert.throws(()=>checkWire('history/query',body,422,{rows:[],next:null}));
  assert.throws(()=>checkWire('history/query',{mode:'multi_raw',tags:['1','2','3','4','5'],
    range:body.range,max_rows_per_tag:1},200,{series:[]}));
});
