// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { homedir } from 'node:os';

// Marker check on raw members. Packing scripts separately compare extracted
// payloads against these files. Do not include matched bytes in CI logs.
export function containsBuildPath(data, roots = [
  homedir(), process.cwd(), process.env.GITHUB_WORKSPACE, process.env.CARGO_HOME, process.env.RUSTUP_HOME
]) {
  const markers = new Set(['/home/', '/Users/', '\\Users\\']);
  for (const root of roots) {
    if (!root || /^(?:[a-z]:)?[\\/]+$/i.test(root)) continue;
    markers.add(root.replaceAll('\\', '/'));
    markers.add(root.replaceAll('/', '\\'));
  }
  for (const marker of markers) {
    if (data.includes(marker) || data.includes(Buffer.from(marker, 'utf16le'))) return true;
  }
  return false;
}
