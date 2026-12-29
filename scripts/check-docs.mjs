// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// Check repository-local Markdown links, fragments and images. No external traffic.
import {execFileSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {posix} from 'node:path';
const files = new Set(execFileSync('git',['ls-files','-co','--exclude-standard','-z'],{encoding:'utf8'}).split('\0').filter(Boolean));
const docs = [...files].filter(p=>p.endsWith('.md') && !p.startsWith('.agents/'));
const content = new Map(), anchors = new Map();
for (const path of docs) {
  const clean=readFileSync(path,'utf8').replace(/\r/g,'').replace(/^\s*\x60{3}[^\n]*\n[\s\S]*?^\s*\x60{3}\s*$/gm,'');
  content.set(path,clean);
  const known=new Set();
  for(const [,heading] of clean.matchAll(/^#{1,6}\s+(.+)$/gm)) {
    const slug=heading.trim().toLowerCase().replace(/\[([^\]]+)\]\([^)]+\)/g,'$1').replace(/[^\p{L}\p{N}_ -]/gu,'').replace(/ /g,'-');
    let key=slug, index=1;
    while(known.has(key)) key=slug+'-'+index++;
    known.add(key);
  }
  anchors.set(path,known);
}
let n=0;
for(const [path,body] of content) {
  for(const [,target] of body.matchAll(/\[[^\]\n]*\]\(([^)\s]+)\)/g)) {
    if(/^(https?:|mailto:)/.test(target)) continue;
    const [name,id]=decodeURIComponent(target).split('#');
    const dest=name ? posix.normalize(posix.join(posix.dirname(path),name)).replace(/\/$/,'') : path;
    n++;
    if((!files.has(dest) && ![...files].some(f=>f.startsWith(dest+'/'))) ||
        (id && anchors.has(dest) && !anchors.get(dest).has(id))) {
      console.error(path,'->',target);
      process.exitCode=1;
    }
  }
}
console.log(docs.length,'project Markdown files,',n,'inline local links');
