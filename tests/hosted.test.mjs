// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';

test('installed service rehearsal is manual, isolated and read-only on GitHub', () => {
  const file=readFileSync('.github/workflows/installed.yml','utf8');
  assert.match(file,/^on:\s*workflow_dispatch:\s*permissions:\s*contents: read\s*jobs:/m);
  assert.doesNotMatch(file,/self-hosted|secrets\.|pull_request|: write\b|\bpublish\b/);
  assert.match(file,/github\.ref == 'refs\/heads\/main'/);
  assert.match(file,/github\.repository == 'dim-zografos\/rustyhistorian'/);
  assert.doesNotMatch(file,/github\.event\.repository\.private/);
  assert.match(file,/github\.ref_protected && github\.actor == github\.repository_owner && github\.triggering_actor == github\.repository_owner/);
  for (const os of ['windows-2022','windows-2025','ubuntu-24.04']) assert(file.includes(os));
  for (const action of file.matchAll(/uses: (\S+)/g)) assert.match(action[1],/^actions\/[a-z-]+@[0-9a-f]{40}$/);
});

test('the installed fixture refuses ordinary host sessions before it creates any state', () => {
  assert.throws(()=>execFileSync(process.execPath,['tests/hosted-fixture.mjs'],{
    env:{...process.env,GITHUB_ACTIONS:'',RUNNER_ENVIRONMENT:''},stdio:'pipe',windowsHide:true
  }),error=>error.stderr.toString().includes('Requires an isolated hosted runner'));
});

test('the protected tag must exercise the same-run MSI and DEB before optional attestation',()=>{
  const workflow=readFileSync('.github/workflows/candidate.yml','utf8');
  assert.match(workflow,/github\.actor == github\.repository_owner && github\.triggering_actor == github\.repository_owner/);
  const lifecycle=workflow.split('  lifecycle:\n')[1]?.split('  provenance:\n')[0];
  assert(lifecycle);
  assert.match(lifecycle,/needs: packages/);
  assert.match(lifecycle,/name: rustyhistorian-\$\{\{ github.ref_name \}\}-\$\{\{ matrix.platform \}\}-\$\{\{ github.sha \}\}/);
  assert.match(lifecycle,/node scripts\/verify-release-ref.mjs/);
  assert.match(lifecycle,/bash tests\/hosted-linux.sh --deb/);
  assert.match(lifecycle,/\.\/tests\/hosted-windows.ps1/);
  assert.doesNotMatch(lifecycle,/self-hosted|secrets\.|: write\b|--portable-only/);
  for(const os of ['windows-2022','windows-2025','ubuntu-24.04']) assert(lifecycle.includes(os));
  assert.match(workflow,/provenance:\s+needs: \[exchange, lifecycle, wizard\]/);
});
