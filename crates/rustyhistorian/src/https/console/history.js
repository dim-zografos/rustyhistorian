// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

"use strict";

function formatNs(text) {
  const ns = BigInt(text);
  const fraction = (ns % 1000000000n + 1000000000n) % 1000000000n;
  const seconds = (ns - fraction) / 1000000000n;
  return new Date(Number(seconds) * 1000).toISOString().slice(0, 19).replace("T", " ")
    + "." + String(fraction).padStart(9, "0");
}

function interval(start, end) {
  const a = BigInt(start), b = BigInt(end);
  if (a < -(1n << 63n) || b >= (1n << 63n) || a >= b) {
    throw new RangeError("Choose a non-empty interval of signed 64-bit nanoseconds.");
  }
  return { start_ns: String(a), end_ns: String(b) };
}

function valueText(value) {
  if (value === null) return "NULL";
  if (value.type === "text") return JSON.stringify(value.value);
  return Object.is(value.value, -0) ? "-0" : String(value.value);
}

function groups(data) {
  const byTime = new Map();
  for (const version of ["original", "latest"]) {
    for (const row of data[version]) {
      const time = row.event.event_time.unix_nanos;
      if (!byTime.has(time)) byTime.set(time, { time, original: [], latest: [] });
      byTime.get(time)[version].push(row);
    }
  }
  const all = [...byTime.values()].sort((a,b) => Number(BigInt(a.time) - BigInt(b.time)));
  for (const g of all) {
    g.changed = g.original.length !== g.latest.length || g.original.some(({position}, i) =>
      position.sequence !== g.latest[i].position.sequence || position.row !== g.latest[i].position.row);
  }
  return all;
}

const byId = id => document.getElementById(id);
function append(parent, type, text, name) {
  const node = document.createElement(type);
  if (name) node.className = name;
  if (text !== undefined) node.textContent = text;
  parent.append(node);
  return node;
}

function renderRows(cell, rows) {
  if (!rows.length) append(cell, "small", "No observation");
  for (const { event, operation, position, source, received_ns } of rows) {
    const { quality, value } = event;
    append(cell, "strong", valueText(value));
    append(cell, "small", (value?.type ?? "Absent") + " · " + quality.class,
      quality.class === "good" ? "" : "invalid");
    const details = append(cell, "details");
    append(details, "summary", (operation?.kind ?? "process") + " · " + position.sequence + "/" + position.row);
    append(details, "small", "Source " + source + " · " + event.event_id);
    append(details, "small", "Received " + formatNs(received_ns) + " UTC");
    if (quality.original) {
      const q = quality.original;
      append(details, "small", q.scheme + " · code " + q.code + " · mapping " + q.mapping_revision);
    }
    if (operation?.kind === "revision") {
      append(details, "p", operation.reason);
      append(details, "small", "Actor " + operation.actor);
      append(details, "small", "Through " + formatNs(operation.last_ns) + " UTC");
    }
  }
}

function startReader() {
  const form = byId("history-query"), filter = byId("changes"), button = form.querySelector("button");
  const now = BigInt(Date.now()) * 1000000n;
  byId("end").value = String(now);
  byId("start").value = String(now - 60000000000n);
  let rows = [];
  function render() {
    const table = byId("values");
    table.replaceChildren();
    for (const group of rows) {
      if (filter.checked && !group.changed) continue;
      const tr = append(table, "tr", undefined, group.changed ? "changed" : "");
      const time = append(tr, "td",formatNs(group.time));
      append(time, "small",group.time + " ns");
      renderRows(append(tr,"td"),group.original);
      renderRows(append(tr,"td"),group.latest);
      append(tr, "td", !group.changed ? "Unchanged" : !group.latest.length ? "Masked"
        : !group.original.length ? "Revision added" : "Revised");
    }
    byId("empty").hidden = table.childElementCount > 0;
    byId("empty").textContent = rows.length ? "No differences in this interval." : "No observations in this interval.";
  }
  filter.addEventListener("change",render);
  form.addEventListener("submit", async event => {
    event.preventDefault();
    if (button.disabled) return;
    button.disabled = true;
    byId("results").hidden = true;
    byId("connection").textContent = "Reading";
    byId("message").textContent = "Capturing both versions…";
    try {
      const range = interval(byId("start").value, byId("end").value);
      const tag = byId("tag").value;
      const response = await fetch("/v2/history/query", {method:"POST",
        headers:{"Content-Type":"application/json"},cache:"no-store",signal:AbortSignal.timeout(10000),
        body: JSON.stringify({mode:"compare",tag,range,max_rows:512})});
      const data = await response.json();
      if (!response.ok) {
        if (response.status === 403) throw new Error("The reader certificate cannot read this tag.");
        if (response.status === 410) throw new Error("Choose a start at or after " + data.retained_from_ns + " ns.");
        throw new Error("History request failed (" + data.code + "). Check the tag and narrow the interval.");
      }
      rows = groups(data);
      filter.checked = false;
      render();
      byId("results-title").textContent = "Tag " + tag + " · " + rows.filter(g => g.changed).length + " changed times";
      byId("message").textContent = data.original.length + " original · " + data.latest.length
        + " latest · " + formatNs(range.start_ns) + " to " + formatNs(range.end_ns) + " UTC";
      byId("results").hidden = false;
      byId("connection").textContent = "Snapshot loaded";
    } catch (error) {
      rows = [];
      byId("values").replaceChildren();
      byId("message").textContent = error.message;
      byId("connection").textContent = "Read failed";
    } finally { button.disabled = false; }
  });
}

if (typeof document !== "undefined") startReader();
