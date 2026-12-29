// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Manual private candidate builds only. Run before compiling the checkout.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

export function verifyReleaseRef(env,head) {
  assert.equal(env.GITHUB_EVENT_NAME,'workflow_dispatch','Manual candidate builds only');
  assert.equal(env.GITHUB_REPOSITORY_OWNER,'dim-zografos','Unapproved repository owner');
  assert.equal(env.GITHUB_REF_PROTECTED,'true','Protect the candidate tag before dispatch');
  const cargo=readFileSync('crates/rustyhistorian/Cargo.toml','utf8');
  const version=cargo.match(/^version = "([^"]+)"\r?$/m)?.[1];
  assert.equal(version,'1.0.0-rc.1','Review the release gate before changing the version');
  assert.equal(JSON.parse(readFileSync('docs/openapi.json','utf8')).info.version,version);
  assert.equal(env.GITHUB_REF,'refs/tags/v'+version,'Expected an exact candidate tag');
  assert.match(head,/^[a-f0-9]{40}$/);
  assert.equal(env.GITHUB_SHA,head,'Checkout differs from dispatched revision');
  return version;
}
if(import.meta.main) {
  const head=execFileSync('git',['rev-parse','HEAD'],{encoding:'utf8'}).trim();
  console.log('Private candidate',verifyReleaseRef(process.env,head),head);
}
