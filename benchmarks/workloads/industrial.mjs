// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

export const profiles = ["legacy", "manufacturing", "hydro", "energy", "water", "scada"];
const legacyKinds = ["float", "signed", "unsigned", "boolean", "text"];
const industry = {
  manufacturing: ["float", "float", "boolean", "signed", "text", "boolean", "float", "signed"],
  hydro: ["float", "float", "float", "boolean", "signed", "boolean", "float", "text"],
  energy: ["float", "signed", "float", "signed", "float", "boolean", "text", "float"],
  water: ["float", "float", "boolean", "float", "signed", "text", "boolean", "float"],
  scada: ["float", "signed", "boolean", "float", "text", "float", "signed", "boolean"],
};

export function industrial({ tags, seed, profile, processV2 = false }) {
  if (!profiles.includes(profile)) throw new Error("Unrecognized industrial profile " + profile);
  const legacy = profile === "legacy";
  const kinds = legacy ? legacyKinds : industry[profile];
  const kind = tag => kinds[(tag - 1) % kinds.length];
  function observation(prefix, index, instant, previousInstant) {
    const random = Math.imul(index + seed, 0x9e3779b1) >>> 0;
    const collision = !processV2 && !legacy && index > 0 && index % 101 === 0;
    const tag = ((collision ? index - 1 : index) % tags) + 1;
    const type = kind(tag);
    const phase = Math.floor(index / tags);
    const invalid = index % 29 === 0;
    const quality = invalid ? "bad" : index % 13 === 0 ? "uncertain" : "good";
    if (collision) instant = previousInstant ?? instant;
    // V2 process signals use distinct instants. Preserve intentional same-time
    // occurrence fixtures in the historical generator, and exact retries below.
    if (processV2) {
      const lane = prefix === "historical" ? (index % 4 === 0 ? 1n : 2n)
        : (prefix === "live" ? 4n : 8n) + (index % 127 === 0 ? 1n : index % 23 === 0 ? 2n : 0n);
      instant = (instant / 16n) * 16n + lane;
    } else if (!legacy) instant = instant / 1_000_000n * 1_000_000n;
    let value;
    switch (type) {
      case "float":
        value = legacy ? (random % 3 ? (random % 500_000) / 100 : Math.floor(index / 1000) / 10)
          : [42, 42 + (phase % 2048) / 32, Math.sin(phase / 8) * 4 + 42,
            42 + (random % 17) / 32, (random % 400_000) / 32][tag % 5];
        break;
      case "signed":
        value = legacy ? String(-9_223_372_036_854_775_808n + BigInt(random))
          : String((phase % 65_536) * (tag % 16 + 1));
        break;
      case "unsigned":
        value = String(18_446_744_073_709_551_615n - BigInt(random));
        break;
      case "boolean":
        value = legacy ? index % 20 < 13 : (phase + tag) % 64 < 40;
        break;
      case "text":
        value = ["running", "starting", "maintenance", "fault"][Math.floor((legacy ? index : phase) / 100) % 4];
        break;
    }
    return {
      tag: String(tag), event_id: prefix + "-" + index,
      event_time: { unix_nanos: String(instant), precision: processV2 || legacy ? 9 : 3, offset_minutes: legacy && index % 2 === 0 ? -60 : null },
      value: invalid ? null : { type, value },
      quality: {
        class: quality,
        original: legacy
          ? { scheme: "benchmark", code: invalid ? 4_294_967_290 : random % 256, mapping_revision: 1 }
          : { scheme: "synthetic-vtq", code: { good: 192, uncertain: 64, bad: 0 }[quality], mapping_revision: 1 },
      },
    };
  }
  function liveBatch(slot, { total, batch, rate, base, backfillSeconds, prefix = "live" }) {
    function instant(index) {
      const relative = BigInt(index) * 1_000_000_000n / BigInt(rate);
      if (!legacy && index % 127 === 0 && backfillSeconds) {
        return base + relative - BigInt(backfillSeconds) * 1_000_000_000n;
      }
      return base + relative - (index % 23 === 0 ? 500_000_000n : 0n);
    }
    const first = slot * batch;
    const events = [];
    for (let index = first; index < Math.min(total, first + batch); index++) {
      events.push(index > first && (index - first) % 17 === 0
        ? events.at(-1)
        : observation(prefix, index, instant(index), index > 0 ? instant(index - 1) : undefined));
    }
    return { source: "1", epoch: "1", events };
  }
  return { kind, observation, liveBatch };
}
