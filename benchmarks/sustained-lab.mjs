// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

import { execFileSync, spawn } from "node:child_process";
import { X509Certificate } from "node:crypto";
import { once } from "node:events";
import { mkdir, open, readFile, readdir, stat, writeFile } from "node:fs/promises";
import { Agent, request } from "node:https";
import { join } from "node:path";
import { performance } from "node:perf_hooks";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { retireIdle } from "./harness/reset.mjs";

import { linuxThreads, threadLimit } from "./harness/thread-profile.mjs";

export function command(binary, args, options = {}) {
  return execFileSync(binary, args, { windowsHide: true, encoding: "utf8", ...options }).trim();
}

export const certificateNames = ["ca", "server", "collector", "reader"];

export async function provisionTls(lab, tags, archiveMs, retentionSeconds, openssl,
  listen = "127.0.0.1:0", { telemetry = false, administration = false, backupAt, groupWindowMs, queryTimeoutMs } = {}) {
  const certificate = (args) => command(openssl, args, { cwd: lab, stdio: ["ignore", "pipe", "pipe"] });
  certificate([
    "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2",
    "-keyout", "ca.key", "-out", "ca.pem", "-subj", "/CN=RustyHistorian synthetic benchmark CA",
    "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign",
  ]);
  const leaves = certificateNames.slice(1);
  if (administration) leaves.push("tag_admin","history_editor");
  if (telemetry) leaves.push("operator");
  if (backupAt) leaves.push("backup");
  for (const name of leaves) {
    const usage = name === "server" ? "serverAuth\nsubjectAltName=IP:127.0.0.1" : "clientAuth";
    await writeFile(join(lab, name + ".extensions"),
      "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=" + usage + "\n");
    certificate([
      "req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes",
      "-keyout", name + ".key", "-out", name + ".csr", "-subj", "/CN=" + name,
    ]);
    certificate([
      "x509", "-req", "-days", "2", "-in", name + ".csr", "-CA", "ca.pem", "-CAkey", "ca.key",
      "-CAcreateserial", "-out", name + ".pem", "-extfile", name + ".extensions",
    ]);
  }
  async function fingerprint(name) {
    const pem = await readFile(join(lab, name + ".pem"));
    return new X509Certificate(pem).fingerprint256.replaceAll(":", "").toLowerCase();
  }
  const options = {
    listen,
    archive_interval_ms: archiveMs,
    server_certificate: "server.pem", server_key: "server.key", client_ca: "ca.pem",
    clients: [
      { certificate_sha256: await fingerprint("collector"), permission: { role: "collector", source: "1" } },
      { certificate_sha256: await fingerprint("reader"), permission: { role: "reader", tags: tags.map(String) } },
    ],
  };
  if (administration) options.clients.push(
    { certificate_sha256: await fingerprint("tag_admin"), permission: { role: "tag_admin" } },
    { certificate_sha256: await fingerprint("history_editor"), permission: { role: "history_editor", source: "1" } },
  );
  if (retentionSeconds) options.retention_seconds = retentionSeconds;
  if (telemetry) options.clients.push({
    certificate_sha256: await fingerprint("operator"), permission: { role: "operator" },
  });
  if (backupAt) {
    await mkdir(join(lab, "backups"));
    options.backup_directory = "backups";
    options.clients.push({ certificate_sha256: await fingerprint("backup"), permission: { role: "backup" } });
  }
  if (groupWindowMs !== undefined) options.ingest_group_window_ms = groupWindowMs;
  if (queryTimeoutMs !== undefined) options.query_timeout_ms = queryTimeoutMs;
  await writeFile(join(lab, "server.json"), JSON.stringify(options));
}

export async function createClient(lab, name, connections, deadlineMs) {
  const [ca, cert, key] = await Promise.all(
    ["ca.pem", name + ".pem", name + ".key"].map(file => readFile(join(lab, file))),
  );
  const agent = new Agent({ keepAlive: true, maxSockets: connections, ca, cert, key, minVersion: "TLSv1.3" });
  const births = new WeakMap();
  let rotations = 0;
  function send(method, address, path, body, timeoutMs = deadlineMs) {
      return new Promise((resolve, reject) => {
        const encoding = performance.now();
        rotations += retireIdle(agent, births, encoding);
        const content = body === undefined ? undefined : JSON.stringify(body);
        const encoded = performance.now();
        const url = new URL("https://" + address + path);
        const req = request(url, {
          agent, method,
          headers: content === undefined ? undefined :
            { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(content) },
        }, (response) => {
          const headers = performance.now();
          let text = "";
          response.setEncoding("utf8");
          response.on("data", chunk => { text += chunk; });
          response.on("error", reject);
          response.on("end", () => {
            try {
              const decoding = performance.now();
              const data = JSON.parse(text);
              resolve({ status: response.statusCode, data, timing: {
                encodeMs: encoded - encoding, decodeMs: performance.now() - decoding,
                beforeHeadersMs: headers - encoded, bodyTransferMs: decoding - headers,
              } });
            } catch (error) {
              reject(error);
            }
          });
        });
        req.on("socket", socket => {
          if (!births.has(socket)) births.set(socket, encoding);
        });
        const timeout = setTimeout(() => {
          const error = new Error("Request reached its deadline");
          error.code = "deadline";
          req.destroy(error);
        }, timeoutMs);
        req.on("error", reject);
        req.on("close", () => clearTimeout(timeout));
        req.end(content);
      });
  }
  return {
    rotations: () => rotations,
    post: (address, path, body, timeoutMs) => send("POST", address, path, body, timeoutMs),
    get: (address, path) => send("GET", address, path),
    close() { agent.destroy(); },
  };
}

