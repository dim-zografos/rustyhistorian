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
  assert.match(file,/github\.event\.repository\.private/);
  for (const os of ['windows-2022','windows-2025','ubuntu-24.04']) assert(file.includes(os));
  for (const action of file.matchAll(/uses: (\S+)/g)) assert.match(action[1],/^actions\/[a-z-]+@[0-9a-f]{40}$/);
});

test('the installed fixture refuses ordinary host sessions before it creates any state', () => {
  assert.throws(()=>execFileSync(process.execPath,['tests/hosted-fixture.mjs'],{
    env:{...process.env,GITHUB_ACTIONS:'',RUNNER_ENVIRONMENT:''},stdio:'pipe',windowsHide:true
  }),error=>error.stderr.toString().includes('Requires an isolated hosted runner'));
});
