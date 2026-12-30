// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const read = path => readFileSync(path,'utf8');
const readme = read('README.md');

test('README uses the TLS lab requests and the CI quick start',()=>{
  const snippets=[...readme.matchAll(/```json\n([\s\S]*?)\n```/g)].map(m=>JSON.parse(m[1]));
  assert.deepEqual(snippets,['original','query'].map(name=>JSON.parse(read('examples/'+name+'.json'))));
  assert(readme.includes('node examples/quickstart.mjs\n'));
  assert(read('.github/workflows/candidate.yml').includes('- run: node examples/quickstart.mjs\n'));
});

test('local brand assets, release identity and screenshots match the documentation',()=>{
  const spec = JSON.parse(read('docs/openapi.json')).info;
  assert.equal(spec.contact.name,'Dimitrios Zografos');
  assert.equal(spec.license.identifier,'Apache-2.0');
  assert(read('assets/badges/version.svg').includes(spec.version));
  assert(read('CHANGELOG.md').includes(spec.version));
  for (const dir of ['assets/brand','assets/badges']) {
    for (const file of readdirSync(dir).filter(name=>name.endsWith('.svg'))) {
      const body=read(join(dir,file));
      assert.match(body,/^<svg /);
      assert.doesNotMatch(body,/<script|<foreignObject|\bhref=|url\((?!#)/i);
    }
  }
  for(const image of readme.matchAll(/\b(?:src|srcset)="([^"]+)"/g)) {
    assert.match(image[1],/^assets\/brand\/[a-z-]+\.svg$/);
    assert(read(image[1]).includes('RustyHistorian'));
  }
  for (const [file,width,height] of [
    ['assets/brand/social.png',1280,640],
    ['docs/images/admin.png',1440,859],
    ...['','-tags','-sources','-properties','-storage','-backup','-history','-settings','-setup']
      .map(suffix=>['docs/images/desktop'+suffix+'.png',1180,730]),
    ['docs/images/history.png',1440,832],
  ]) {
    const bytes=readFileSync(file);
    assert.equal(bytes.subarray(0,8).toString('hex'),'89504e470d0a1a0a');
    assert.equal(bytes.readUInt32BE(16),width);
    assert.equal(bytes.readUInt32BE(20),height);
    if(file.startsWith('docs/images/desktop')) {
      assert.equal(bytes[25],6,'Native RGBA capture');
      assert(read('desktop/README.md').includes('../'+file));
    }
    assert(bytes.length<1000000);
    assert(!bytes.includes('C:\\Users\\'));
  }
});

test('README results refer to the measured RC only and exclude late ACKs',()=>{
  const number=new Intl.NumberFormat('en-US',{minimumFractionDigits:2,maximumFractionDigits:2});
  for (const interval of ['half','hour']) {
    const [r]=JSON.parse(read('benchmarks/evidence/windows-rc1-branded-'+interval+'-2026-12-29.json')).runs;
    assert.equal(r.binarySha256,'b5329782522db6d4a6c072f158df9f7ef875c650e2c900db7398d88b1922f1b2');
    assert(readme.includes(number.format(r.uniqueDurableWithinWindow*1000/r.windowMs)));
    assert(readme.includes(number.format(r.scheduledAcknowledgementMs.p99)+' ms'));
  }
});
