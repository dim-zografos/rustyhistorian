// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Stage a local review set from a trusted native package. Never sign, tag or upload.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { constants,copyFileSync,mkdirSync,readFileSync,writeFileSync } from 'node:fs';
import { join,resolve } from 'node:path';

export function deliveryNames(platform) {
  assert(['windows','linux'].includes(platform));
  const product='rustyhistorian-1.0.0-rc.1-'+platform+'-x86_64';
  const archives=platform==='windows' ? [product+'.msi',product+'.zip']
    : ['rustyhistorian_1.0.0-rc.1_amd64.deb',product+'.tar.gz'];
  const files=archives.map(name=>[name,name]);
  for(const name of ['sbom.cdx.json','build.json']) files.push([name,product+'-'+name]);
  return {files,checksums:product+'-SHA256SUMS'};
}

if (import.meta.main) {
  const [input,output,...extra]=process.argv.slice(2);
  assert(input && output && !extra.length,'Expected trusted package directory and new staging directory');
  const {files,checksums}=deliveryNames(process.platform==='win32'?'windows':process.platform);
  const dir=resolve(input);
  execFileSync(process.execPath,['scripts/verify-package.mjs',dir,'--clean-paths'],{stdio:'inherit',windowsHide:true});
  const manifest=new Set(readFileSync(join(dir,'SHA256SUMS'),'utf8').trimEnd().split(/\r?\n/));
  mkdirSync(output);
  const entries=files.map(([source,name])=>{
    const target=join(output,name);
    copyFileSync(join(dir,source),target,constants.COPYFILE_EXCL);
    const hash=createHash('sha256').update(readFileSync(target)).digest('hex');
    assert(manifest.has(hash+'  '+source),'Staged asset differs from the verified manifest');
    return hash+'  '+name;
  });
  writeFileSync(join(output,checksums),entries.join('\n')+'\n',{flag:'wx'});
  console.log('Prepared',entries.length,'private review assets and',checksums);
}
