// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

"use strict";

const byId = id => document.getElementById(id);
const set = (id, value) => { byId(id).textContent = value; };
const numbers = new Intl.NumberFormat();
const decimals = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 });
const quantity = value => numbers.format(BigInt(value));

function connection(label, problem = false) {
  const status = byId("connection");
  if (status.textContent !== label) status.textContent = label;
  status.classList.toggle("problem", problem);
}

async function request(path, body, timeout = 8000) {
  const response = await fetch(path, {
    method: body === undefined ? "GET" : "POST",
    headers: body === undefined ? undefined : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(timeout),
    cache: "no-store",
  });
  const value = await response.json();
  if (!response.ok) {
    const error = new Error(value.code || "unavailable");
    error.status = response.status;
    throw error;
  }
  return value;
}

function bytes(value) {
  let amount = Number(value);
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let index = 0;
  while (amount >= 1024 && index < units.length - 1) {
    amount /= 1024;
    index++;
  }
  return decimals.format(amount) + " " + units[index];
}

function duration(seconds) {
  if (seconds < 60) return decimals.format(seconds) + " s";
  if (seconds < 3600) return decimals.format(seconds / 60) + " min";
  return decimals.format(seconds / 3600) + " h";
}

let previousSample;
function retentionUnit(c) {
  return c.retention_months != null ? "months" : c.retention_years != null ? "years" : "seconds";
}

function showOperations(snapshot) {
  const { storage, load, ingest, queries, maintenance, configuration } = snapshot;
  const live = BigInt(storage.live_rows);
  const archived = BigInt(storage.archived_rows);
  const percent = live === 0n ? 0 : Number(archived * 1000n / live) / 10;
  const totalJournal = BigInt(storage.journal_file_bytes) + BigInt(storage.wal_file_bytes) + BigInt(storage.shm_file_bytes);
  const native = storage.native_wal;
  set("measurement-backend", storage.backend === "native" ? "Native WAL" :
    "Unknown");
  set("native-usage", native ? bytes(native.bytes) + " / " + bytes(native.limit_bytes) : "—");
  set("writer-state", native ? (native.requires_recovery ? "Recovery required" : storage.low_space ? "Stopped · low disk space" : "Ready") : "—");
  set("compactions", quantity(maintenance.compactions));
  set("queued-batches", quantity(load.queued_ingest_batches));
  set("last-ingest", ingest.successful_transactions === "0" ? "—" :
    decimals.format(Number(ingest.last_ingest_us) / 1000) + " ms");
  const count = BigInt(ingest.new_observations);
  const now = performance.now();
  const elapsed = previousSample && now - previousSample.now;
  const continuous = elapsed > 0 && count >= previousSample.count &&
    BigInt(snapshot.uptime_seconds) >= previousSample.uptime;
  set("ingest-rate", continuous ? decimals.format(Number(count - previousSample.count) * 1000 / elapsed) : "—");
  previousSample = { count, now, uptime: BigInt(snapshot.uptime_seconds) };
  set("live-rows", quantity(live));
  set("unarchived-rows", quantity(storage.unarchived_rows));
  set("journal-size", bytes(totalJournal + BigInt(native?.bytes ?? 0)));
  set("query-load", load.active_history_jobs + " / " + load.max_history_jobs);
  set("archive-percent", decimals.format(percent) + "% archived");
  byId("archive-meter").value = percent;
  set("archive-rows", quantity(archived));
  set("disk-free", storage.available_bytes == null ? "—" : bytes(storage.available_bytes));
  set("disk-reserve", storage.recovery_reserve_bytes == null ? "—" : bytes(storage.recovery_reserve_bytes));
  set("archive-bytes", bytes(storage.active_archive_bytes));
  set("active-segments", quantity(storage.active_segments));
  set("expired-rows", quantity(storage.expired_identities));
  set("pending-expiration", storage.pending_expiration === undefined ? "—" : quantity(storage.pending_expiration));
  const threshold = BigInt(storage.retained_from_ns);
  set("retained-from", threshold === -9223372036854775808n
    ? "No time cutoff"
    : new Date(Number(threshold / 1_000_000n)).toLocaleString());
  set("new-observations", quantity(ingest.new_observations));
  set("replayed", quantity(ingest.replayed_observations));
  set("queries", quantity(queries.successful));
  set("timeouts", quantity(queries.timed_out));
  set("busy", quantity(load.busy_responses));
  set("maintenance-errors", quantity(BigInt(maintenance.archive_errors) + BigInt(maintenance.maintenance_errors)));
  set("listen-address", configuration.listen);
  set("archive-interval", duration(configuration.archive_interval_ms / 1000));
  set("query-timeout", duration(configuration.query_timeout_ms / 1000));
  const unit = retentionUnit(configuration);
  const period = configuration["retention_" + unit];
  set("retention", period == null ? "Unlimited" : unit === "seconds" ? duration(period)
    : period + " " + (period === 1 ? unit.slice(0,-1) : unit));
  set("sample-time", "Updated " + new Date().toLocaleTimeString());
}

