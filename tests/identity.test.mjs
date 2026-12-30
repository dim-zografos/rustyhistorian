// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';

const text = path => readFileSync(path,'utf8');
test('the official license and project metadata agree on personal attribution',()=>{
  assert.equal(createHash('sha256').update(text('LICENSE').replaceAll('\r\n','\n')).digest('hex'),
    'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30');
  assert.match(text('NOTICE'),/Copyright 2026 Dimitrios Zografos/);
  const notices=text('THIRD_PARTY_NOTICES.md');
  assert.match(notices,/original code and documentation are licensed under \[Apache-2\.0\]/);
  assert.doesNotMatch(notices,/no approved public grant/i);
  assert.match(text('AUTHORS.md'),/Dimitrios Zografos/);
  const manifest=text('crates/rustyhistorian/Cargo.toml');
  assert.match(manifest,/authors = \["Dimitrios Zografos"\]/);
  assert.match(manifest,/license = "Apache-2.0"/);
});

test('both offline console pages identify the creator and license without an external request',()=>{
  for (const view of ['index','history']) {
    const page=text('crates/rustyhistorian/src/https/console/'+view+'.html');
    assert.match(page,/<summary>About RustyHistorian<\/summary>/);
    assert.match(page,/Dimitrios Zografos/);
    assert.match(page,/Apache-2.0/);
    assert.doesNotMatch(page,/(src|href)="https?:/);
  }
});

test('first-party source files carry an SPDX license without changing interpreter directives',()=>{
  const files=execFileSync('git',['ls-files','-z','crates','desktop','scripts','deployment','installers','tools','examples','tests','benchmarks'],{encoding:'utf8'}).split('\0');
  for(const file of files.filter(f=>/\.(rs|sql|css|html|mjs|js|ps1|py|sh|service)$|\/linux\/(postinst|postrm|prerm)$/.test(f))){
    assert.match(text(file).slice(0,480),/SPDX-License-Identifier: Apache-2.0/,file);
    if (/\.sh$|\/linux\/(postinst|postrm|prerm)$/.test(file)) assert(text(file).startsWith('#!'),file);
  }
});
