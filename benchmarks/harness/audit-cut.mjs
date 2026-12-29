// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import assert from "node:assert/strict";
import { createHash } from "node:crypto";

// Manufacturing uses bounded signed integers and millisecond source timestamps.
// Compare local protocol JSON without coercing nanosecond fields to Number.
export function localEvent(event) {
  const { event_time, value } = event;
  const signed = value?.type === "signed";
  if (signed) assert(Number.isSafeInteger(Number(value.value)));
  return { ...event, tag: Number(event.tag),
    event_time: { ...event_time, unix_nanos: JSON.rawJSON(event_time.unix_nanos) },
    value: signed ? { type: "signed", value: Number(value.value) } : value };
}

function chronological(a, b) {
  const left = BigInt(a.event.event_time.unix_nanos), right = BigInt(b.event.event_time.unix_nanos);
  return left < right ? -1 : left > right ? 1 :
    a.position.sequence - b.position.sequence || a.position.row - b.position.row;
}

export class CutAudit {
  constructor(storage, tags, eventAt) {
    assert.equal(typeof eventAt, "function");
    this.eventAt = eventAt;
    assert(Number.isInteger(tags) && tags > 0 && tags <= 4096);
    assert(Number.isSafeInteger(storage.committed_sequence) && storage.committed_sequence > 0
      && storage.committed_sequence <= 201000);
    this.storage = storage;
    this.cutoff = BigInt(storage.retained_from_ns);
    this.expected = Array.from({ length: tags }, () => []);
    this.groups = new Map();
    this.counts = { identities: 0, retryAttempts: 0, visibleRows: 0, beforeCutoff: 0,
      coincidentRows: 0, absentValues: 0, tags: 0 };
  }

  async processBatch(events, witness, submit, onSeedSplit) {
    this.processV2 = true;
    assert(witness, "Process recovery requires an independent client trace");
    const visible = events.filter(e => BigInt(e.event_time.unix_nanos) >= this.cutoff);
    if (visible.length < events.length) {
      await assert.rejects(submit(events), { engineCode: "outside_retention" });
    }
    // A partially expired seed can span hours. Only subdivide the synthetic
    // retained subset, never the original request or a live delivery probe.
    async function probe(input, depth) {
      try {
        const rows = await submit(input);
        assert.equal(rows.length, input.length);
        return rows;
      } catch (error) {
        if (!onSeedSplit || visible.length === events.length || input.length < 2 || depth >= 10 ||
            error.engineCode !== "capacity" ||
            error.engineMessage !== "capacity exceeded: historical identity lookup exceeds file budget") throw error;
        onSeedSplit(input.length);
        const middle = Math.floor(input.length / 2);
        const left = await probe(input.slice(0, middle), depth + 1);
        return left.concat(await probe(input.slice(middle), depth + 1));
      }
    }
    const replies = visible.length ? await probe(visible, 0) : [];
    assert.equal(replies.length, visible.length);
    let next = 0;
    this.replay(events, events.map(e => BigInt(e.event_time.unix_nanos) < this.cutoff
      ? null : replies[next++]), witness, true);
  }