function completed(child) {
  const closed = once(child, "close");
  closed.catch(() => {});
  return closed;
}

export async function session(binary, state, operation, { signal, timeoutMs = 60_000 } = {}) {
  signal?.throwIfAborted();
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 600_000) {
    throw new RangeError("Invalid local session deadline");
  }
  const child = spawn(binary, ["run", state], { windowsHide: true, signal, stdio: ["pipe", "pipe", "inherit"] });
  const closed = completed(child);
  const inputFault = new Promise((_, reject) => child.stdin.on("error", reject));
  inputFault.catch(() => {});
  const output = createInterface({ input: child.stdout, crlfDelay: Infinity });
  const lines = output[Symbol.asyncIterator]();
  async function receive() {
    const timer = new AbortController();
    try {
      const line = await Promise.race([
        lines.next(), inputFault,
        sleep(timeoutMs, undefined, { signal: timer.signal, ref: false }).then(() => {
          throw new Error("Local engine deadline");
        }),
      ]);
      if (line.done) throw new Error("Local engine closed early");
      return JSON.parse(line.value, (_key, value, context) =>
        Number.isInteger(value) && !Number.isSafeInteger(value) ? context.source : value);
    } finally {
      timer.abort();
    }
  }
  try {
    if ((await receive()).status !== "ready") throw new Error("Expected local engine readiness");
    const result = await operation(async body => {
      if (!child.stdin.write(JSON.stringify(body) + "\n")) {
        await Promise.race([once(child.stdin, "drain"), inputFault]);
      }
      const reply = await receive();
      if (reply.status !== "ok") {
        throw Object.assign(new Error(JSON.stringify(reply)), {
          engineCode: reply.data?.code, engineMessage: reply.data?.message
        });
      }
      return reply.data;
    }, child.pid);
    child.stdin.end();
    if ((await closed)[0] !== 0) throw new Error("Local engine failed");
    return result;
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await closed.catch(() => {});
    output.close();
  }
}

export async function start(binary, lab, state, log, profile, config = "server.json") {
  const stderr = await open(join(lab, log), "wx");
  let child, closed, output, readyLine;
  try {
    child = spawn(binary, ["serve", state, join(lab, config)], {
      windowsHide: true, stdio: ["ignore", "pipe", stderr.fd],
      env: { ...process.env, RUSTYHISTORIAN_PROFILE: profile ? "1" : "0" },
    });
    closed = completed(child);
    output = createInterface({ input: child.stdout, crlfDelay: Infinity });
    const signal = AbortSignal.any([AbortSignal.timeout(60_000), signalOnExit(closed)]);
    readyLine = once(output, "line", { signal });
    readyLine.catch(() => {});
  } finally {
    await stderr.close();
  }
  async function terminate() {
    if (child.exitCode === null && child.signalCode === null) child.kill("SIGKILL");
    await closed.catch(() => {});
    output.close();
  }
  try {
    const [line] = await readyLine;
    const ready = JSON.parse(line);
    if (ready.status !== "ready" || !/^127\.0\.0\.1:\d+$/.test(ready.address)) {
      throw new Error("Expected isolated HTTPS listener readiness");
    }
    return { address: ready.address, backend: ready.backend, pid: child.pid, terminate };
  } catch (error) {
    await terminate();
    throw error;
  }
}

function signalOnExit(closed) {
  const controller = new AbortController();
  closed.then(() => controller.abort(), () => controller.abort());
  return controller.signal;
}

export async function treeBytes(directory, seen = new Set()) {
  let sum = 0;
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    try {
      if (entry.isDirectory()) sum += await treeBytes(path, seen);
      if (entry.isFile()) {
        const {dev,ino,nlink,size} = await stat(path,{bigint:true});
        const key = dev + ":" + ino;
        if (nlink > 1n && seen.has(key)) continue;
        if (nlink > 1n) seen.add(key);
        sum += Number(size);
      }
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
  }
  return sum;
}

