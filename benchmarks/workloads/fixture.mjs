// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { industrial } from "./industrial.mjs";

export function fixture(specification) {
  const workload = industrial({ tags: specification.tags, seed: specification.seed, profile: specification.workload });
  const total = specification.rate * specification.seconds;
  const base = BigInt(specification.startEpochMs) * 1_000_000n;
  const duplicateAttempts = Math.floor(total / specification.batch) * Math.floor((specification.batch - 1) / 17)
    + Math.floor(Math.max(0, total % specification.batch - 1) / 17);
  return { total, duplicateAttempts, tags, events };

  function* tags() {
    for (let id = 1; id <= specification.tags; id++) {
      yield { id: String(id), name: specification.namespace + "_" + String(id).padStart(7, "0"), type: workload.kind(id) };
    }
  }

  function* events() {
    for (let slot = 0; slot < Math.ceil(total / specification.batch); slot++) {
      const batch = workload.liveBatch(slot, { ...specification, total, base });
      for (const [position, observation] of batch.events.entries()) {
        yield { slot, position, retry: position > 0 && position % 17 === 0, observation };
      }
    }
  }
}

export function recordLine(record) {
  return JSON.stringify(record) + "\n";
}

export async function loadFixture(path) {
  const manifest = JSON.parse(await readFile(path, "utf8"));
  assert(["rustyhistorian.benchmark.dataset/1", "forgehistorian.benchmark.dataset/1"].includes(manifest.schema));
  const spec = manifest.specification;
  const limits = {
    tags: [5, 1_000_000], seed: [0, 4_294_967_295], batch: [1, 4096], seconds: [1, 86_400],
    rate: [1, 300_000], startEpochMs: [946684800000, 4102444800000], backfillSeconds: [0, 86_400],
  };
  for (const [field, [minimum, maximum]] of Object.entries(limits)) {
    assert(Number.isSafeInteger(spec[field]) && spec[field] >= minimum && spec[field] <= maximum,
      "Invalid fixture setting " + field);
  }
  assert.match(spec.namespace, /^FH_SYNTH_[A-Z0-9_]{1,24}$/);
  const canonical = fixture(spec);
  assert.equal(manifest.offeredAttempts, canonical.total);
  assert.equal(manifest.duplicateAttempts, canonical.duplicateAttempts);
  assert.equal(manifest.uniqueIdentities, canonical.total - canonical.duplicateAttempts);
  for (const [key, file, rows] of [["tags", "tags.ndjson", spec.tags], ["events", "observations.ndjson", canonical.total]]) {
    const stored = manifest.files[key];
    assert.equal(stored.file, file);
    assert.equal(stored.rows, rows);
    const expected = createHash("sha256");
    for (const record of canonical[key]()) expected.update(recordLine(record));
    assert.equal(expected.digest("hex"), stored.sha256, "Fixture differs from its declared workload");
    const actual = createHash("sha256");
    let bytes = 0;
    for await (const chunk of createReadStream(join(dirname(path), file))) {
      bytes += chunk.length;
      assert(bytes <= stored.bytes, "Fixture exceeds its declared length");
      actual.update(chunk);
    }
    assert.equal(bytes, stored.bytes);
    assert.equal(actual.digest("hex"), stored.sha256, "Fixture file content differs from its manifest");
  }
  return manifest;
}
