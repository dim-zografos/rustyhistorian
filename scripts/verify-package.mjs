// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Check a fresh native bundle offline without invoking installation or trusting filenames in its manifest.
import { distributionFor } from './verify-release-ref.mjs';
import assert from 'node:assert/strict';
import { readFileSync,readdirSync,lstatSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { buildPathSignals } from './release-paths.mjs';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
const [dir,...rest]=process.argv.slice(2);
const win=process.platform==='win32';
const portableOnly=!win && rest.length===2 && rest[1]==='--portable-only';
assert(dir && (!rest.length || ((rest.length===1 || portableOnly) && rest[0]==='--clean-paths')));
const base='rustyhistorian-1.0.0-rc.2-'+(win?'windows':'linux')+'-x86_64';
const binary=win?'rustyhistorian.exe':'rustyhistorian';
const admin=win?'rustyhistorian-admin.exe':'rustyhistorian-admin';
const names=[admin,'LICENSE','NOTICE','AUTHORS.md','CHANGELOG.md','THIRD_PARTY_NOTICES.md','THIRD-PARTY-LICENSES.txt','INSTALL.md','api-v2.md',
  'openapi.json','sbom.cdx.json','original.json','query.json','server.example.json','read.mjs','send.mjs','read.py','Read-History.ps1','build.json',binary,...(win?['Service.ps1',base+'.zip',base+'.msi']:
    ['rustyhistorian.service','copyright',base+'.tar.gz',...(portableOnly?[]:['rustyhistorian_1.0.0-rc.2_amd64.deb'])])].sort();
assert.deepEqual(readdirSync(dir).sort(),[...names,'SHA256SUMS'].sort());
const bytes=file=>{
  const path=join(dir,file);
  assert(lstatSync(path).isFile());
  return readFileSync(path);
};
const manifest=bytes('SHA256SUMS').toString().trimEnd().split(/\r?\n/);
assert.equal(manifest.length,names.length);
const seen=new Set();
for(const line of manifest) {
  const match=/^([a-f0-9]{64})  ([a-z0-9._-]+)$/i.exec(line);
  assert(match && names.includes(match[2]) && !seen.has(match[2]),'Invalid manifest member');
  seen.add(match[2]);
  const data=bytes(match[2]);
  assert(data.length>0);
  assert.equal(createHash('sha256').update(data).digest('hex'),match[1],match[2]);
  const signals=buildPathSignals(data);
  if (signals.length) {
    console.warn('Build path signals for',match[2],signals);
    assert(!rest.length,'Source path marker prevents distribution in ' + match[2]);
    console.warn('Private path marker in',match[2],'. Block publication and rebuild on sanitized infrastructure.');
  }
}
const metadata=JSON.parse(bytes('build.json'));
for (const name of names.filter(file=>file.endsWith('.md'))) {
  for (const [,url] of bytes(name).toString('utf8').matchAll(/\]\(([^)]+)\)/g)) {
    if (url.startsWith('https://') || url.startsWith('#')) continue;
    assert(seen.has(url.split('#')[0]),'Missing offline link in '+name+' to '+url);
  }
}
for (const file of ['LICENSE','NOTICE','AUTHORS.md','CHANGELOG.md']) {
  assert.deepEqual(bytes(file),readFileSync(file),file);
}
assert.deepEqual(bytes('INSTALL.md'),readFileSync('docs/release/INSTALL.md'));
assert.equal(createHash('sha256').update(bytes('LICENSE').toString().replaceAll('\r\n','\n')).digest('hex'),
  'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30');
const project=JSON.parse(bytes('openapi.json')).info;
assert.equal(project.license.identifier,'Apache-2.0');
assert.equal(project.contact.name,'Dimitrios Zografos');
assert.equal(metadata.signed,false);
assert.equal(metadata.distribution,distributionFor(process.env,metadata.packagingHead));
assert.equal(metadata.executableSha256,createHash('sha256').update(bytes(binary)).digest('hex'));
assert.deepEqual(bytes('openapi.json'),readFileSync('docs/openapi.json'));
for (const file of ['server.example.json','original.json','query.json','Read-History.ps1','read.py','read.mjs','send.mjs']) {
  assert.deepEqual(bytes(file),readFileSync(join('examples',file)));
}
assert.match(metadata.packagingHead,/^[0-9a-f]{40}$/);
assert.match(metadata.buildRevision,/^[0-9a-f]{40}$/);
if (process.env.GITHUB_ACTIONS==='true') {
  assert.equal(metadata.packagingHead,process.env.GITHUB_SHA);
  assert.equal(metadata.buildRevision,metadata.packagingHead);
}
assert.equal(metadata.lockSha256,createHash('sha256').update(readFileSync('Cargo.lock')).digest('hex'));
const bom=JSON.parse(bytes('sbom.cdx.json'));
assert.equal(bom.bomFormat,'CycloneDX');
assert.equal(bom.metadata.component.version,'1.0.0-rc.2');
assert.equal(bom.metadata.component.author,project.contact.name);
assert.deepEqual(bom.metadata.component.licenses,[{license:{id:project.license.identifier}}]);
assert.equal(metadata.version,bom.metadata.component.version);
assert.equal(metadata.host,win?'x86_64-pc-windows-msvc':'x86_64-unknown-linux-gnu');
assert.equal(bom.metadata.properties.find(p=>p.name==='rustyhistorian:target').value,
  win?'x86_64-pc-windows-msvc':'x86_64-unknown-linux-gnu');
assert(bom.components.length>0);
assert(bom.components.some(c=>c.type==='application'&&c.name==='rustyhistorian-admin'&&c.version===metadata.version));
assert.equal(metadata.administrationSha256,createHash('sha256').update(bytes(admin)).digest('hex'));
assert.equal(metadata.administrationLockSha256,createHash('sha256').update(readFileSync('desktop/Cargo.lock')).digest('hex'));
const result=execFileSync(join(dir,admin),['--version'],{encoding:'utf8',windowsHide:true}).trim();
assert.equal(result,'rustyhistorian-admin '+metadata.version);
const refs=new Set([bom.metadata.component['bom-ref'],...bom.components.map(c=>c['bom-ref'])]);
assert.equal(refs.size,bom.components.length+1);
assert.deepEqual(new Set(bom.dependencies.map(e=>e.ref)),refs);
for(const edge of bom.dependencies) for(const dep of edge.dependsOn) assert(refs.has(dep));
assert.equal(JSON.parse(bytes('openapi.json')).info.version,bom.metadata.component.version);
assert.equal(execFileSync(join(dir,binary),['--version'],{encoding:'utf8',windowsHide:true}).trim(),'rustyhistorian 1.0.0-rc.2');
console.log('Verified',names.length,'manifest entries and',bom.components.length,'Cargo components');