export function resourceSampler(pid, onSample = () => {}, threadDetails = false) {
  const records = [];
  function record(sample) {
    records.push(sample);
    onSample(sample);
  }
  if (process.platform === "win32") {
    const script = [
      "Add-Type -TypeDefinition @'",
      "using System;",
      "using System.Runtime.InteropServices;",
      "public static class ForgeBenchmarkStatistics {",
      "  [StructLayout(LayoutKind.Sequential)]",
      "  public struct Counters {",
      "    public ulong Reads, Writes, Other, ReadBytes, WriteBytes, OtherBytes;",
      "  }",
      '  [DllImport("kernel32.dll")]',
      "  public static extern bool GetProcessIoCounters(IntPtr process, out Counters counters);",
      "}",
      "'@",
      "$forgeBenchmarkPid = " + pid,
      "while ($true) {",
      "  $forgeProcess = Get-Process -Id $forgeBenchmarkPid -ErrorAction SilentlyContinue",
      "  if ($null -eq $forgeProcess) { break }",
      "  $forgeIo = New-Object ForgeBenchmarkStatistics+Counters",
      "  $forgeHasIo = [ForgeBenchmarkStatistics]::GetProcessIoCounters($forgeProcess.Handle, [ref]$forgeIo)",
      "  $forgeReadBytes = $null",
      "  $forgeWriteBytes = $null",
      "  if ($forgeHasIo) {",
      "    $forgeReadBytes = $forgeIo.ReadBytes",
      "    $forgeWriteBytes = $forgeIo.WriteBytes",
      "  }",
      ...(threadDetails ? [
        "  $forgeThreads = @($forgeProcess.Threads)",
        "  $forgeMeasured = @(foreach ($task in ($forgeThreads | Select-Object -First " + threadLimit + ")) {",
        "    try {",
        "      $lifetime = $task.StartTime.ToUniversalTime().Ticks",
        "      $seconds = $task.TotalProcessorTime.TotalSeconds",
        "      if ($null -ne $seconds) {",
        "        [pscustomobject]@{ id = [string]$task.Id + '/' + $lifetime; cpuSeconds = $seconds }",
        "      }",
        "    } catch { continue }",
        "  })",
      ] : []),
      "  [pscustomobject]@{",
      ...(threadDetails ? ["    threadCount = $forgeThreads.Count", "    threads = $forgeMeasured"] : []),
      "    utc_ms = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()",
      "    cpu_seconds = $forgeProcess.TotalProcessorTime.TotalSeconds",
      "    rss_bytes = $forgeProcess.WorkingSet64",
      "    peak_rss_bytes = $forgeProcess.PeakWorkingSet64",
      "    private_bytes = $forgeProcess.PrivateMemorySize64",
      "    read_transfer_bytes = $forgeReadBytes",
      "    write_transfer_bytes = $forgeWriteBytes",
      "  } | ConvertTo-Json -Depth 4 -Compress",
      "  Start-Sleep -Milliseconds 1000",
      "}",
    ].join("\n");
    const encoded = Buffer.from(script, "utf16le").toString("base64");
    const child = spawn("powershell.exe", ["-NoProfile", "-NonInteractive", "-EncodedCommand", encoded], {
      windowsHide: true, stdio: ["ignore", "pipe", "pipe"],
    });
    const closed = completed(child);
    const lines = createInterface({ input: child.stdout, crlfDelay: Infinity });
    lines.on("line", line => { if (line.startsWith("{")) record(JSON.parse(line)); });
    const errors = [];
    child.stderr.on("data", chunk => { if (errors.length < 8) errors.push(chunk.toString()); });
    return async () => {
      child.kill();
      await closed.catch(() => {});
      lines.close();
      if (records.length === 0) console.error("Windows process sampling unavailable", errors.join("").slice(0, 1000));
      return records;
    };
  }

  const ticks = Number(command("getconf", ["CLK_TCK"]));
  let stopped = false;
  async function capture() {
    const [stat, memory, io] = await Promise.all(
      ["stat", "status", "io"].map(file => readFile("/proc/" + pid + "/" + file, "utf8")),
    );
    const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
    const bytes = key => Number(memory.match(new RegExp("^" + key + ":\\s+(\\d+)", "m"))?.[1]) * 1024;
    const counter = key => Number(io.match(new RegExp("^" + key + ":\\s+(\\d+)", "m"))?.[1]);
    const utc_ms = Date.now();
    const details = threadDetails ? await linuxThreads(pid, ticks).catch(() => ({})) : {};
    record({
      ...details, utc_ms,
      cpu_seconds: (Number(fields[11]) + Number(fields[12])) / ticks,
      rss_bytes: bytes("VmRSS"),
      peak_rss_bytes: bytes("VmHWM"),
      read_transfer_bytes: counter("rchar"),
      write_transfer_bytes: counter("wchar"),
      read_storage_bytes: counter("read_bytes"),
      write_storage_bytes: counter("write_bytes"),
    });
  }
  let pending;
  function sample() {
    if (pending || stopped) return;
    pending = capture().catch(() => {}).finally(() => { pending = undefined; });
  }
  const timer = setInterval(sample, 1000);
  sample();
  return async () => {
    stopped = true;
    clearInterval(timer);
    await pending;
    await capture().catch(() => {});
    return records.sort((first, second) => first.utc_ms - second.utc_ms);
  };
}
