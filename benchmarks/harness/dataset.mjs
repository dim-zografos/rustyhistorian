// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { createHash } from "node:crypto";
import { createWriteStream } from "node:fs";
import { mkdir, statfs, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { parseArgs } from "node:util";

import { fixture, recordLine } from "../workloads/fixture.mjs";

const { values, positionals } = parseArgs({ allowPositionals: true, options: {
  namespace: { type: "string", default: "FH_SYNTH_REFERENCE" },
  workload: { type: "string", default: "manufacturing" },
  seed: { type: "string", default: "1701" },
  tags: { type: "string", default: "1000" },
  seconds: { type: "string", default: "10" },
  rate: { type: "string", default: "1000" },
  batch: { type: "string", default: "512" },
  "start-epoch-ms": { type: "string", default: "1767225600000" },
  "backfill-seconds": { type: "string", default: "30" },
} });
if (positionals.length !== 1) throw new Error("Provide a new synthetic dataset directory");
const directory = resolve(positionals[0]);
function option(name, minimum, maximum) {
  const parsed = Number(values[name]);
  if (!Number.isSafeInteger(parsed) || parsed < minimum || parsed > maximum) {
    throw new Error("--" + name + " requires an integer from " + minimum + " through " + maximum);
  }
  return parsed;
}

const specification = {
  namespace: values.namespace, workload: values.workload, seed: option("seed", 0, 4_294_967_295),
  tags: option("tags", 5, 1_000_000), seconds: option("seconds", 1, 86_400), rate: option("rate", 1, 300_000),
  batch: option("batch", 1, 4096), startEpochMs: option("start-epoch-ms", 946684800000, 4102444800000),
  backfillSeconds: option("backfill-seconds", 0, 86_400),
};
if (!/^FH_SYNTH_[A-Z0-9_]{1,24}$/.test(specification.namespace)) {
  throw new Error("Use a synthetic namespace starting with FH_SYNTH_ followed by 1 through 24 uppercase letters, digits or underscores");
}
const { total, duplicateAttempts, tags, events } = fixture(specification);
const { bavail, bsize } = await statfs(dirname(directory));
const diskReserve = 8 * 1024 ** 3;
if (total * 768 + specification.tags * 256 + diskReserve > bavail * bsize) {
  throw new Error("Synthetic export would exceed its disk budget");
}
await mkdir(directory);

async function writeRows(name, source) {
  const digest = createHash("sha256");
  let bytes = 0, rows = 0;
  await pipeline(Readable.from((function* () {
    for (const record of source) {
      const line = recordLine(record);
      digest.update(line);
      bytes += Buffer.byteLength(line);
      rows++;
      yield line;
    }
  })()), createWriteStream(join(directory, name), { flags: "wx" }));
  return { file: name, rows, bytes, sha256: digest.digest("hex") };
}

const tagFile = await writeRows("tags.ndjson", tags());
const eventFile = await writeRows("observations.ndjson", events());
const manifest = {
  schema: "rustyhistorian.benchmark.dataset/1",
  specification, offeredAttempts: total, duplicateAttempts, uniqueIdentities: total - duplicateAttempts,
  timestampPrecision: specification.workload === "legacy" ? "nanoseconds" : "milliseconds",
  sourceQualityScheme: specification.workload === "legacy" ? "benchmark" : "synthetic-vtq",
  files: { tags: tagFile, events: eventFile },
};
await writeFile(join(directory, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n", { flag: "wx" });
console.log(JSON.stringify(manifest, null, 2));