  replay(events, receipts, witness, processV2 = false) {
    assert(events.length > 0 && events.length === receipts.length);
    const sequence = processV2 ? witness.sequence : receipts[0].position.sequence;
    const received_ns = processV2 ? witness.receivedNs : receipts[0].received_ns;
    assert(Number.isSafeInteger(sequence) && sequence >= 1 && sequence <= this.storage.committed_sequence);
    if (witness) {
      assert.equal(sequence, witness.sequence, "Original commit sequence changed");
      assert.equal(received_ns, witness.receivedNs, "Original reception timestamp changed");
    }
    assert(!this.groups.has(sequence), "Two batches claim one sequence");
    assert.equal(typeof received_ns, "string");
    assert(BigInt(received_ns) > 0n);
    this.groups.set(sequence, [events[0].event_id, events.length, received_ns]);
    const seen = new Map();
    for (const [i, event] of events.entries()) {
      const row = receipts[i];
      if (processV2 && BigInt(event.event_time.unix_nanos) < this.cutoff) {
        assert.equal(row, null);
        if (seen.has(event.event_id)) {
          assert.deepEqual(event, events[seen.get(event.event_id)]);
          this.counts.retryAttempts++;
        } else {
          seen.set(event.event_id, i);
          this.counts.identities++;
          this.counts.beforeCutoff++;
        }
        continue;
      }
      assert.equal(row.replayed, true, "Replay created a new measurement");
      assert.equal(row.event_id, event.event_id);
      assert.equal(row.received_ns, received_ns);
      assert.equal(row.position.sequence, sequence);
      if (seen.has(row.event_id)) {
        const first = seen.get(row.event_id);
        assert.equal(row.position.row, first);
        assert.deepEqual(event, events[first]);
        this.counts.retryAttempts++;
        continue;
      }
      seen.set(row.event_id, i);
      assert.equal(row.position.row, i);
      this.counts.identities++;
      if (BigInt(event.event_time.unix_nanos) < this.cutoff) {
        this.counts.beforeCutoff++;
        continue;
      }
      const list = this.expected[Number(event.tag) - 1];
      assert(list && list.length < 4096 && this.counts.visibleRows < 1_000_000, "Raw audit budget exceeded");
      // A sequence is at most 201,000 and each batch holds at most 4,096
      // attempts. Index by a single exact integer. Only hydrate one tag at a time.
      assert(i < 4096);
      list.push(sequence * 4096 + i);
      this.counts.visibleRows++;
      if (event.value === null) this.counts.absentValues++;
    }
  }

  expectedRow(event, received_ns, position) {
    const local = localEvent(event);
    local.event_time.unix_nanos = event.event_time.unix_nanos;
    return { source: 1, epoch: 1, metadata_revision: 1, event: local, received_ns, position };
  }

  raw(tag, rows) {
    assert.equal(tag, this.counts.tags + 1);
    const list = this.expected[tag - 1];
    const expected = list.map(key => {
      const sequence = Math.floor(key / 4096), row = key % 4096;
      const event = this.eventAt(sequence, row);
      assert.equal(Number(event.tag), tag);
      return this.expectedRow(event, this.groups.get(sequence)[2], { sequence, row });
    }).sort(chronological);
    assert.equal(rows.length, expected.length, "Raw count differs for tag " + tag);
    for (const [i, row] of rows.entries()) {
      if (this.processV2) expected[i].operation = "process";
      assert.deepEqual(row, expected[i], "Raw VTQ or receipt differs for " + expected[i].event.event_id);
      if (i && row.event.event_time.unix_nanos === rows[i - 1].event.event_time.unix_nanos) {
        this.counts.coincidentRows++;
      }
    }
    this.counts.tags++;
  }

  // With the fixed generator and clocks, the first ID and length identify the
  // entire batch. Include its original reception instant and sequence.
  receiptDigest(through) {
    const hash = createHash("sha256");
    for (let sequence = 1; sequence <= through; sequence++) {
      const group = this.groups.get(sequence);
      assert(group, "Missing receipt group " + sequence);
      hash.update(JSON.stringify([sequence, ...group]) + "\n");
    }
    return hash.digest("hex");
  }

  finish() {
    const { committed_sequence, expired_identities, journal_events } = this.storage;
    assert.equal(this.counts.tags, this.expected.length);
    assert.equal(this.groups.size, committed_sequence);
    assert.equal(this.counts.identities, expired_identities + journal_events);
    assert(this.counts.beforeCutoff >= expired_identities);
    return { ...this.counts, committedSequence: committed_sequence, retainedFromNs: String(this.cutoff),
      expiredIdentities: expired_identities, receiptGroupsSha256: this.receiptDigest(committed_sequence) };
  }
}
