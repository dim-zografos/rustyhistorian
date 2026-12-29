// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { performance } from "node:perf_hooks";
import { setTimeout as sleep } from "node:timers/promises";

// Schedule immutable slot numbers. Encode observations only when a worker can send them.
export async function openLoop({ start, end, slots, interval, capacity, parallel, signal, onReady }, submit) {
  const local = new AbortController();
  const stop = AbortSignal.any([signal, local.signal]);
  const queue = [];
  let changed = Promise.withResolvers();
  let completed = false, produced = 0, dropped = 0, highWater = 0;
  let inFlight = 0;
  let firstOverflow = null, lastOverflow = null;
  onReady?.(() => ({ queuedSlots: queue.length, inFlight, overflowSlots: dropped }));
  const notify = () => {
    changed.resolve();
    changed = Promise.withResolvers();
  };
  async function producer() {
    try {
      while (produced < slots && !stop.aborted) {
        const due = start + produced * interval;
        const now = performance.now();
        if (now >= end) break;
        if (now < due) {
          await sleep(due - now, undefined, { signal: stop });
          continue;
        }
        const ready = Math.max(1, Math.min(slots, Math.floor((now - start) / interval) + 1) - produced);
        const admitted = Math.min(ready, capacity - queue.length);
        for (let offset = 0; offset < admitted; offset++) queue.push(produced + offset);
        highWater = Math.max(highWater, queue.length);
        if (admitted < ready) {
          const point = slot => ({ slot, scheduledMs: slot * interval, observedMs: now - start });
          firstOverflow ??= point(produced + admitted);
          lastOverflow = point(produced + ready - 1);
        }
        produced += ready;
        dropped += ready - admitted;
        if (admitted > 0) notify();
      }
    } catch (error) {
      if (error.name !== "AbortError" || !stop.aborted) throw error;
    } finally {
      completed = true;
      notify();
    }
  }
  async function worker() {
    while (!stop.aborted) {
      const slot = queue.shift();
      if (slot !== undefined) {
        inFlight++;
        try { await submit(slot); } finally { inFlight--; }
      } else if (completed) break;
      else await changed.promise;
    }
  }
  try {
    await Promise.all([producer(), ...Array.from({ length: parallel }, () => worker())]);
  } finally {
    local.abort();
    notify();
  }
  return { capacity, highWater, firstOverflow, lastOverflow, enqueuedSlots: produced - dropped, overflowSlots: dropped,
    unofferedSlots: slots - produced, cancelledQueuedSlots: queue.length };
}
