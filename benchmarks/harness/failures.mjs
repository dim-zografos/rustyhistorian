// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

// One bounded sample per request class. Preserve the start of an incident and
// the most recent failures without keeping request payloads or credentials.
export function failureLog(origin) {
  const counts = {};
  const first = [], recent = [];
  let total = 0;
  return {
    counts,
    record(code, operation, start, end = performance.now()) {
      total++;
      counts[code] = (counts[code] ?? 0) + 1;
      const sample = { code, operation, startMs: start - origin, endMs: end - origin };
      if (first.length < 32) first.push(sample);
      else {
        if (recent.length === 32) recent.shift();
        recent.push(sample);
      }
    },
    report() {
      return { total, omitted: total - first.length - recent.length, samples: [...first, ...recent] };
    },
  };
}
