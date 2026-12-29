// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import { deliveryNames } from '../scripts/release-assets.mjs';
import { readFileSync } from 'node:fs';

test('release assets have unique names across platforms with a separate digest list for downloads',()=>{
  const names=new Set();
  const draft=readFileSync('docs/release/draft.md','utf8');
  for(const platform of ['windows','linux']) {
    const {files,checksums}=deliveryNames(platform);
    assert.equal(files.length,4);
    assert.equal(files.filter(([src,dest])=>src===dest).length,2);
    assert(files.some(([src])=>src==='sbom.cdx.json'));
    assert(files.some(([src])=>src==='build.json'));
    assert.match(checksums,/-SHA256SUMS$/);
    for(const name of [...files.map(([,dest])=>dest),checksums]) {
      assert(name.includes('1.0.0-rc.1'));
      assert(draft.includes('`'+name+'`'),name);
      assert(!names.has(name));
      names.add(name);
    }
  }
  assert.equal(names.size,10);
  assert.throws(()=>deliveryNames('../bad'));
});
