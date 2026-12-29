// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import { verifyReleaseRef } from '../scripts/verify-release-ref.mjs';

test('private release builds must use the exact candidate tag and checked-out commit',()=>{
  const head='a'.repeat(40);
  const ref='refs/tags/v1.0.0-rc.1';
  const env={GITHUB_SHA:head,GITHUB_REF:ref,GITHUB_EVENT_NAME:'workflow_dispatch',
    GITHUB_REF_PROTECTED:'true',GITHUB_REPOSITORY_OWNER:'dim-zografos'};
  assert.equal(verifyReleaseRef(env,head),'1.0.0-rc.1');
  for (const [name,value] of [['GITHUB_EVENT_NAME','pull_request'],['GITHUB_EVENT_NAME','push'],
    ['GITHUB_REF_PROTECTED','false'],['GITHUB_REPOSITORY_OWNER','another-owner']]) {
    assert.throws(()=>verifyReleaseRef({...env,[name]:value},head));
  }
  for(const name of ['refs/heads/main','refs/tags/v1.0.0','refs/tags/v1.0.0-rc.10','v1.0.0-rc.1','']) {
    assert.throws(()=>verifyReleaseRef({...env,GITHUB_REF:name},head));
  }
  assert.throws(()=>verifyReleaseRef(env,'b'.repeat(40)));
  assert.throws(()=>verifyReleaseRef({},undefined));
});
