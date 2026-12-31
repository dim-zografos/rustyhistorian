// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Include non-test Cargo dependencies for the actual native target and build host.
// No registry paths, compiler environment, local IDs or git author data in output.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, readdirSync } from 'node:fs';
import {createHash} from 'node:crypto';
import { basename, dirname, join } from 'node:path';
import { distributionFor } from './verify-release-ref.mjs';
import assert from 'node:assert/strict';

const [out, ...rest] = process.argv.slice(2);
assert(out && !rest.length);
const exec = (command,...args) => execFileSync(command,args,{encoding:'utf8',maxBuffer:64*1024**2});
const host = exec('rustc','-vV').match(/^host: (.+)$/m)[1];
assert(['x86_64-pc-windows-msvc','x86_64-unknown-linux-gnu'].includes(host));
const data = JSON.parse(exec('cargo','metadata','--locked','--offline','--format-version','1','--filter-platform',host));
const packages = new Map(data.packages.map(p => [p.id,p]));
const edges = new Map(data.resolve.nodes.map(n => [n.id,[...new Set(n.deps.filter(d =>
  d.dep_kinds.some(k => k.kind !== 'dev')).map(d => d.pkg))]]));
const desktop = JSON.parse(exec('cargo','metadata','--manifest-path','desktop/Cargo.toml','--locked',
  '--offline','--format-version','1','--filter-platform',host));
const admin = desktop.packages.find(p => p.name === 'rustyhistorian-admin');
for(const p of desktop.packages) packages.set(p.id,p);
for(const node of desktop.resolve.nodes) {
  const links=node.deps.filter(d=>d.dep_kinds.some(k=>k.kind!=='dev')).map(d=>d.pkg);
  edges.set(node.id,[...new Set([...(edges.get(node.id)??[]),...links])]);
}
const root = data.packages.find(p => p.name === 'rustyhistorian');
assert.equal(root.version,'1.0.0-rc.2');
assert.equal(root.license,'Apache-2.0');
assert.deepEqual(root.authors,['Dimitrios Zografos']);
const ref = ({name,version}) => 'pkg:cargo/' + name + '@' + encodeURIComponent(version);
assert.equal(admin.version,root.version);
assert.equal(admin.license,root.license);
assert.deepEqual(admin.authors,root.authors);
edges.get(root.id).push(admin.id);
const reachable = new Set([root.id]);
for (const id of reachable) for (const dep of edges.get(id)) reachable.add(dep);
const ids = [...reachable].sort();
const deps = ids.filter(id => id !== root.id).map(id => packages.get(id));
let notices = 'Cargo license and notice inventory including build dependencies.\nSee THIRD_PARTY_NOTICES.md for additional native and repository obligations.\n';
const missing = [];
for (const p of deps) {
  if (p.id === admin.id) continue;
  assert(p.source === 'registry+https://github.com/rust-lang/crates.io-index' && p.license, p.name);
  const dir = dirname(p.manifest_path);
  const files = readdirSync(dir,{withFileTypes:true}).filter(f => f.isFile() &&
    /^(licen[sc]e|notice|copyright|copying|unlicense)([-_.]|$)/i.test(f.name)).map(f => f.name).sort();
  const bundled = {
    'aws-lc-sys':['aws-lc/LICENSE','aws-lc/third_party/fiat/LICENSE'],
    'zstd-sys':['zstd/LICENSE','zstd/COPYING'],
    ring:['third_party/fiat/LICENSE','src/polyfill/once_cell/LICENSE-APACHE','src/polyfill/once_cell/LICENSE-MIT'],
  };
  files.push(...(bundled[p.name] ?? []));
  notices += '\n===== ' + ref(p) + ' (' + p.license + ') =====\n';
  const supplements = {
    'alloc-stdlib-0.3.0':'c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae',
    'flatbuffers-25.12.19':'cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30',
  };
  if (!files.length) {
    const key=p.name+'-'+p.version;
    const apache = ['accesskit-0.25.2','gl_generator-0.14.0','khronos_api-3.1.0','profiling-1.0.18',
      ...['ecolor','eframe','egui-wgpu','egui-winit','egui','egui_glow','egui_system_font_provider',
        'emath','epaint'].map(name=>name+'-0.38.1')];
    if(apache.includes(key) && ['MIT OR Apache-2.0','Apache-2.0'].includes(p.license)) {
      notices+='Apache-2.0 selected for this distribution. Full text in LICENSE.\n';
    } else if(key==='clipboard-win-5.5.1' && p.license==='BSL-1.0') {
      const text=readFileSync('installers/licenses/BSL-1.0.txt','utf8').replaceAll('\r\n','\n');
      assert.equal(createHash('sha256').update(text).digest('hex'),
        'c9bff75738922193e67fa726fa225535870d2aa1059f91452c411736284ad566');
      notices+=text+'\n';
    } else if (Object.hasOwn(supplements,key)) {
      const file=readFileSync('installers/licenses/'+key+'.txt');
      assert.equal(createHash('sha256').update(file).digest('hex'),supplements[key]);
      notices+='Upstream repository license\n'+file.toString('utf8')+'\n';
    } else missing.push(ref(p));
  }
  for (const f of files) notices += '\n' + f + '\n' + readFileSync(join(dir,f),'utf8') + '\n';
}
assert.deepEqual(missing, [], 'Resolve missing license texts before packaging');
const bom = {bomFormat:'CycloneDX',specVersion:'1.5',version:1,
  metadata:{component:{type:'application',name:root.name,version:root.version,'bom-ref':ref(root),
    author:root.authors[0],licenses:[{license:{id:root.license}}]},
    properties:[{name:'rustyhistorian:target',value:host}]},
  components:deps.map(p => ({type:p.id===admin.id?'application':'library',name:p.name,version:p.version,'bom-ref':ref(p),
    purl:ref(p),licenses:[{expression:p.license.replaceAll('/',' OR ')}]})),
  dependencies:ids.map(id => ({ref:ref(packages.get(id)),dependsOn:edges.get(id).map(d => ref(packages.get(d))).sort()}))};