function operations() {
  let populated = false, previous;
  const list = byId("event-list");
  function log(message) {
    if (previous === message) return;
    previous = message;
    const li = document.createElement("li");
    li.textContent = new Date().toLocaleTimeString() + "  ·  " + message;
    list.prepend(li);
    if (list.childElementCount > 50) list.lastElementChild.remove();
  }
  byId("retention-unit").addEventListener("change", () => {
    byId("retention-setting").max = {seconds:9223372036, months:3600, years:300}[byId("retention-unit").value];
  });
  byId("settings-form").addEventListener("submit", event => {
    event.preventDefault();
    set("patch", JSON.stringify({
      archive_interval_ms: Number(byId("archive-setting").value),
      query_timeout_ms: Number(byId("timeout-setting").value),
      retention_seconds: null, retention_months: null, retention_years: null,
      ["retention_" + byId("retention-unit").value]: Number(byId("retention-setting").value) || null,
    }, null, 2));
  });
  const refresh = byId("refresh");
  async function update() {
    if (refresh.disabled || document.hidden) return;
    refresh.disabled = true;
    try {
      const snapshot = await request("/v2/operations/status");
      showOperations(snapshot);
      const { configuration: c, maintenance: m, storage, queries } = snapshot;
      if (!populated) {
        byId("archive-setting").value = c.archive_interval_ms;
        byId("timeout-setting").value = c.query_timeout_ms;
        const unit = retentionUnit(c);
        byId("retention-unit").value = unit;
        byId("retention-setting").max = {seconds:9223372036, months:3600, years:300}[unit];
        byId("retention-setting").value = c["retention_" + unit] ?? "";
        populated = true;
      }
      set("access-status", c.clients + " client fingerprints configured · Online backup " +
        (c.backup_enabled ? "enabled" : "disabled"));
      const fenced = storage.native_wal?.requires_recovery !== false;
      const health = fenced ? "Recovery required" : storage.low_space ? "Stopped · low disk space" : "Connected";
      connection(health, fenced || storage.low_space === true);
      log(health + " · Archive errors " + m.archive_errors + " · Maintenance errors " +
        m.maintenance_errors + " · Query timeouts " + queries.timed_out + " · Busy responses " + snapshot.load.busy_responses);
    } catch (error) {
      connection(error.message === "busy" ? "Service busy" : "Connection unavailable", true);
      log("Status unavailable. Last successful snapshot may be stale.");
    } finally {
      refresh.disabled = false;
    }
  }
  refresh.addEventListener("click", update);
  document.addEventListener("visibilitychange", update);
  setInterval(update, 5000);
  update();
}

const kinds = { float: "Float", signed: "Signed integer", unsigned: "Unsigned integer", boolean: "Boolean", text: "Text" };
const tagPath = "/v2/admin/tags";
const textError = error => ({
  busy: "The service is busy. Try again shortly.",
  tag_name_conflict: "Another active tag uses that name.",
  tag_revision_conflict: "This revision is out of date. Reopen the tag before saving.",
  invalid: "Check the tag identifiers and metadata.",
  not_found: "The tag, source, or metadata revision was not found.",
  capacity: "Too many results. Enter more of the tag name.",
  forbidden: "This certificate cannot administer tags.",
}[error.message] || "The service could not complete the request.");

