// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import test from 'node:test';
import assert from 'node:assert/strict';
import { containsBuildPath, buildPathSignals } from '../scripts/release-paths.mjs';

test('CI diagnostics distinguish marker roots without exposing path values', () => {
  const confidential='Z:/fixture/user-123';
  const data=Buffer.concat([Buffer.from(confidential+'/cache'),
    Buffer.from('Z:\\fixture\\user-123\\bin','utf16le')]);
  assert.deepEqual(buildPathSignals(data,[confidential]),['root-0:utf8','root-0:utf16le']);
  assert.deepEqual(buildPathSignals(Buffer.from('remapped'),[confidential]),[]);
});

test('reject personal and runner path markers without printing their contents', () => {
  for (const path of ['C:\\Users\\engineer\\source', 'D:/Users/worker/src', 'build-home/Desktop/source/cache', '/home/builder/a',
    '/Users/reviewer/work', 'D:\\a\\product\\product\\src\\main.rs', 'D:/a/product/product/src',
    'E:\\deploy\\cache\\registry\\src', '/srv/release/builder/example']) {
    for (const encoding of ['utf8', 'utf16le']) {
      const data = Buffer.concat([Buffer.of(0xff), Buffer.from(path, encoding), Buffer.of(0)]);
      assert(containsBuildPath(data, ['D:\\a\\product\\product','E:/deploy/cache','/srv/release/builder']));
    }
  }
});

test('accept remapped source paths and skip missing or root-only prefixes', () => {
  const clean = Buffer.from('build-home/source/file.c\0rustyhistorian/src\0cargo/registry/src\0');
  assert.equal(containsBuildPath(clean, [undefined, '', '/', 'C:\\']), false);
});
