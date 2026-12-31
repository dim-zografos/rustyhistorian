// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { homedir } from 'node:os';

// Marker check on raw members. Packing scripts separately compare extracted
// payloads against these files. Do not include matched bytes in CI logs.
export function buildPathSignals(data, roots = [
  homedir(), process.cwd(), process.env.GITHUB_WORKSPACE, process.env.CARGO_HOME, process.env.RUSTUP_HOME
]) {
  const found = new Set();
  const probes = [['build-desktop','build-home/Desktop/'],['home-pattern','/home/'],['users-pattern','/Users/'],
    ...roots.map((root,n)=>['root-'+n,root])];
  for (const [label,root] of probes) {
    if (!root || /^(?:[a-z]:)?[\\/]+$/i.test(root)) continue;
    for (const marker of [root.replaceAll('\\','/'),root.replaceAll('/','\\')]) {
      for (const encoding of ['utf8','utf16le']) {
        if (data.includes(Buffer.from(marker,encoding))) found.add(label+':'+encoding);
      }
    }
  }
  return [...found];
}

export function containsBuildPath(data, roots) {
  return buildPathSignals(data,roots).length>0;
}