assert.equal(new Set(bom.components.map(c => c.purl)).size,deps.length);
const write = (file,content) => writeFileSync(join(out,file),content,{flag:'wx'});
write('sbom.cdx.json',JSON.stringify(bom,null,2)+'\n');
write('THIRD-PARTY-LICENSES.txt',notices);
for (const name of ['NOTICE','AUTHORS.md']) write(name,readFileSync(name));
const bundled = ['original.json','query.json','server.example.json','read.mjs','send.mjs','read.py','Read-History.ps1'];
for (const file of bundled) write(file,readFileSync(join('examples',file)));
const documents = new Set([...bundled,'openapi.json','INSTALL.md','api-v2.md','THIRD_PARTY_NOTICES.md','LICENSE','NOTICE','AUTHORS.md']);
for (const source of ['docs/design/api-v2.md','THIRD_PARTY_NOTICES.md']) {
  const local=readFileSync(source,'utf8').replace(/\[([^\]]+)\]\(([^)]+)\)/g,(all,label,path)=>{
    if (path.startsWith('https://')) return all;
    const name=basename(path);
    return documents.has(name) ? '['+label+']('+name+')' : label+' (source tree, '+name+')';
  });
  write(basename(source),local.replace('set REPO to the source root','set REPO to this package directory')
    .replaceAll('$REPO/examples/','$REPO/'));
}
assert(!exec('git','status','--porcelain','--','crates/rustyhistorian','desktop','assets/brand/mark.ico','assets/brand/mark.svg','Cargo.toml','Cargo.lock','rust-toolchain.toml').trim(),
  'Build with a clean runtime source tree');
const executable=host.endsWith('msvc') ? join(out,'rustyhistorian.exe') : join(out,'../../../bin/rustyhistorian');
assert.equal(exec(executable,'--version').trim(),'rustyhistorian '+root.version);
const administration=join(dirname(executable),'rustyhistorian-admin'+(host.endsWith('msvc')?'.exe':''));
const packagingHead=exec('git','rev-parse','HEAD').trim();
const buildRevision=process.env.RUSTYHISTORIAN_BUILD_REVISION ?? packagingHead;
assert.match(buildRevision,/^[0-9a-f]{40}$/);
if (process.env.GITHUB_ACTIONS==='true') assert.equal(buildRevision,packagingHead);
exec('git','diff','--exit-code',buildRevision,packagingHead,'--','crates','assets/brand/mark.svg','Cargo.toml','Cargo.lock','rust-toolchain.toml');
write('build.json',JSON.stringify({version:root.version,host,compiler:exec('rustc','-vV').trim(),
  executableSha256:createHash('sha256').update(readFileSync(executable)).digest('hex'),
  administrationSha256:createHash('sha256').update(readFileSync(administration)).digest('hex'),
  administrationLockSha256:createHash('sha256').update(readFileSync('desktop/Cargo.lock')).digest('hex'),
  packagingHead,buildRevision,
  lockSha256:createHash('sha256').update(readFileSync('Cargo.lock')).digest('hex'),
  signed:false,distribution:distributionFor(process.env,packagingHead),scope:'Packaging checkout. Does not attest the origin of an externally supplied binary.'},null,2)+'\n');
for(const file of ['build.json','sbom.cdx.json','openapi.json','original.json','query.json','server.example.json']) {
  JSON.parse(readFileSync(join(out,file),'utf8'));
}
console.log(host,deps.length,'dependencies. Review bundled native source and runtime obligations.');