function registry() {
  const form = byId("tag-form");
  const search = byId("tag-search");
  const rows = byId("tag-rows");
  const editor = byId("tag-editor");
  const retire = byId("retire-dialog");
  let selected = null;
  let editing = false;
  let searchVersion = 0;

  function showEditor(revision) {
    if (editing) return;
    selected = revision;
    byId("tag-id").value = revision?.definition.id ?? "";
    byId("tag-source").value = revision?.definition.source ?? "";
    byId("tag-kind").value = revision?.definition.kind ?? "float";
    byId("tag-name").value = revision?.metadata.name ?? "";
    byId("tag-unit").value = revision?.metadata.engineering_unit ?? "";
    byId("tag-description").value = revision?.metadata.description ?? "";
    byId("tag-id").readOnly = Boolean(revision);
    byId("tag-source").readOnly = Boolean(revision);
    byId("tag-unit").readOnly = revision?.metadata.engineering_unit != null;
    byId("tag-kind").disabled = Boolean(revision);
    byId("retire-tag").hidden = !revision || revision.retired;
    form.querySelector('button[type="submit"]').disabled = Boolean(revision?.retired);
    set("editor-title", revision ? "Edit tag" : "New tag");
    set("tag-revision", revision ? "Revision " + revision.revision : "");
    set("editor-status", revision?.retired ? "This tag is retired." : "");
    editor.hidden = false;
    byId("tag-name").focus();
  }

  function renderTable(revisions) {
    const fragment = document.createDocumentFragment();
    for (const revision of revisions) {
      const row = fragment.appendChild(document.createElement("tr"));
      const cell = row.insertCell();
      const button = cell.appendChild(document.createElement("button"));
      button.type = "button";
      button.className = "tag-link";
      button.textContent = revision.metadata.name;
      cell.appendChild(document.createElement("small")).textContent = revision.definition.id;
      for (const value of [kinds[revision.definition.kind], revision.metadata.engineering_unit ?? "—", revision.definition.source]) {
        row.insertCell().textContent = value;
      }
      button.addEventListener("click", () => showEditor(revision));
    }
    rows.replaceChildren(fragment);
  }

  async function find() {
    const version = ++searchVersion;
    try {
      const result = await request(tagPath, { operation: "search", contains: byId("find-tag").value.trim(), max_rows: 100 });
      if (version !== searchVersion) return;
      renderTable(result.tags);
      set("search-status", result.tags.length ? quantity(result.tags.length) + " matching tags" : "No matching tags");
      connection("Connected");
    } catch (error) {
      if (version !== searchVersion) return;
      rows.replaceChildren();
      set("search-status", textError(error));
      connection(error.status ? "Connected" : "Connection unavailable", !error.status);
    }
  }

  async function mutate(action) {
    if (editing) return;
    editing = true;
    const controls = [form.querySelector('button[type="submit"]'), byId("retire-tag"), byId("new-tag"), byId("close-editor")];
    controls.forEach(button => { button.disabled = true; });
    try {
      const revision = await request(tagPath, action);
      editing = false;
      showEditor(revision);
      set("editor-status", revision.retired ? "Tag retired" : "Saved as revision " + revision.revision);
      connection("Connected");
      find();
    } catch (error) {
      set("editor-status", textError(error));
    } finally {
      editing = false;
      controls.forEach(button => { button.disabled = false; });
      controls[0].disabled = Boolean(selected?.retired);
    }
  }

  search.addEventListener("submit", event => { event.preventDefault(); find(); });
  byId("new-tag").addEventListener("click", () => showEditor(null));
  byId("close-editor").addEventListener("click", () => { editor.hidden = true; byId("new-tag").focus(); });
  form.addEventListener("submit", event => {
    event.preventDefault();
    if (selected?.retired) return;
    const metadata = {
      name: byId("tag-name").value.trim(),
      description: byId("tag-description").value || null,
      engineering_unit: byId("tag-unit").value.trim() || null,
    };
    const action = selected
      ? { operation: "update", tag: selected.definition.id, expected_revision: selected.revision, metadata }
      : { operation: "create", tag: byId("tag-id").value, source: byId("tag-source").value, kind: byId("tag-kind").value, metadata };
    mutate(action);
  });
  byId("retire-tag").addEventListener("click", () => {
    if (!selected || selected.retired) return;
    set("retire-message", "Retire " + selected.metadata.name + "? Its historical observations remain available.");
    retire.showModal();
  });
  byId("cancel-retire").addEventListener("click", () => retire.close());
  byId("confirm-retire").addEventListener("click", () => {
    retire.close();
    if (selected && !selected.retired) {
      mutate({ operation: "retire", tag: selected.definition.id, expected_revision: selected.revision });
    }
  });
  find();
}

if (document.body.dataset.view === "operations") operations();
else if (document.body.dataset.view === "registry") registry();
else {
  connection("Backup operator");
  const form = byId("backup-form");
  form.addEventListener("submit", async event => {
    event.preventDefault();
    const button = form.querySelector("button");
    if (button.disabled) return;
    const input = byId("backup-name");
    const name = input.value;
    button.disabled = input.disabled = true;
    set("backup-result", "Copying and verifying the captured state…");
    set("restore-command", "rustyhistorian restore BACKUP NEW_STATE");
    try {
      const result = await request("/v2/operations/backup", { name }, 120000);
      set("backup-result", "Created backup-" + result.name + " · " + bytes(result.copied_bytes)
        + " · Commit " + result.committed_sequence + " · Archived through " + result.archived_sequence);
      set("restore-command", "rustyhistorian restore backup-" + result.name + " NEW_STATE");
    } catch (error) {
      set("backup-result", ({
        backup_exists: "This name already exists. Inspect the existing package before choosing another name.",
        invalid_backup_name: "Use 1–64 lowercase letters, digits or hyphens.",
        busy: "The service is busy. Check existing activity before trying again.",
        not_found: "No backup location is configured. Contact the host administrator.",
      })[error.message] || "Backup outcome unknown. Check the destination on the host before retrying.");
    } finally { button.disabled = input.disabled = false; }
  });
}
