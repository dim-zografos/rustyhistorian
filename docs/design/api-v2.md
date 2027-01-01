# Native process history v2

Release candidate 1.0 uses the [HTTP v2 contract](../openapi.json) under [ADR 0028](../adr/0028-native-only.md). Provision an empty root with `rustyhistorian init`. Remove the obsolete expected_backend setting. Older stores, manifests and routes are rejected. Preserve the original root and executable together. No migration or use of the SQLite measurement writer. The service uses bounded JSON, decimal strings for 64-bit fields, and certificate-scoped authorization. Use HTTP/1.1 over TLS 1.3. All writes are atomic per batch. A transport failure can conceal a committed write.

## Service setup

The RC2 MSI and Ubuntu first-run command register source 1 at epoch 1. Create tags with the tag administrator in Administration or over HTTPS. Additional sources require exclusive access through the [local tool](foreground.md). A fresh node uses distinct operator, tag administrator, backup, reader and collector identities. Supply a separate authorized history editor for corrections and occurrence imports. The bundled send.mjs and read.mjs clients exercise the example without an SDK. Use only a synthetic evaluation store.

For manual setup, register the source before starting the service. Configure an installation server certificate, its private key, and a client CA. Issue client certificates with client authentication usage. Configure the SHA-256 fingerprint of each authorized leaf certificate's DER encoding as 64 lowercase hex characters. Assign a single permission entry to each fingerprint and validate server name and chain on clients. Replace the placeholders below. Relative paths resolve from the configuration file.

```json
{
  "listen":"127.0.0.1:8086",
  "server_certificate":"server-chain.pem",
  "server_key":"server-key.pem",
  "client_ca":"client-ca.pem",
  "clients":[
    {"certificate_sha256":"<collector fingerprint>","permission":{"role":"collector","source":"1"}},
    {"certificate_sha256":"<editor fingerprint>","permission":{"role":"history_editor","source":"1"}},
    {"certificate_sha256":"<reader fingerprint>","permission":{"role":"reader","tags":["8","9"]}}
  ]
}
```

Check with `rustyhistorian check-config <config.json>` and start with `rustyhistorian serve <state> <config.json>`. Use separate identities for backup, operator and tag_admin. A backup identity needs a configured backup_directory. Non-loopback binding requires explicit configuration and network controls. A positive `retention_seconds`, `retention_months` or `retention_years` sets the [global retention period](../operations.md#retention-and-compaction). Select at most one. All default to null. A refused write at the recovery reserve returns HTTP 503 `disk_full` without receipts. Preserve and retry unconfirmed originals.

## Roles and routes

| Request | Scope | Semantics |
| --- | --- | --- |
| GET /v2/health | registered certificate | Listener readiness. |
| POST /v2/admin/tags | tag_admin | Search, read, create, update and retire metadata. |
| POST /v2/ingest | collector for batch source | Original process batch, real time or late within retention. |
| POST /v2/ingest/live | collector for sample source | One ordered delivery with the configured live recording policy. |
| POST /v2/history/write | history_editor for batch source | Tagged operation import_original or correct. Actor comes from the authenticated certificate fingerprint. |
| POST /v2/history/query | reader for tag | raw page, multi_raw, compare, first, latest endpoint, aggregate, intervals, interpolated or time_weighted. Optional version original or latest, default latest. |
| GET /v2/history/frontier | history_editor | Read expected_sequence as a decimal string before preparing an edit. |
| GET /v2/operations/status | operator | Read load, counters, maintenance and storage including committed_sequence. |
| POST /v2/operations/backup | backup | One pinned catalogue, native WAL, witness and segment cut. |

For a collector use the following shape with `Content-Type: application/json`.

```json
{"source":"1","epoch":"1","events":[{"tag":"8","event_id":"pump-10","event_time":{"unix_nanos":"1500000000","precision":9,"offset_minutes":0},"value":{"type":"float","value":5.2},"quality":{"class":"good","original":{"scheme":"source","code":192,"mapping_revision":1}}}]}
```

Tag, source, epoch, nanoseconds and signed or unsigned 64-bit values are canonical decimal strings. Float values are finite JSON numbers. Boolean and text use their JSON types. An absent value is null. Allowed quality classes are good, uncertain, bad and unknown. Up to 4,096 attempts and 4 MiB of typed payload per batch, subject to the transport limit. The receipts array follows request order. Each entry contains event_id, received_ns, replayed and position with sequence and zero-based row. Repeated original labels may differ from the current request. A 410 outside_retention includes retained_from_ns. Quarantine such work. On conflict inspect the submitted and stored originals and the correction frontier before deciding whether a new correction is appropriate.

Use the same batch shape for each write. An import wraps the batch in `{"operation":"import_original","batch":...}`. A correction wraps it in `{"operation":"correct","batch":...,"expected_sequence":"42","reason":"repeat calibration","end_ns":"99"}`. Omit end_ns for an exact single point. One to 64 strictly increasing replacement starts, one source and one tag per correction. Values use existing typed VTQ, with absent value only for non-good quality. The last covered nanosecond, reason, principal and point count accompany visible revision rows. The revision identifier is its server commit sequence. A stale guard succeeds only for the identical complete retained operation at expected_sequence + 1. Never silently refresh a guard. A concurrent unrelated commit can cause a conflict.

Process equality uses source, tag and UTC nanosecond. Compare exact typed payload, declared precision, offset and complete quality including class, original scheme, code and mapping revision. Signed and unsigned differ, finite float bits preserve signed zero, Boolean and text compare exactly. No NaN or infinity. Event ID is provenance. A process retransmission with a different label returns the original receipt in request order. Imports add event ID as occurrence in a separate original lane. Distinct imports may share an instant, even with identical payloads. Normal ingestion never creates a correction. Apply backfill within the cutoff only. Outside it reject the entire batch with outside_retention, including formerly successful retries. Document or quarantine expired outbox work. The server does not claim delivery for unknown lost requests.

ORIGINAL merges process and explicit occurrences. LATEST suppresses originals inside every visible correction, including late arrivals. An interval [a,b) contributes its replacement at a and masks raw samples until b. The greatest authorized commit position wins wherever corrections overlap. No invented raw sample at b. No implicit interpolation, resumption value or quality carry. Filter the same captured revision cut before ordering, cursor continuation, endpoint selection, extrema and average. Break ties by commit position. Reject changing version across a cursor. Limit each latest snapshot to [16,384 matching candidates and 4,096 distinct intervals](../adr/0034-revision-candidates.md) after filtering by visible sequence. Repeated corrections to an identical interval retain their individual stored positions. Resolve the highest one only for the captured view. Reject excessive work before returning any result. Raw query times are UTC nanoseconds and exclusive upper bounds.

## Live recording

The default `POST /v2/ingest` stays lossless for every tag. Backfills, imports and corrections bypass sampling. Use `POST /v2/admin/tags` with the tag administrator certificate and include `recording` on create or update. Supply the complete metadata as usual. Omitting recording on update preserves the current rule. A stale revision rejects the entire edit.

```json
{"operation":"update","tag":"8","expected_revision":"1","metadata":{"name":"Pressure","engineering_unit":"bar"},"recording":{"rule":{"mode":"percentage_delta","percent":0.5,"low":0,"high":100},"heartbeat_ms":60000}}
```

| Rule | Selection after the first real reading |
| --- | --- |
| `{"mode":"all"}` | All / Forced, every distinct observation. Default. |
| `{"mode":"cyclic","interval_ms":1000}` | First actual reading in each occupied UTC interval, aligned to Unix epoch using floor division. No timestamp rounding or gap filling. |
| `{"mode":"on_change"}` | Exact typed value change, including the sign of floating-point zero. |
| `{"mode":"absolute_delta","threshold":2.5}` | Numeric distance strictly greater than the finite nonnegative threshold. |
| `{"mode":"percentage_delta","percent":1,"low":-50,"high":50}` | Numeric distance strictly greater than percent times (high − low) divided by 100. Percent is 0–100. Finite high must exceed finite low. |

Intervals and optional `heartbeat_ms` are integer milliseconds from 1 to 4294967295. Numeric settings use finite binary64. Distances use exact binary arithmetic including full-width integer observations. Compare with the last selected live ORIGINAL, independent of later historical corrections and lossless writes. The next actual reading at or after the heartbeat deadline is selected. Silence never synthesizes samples.

Submit one request to `POST /v2/ingest/live` with the source collector certificate. The request body limit is 128 KiB.

```json
{"source":"1","epoch":"1","number":"1","event":{"tag":"8","event_id":"pump-10","event_time":{"unix_nanos":"1500000000","precision":9},"value":{"type":"float","value":5.2},"quality":{"class":"good"}},"force":false,"reconnected":true}
```

- Persist one outstanding delivery per tag. Start at number 1 per tag and active source epoch, advance by one only after a definitive success. On uncertainty resend the same request including flags. Only the most recent number is retryable. Changed retries conflict. Older numbers and gaps are rejected. The retention fence takes precedence. A filtered event cannot be retrieved.
- A 200 reply with `outcome` equal to `stored` or `replayed` carries a single `receipt` with the ordinary v2 receipt fields. A filtered response is exactly `{"outcome":"filtered"}`. It confirms a decision and carries no measurement receipt. The existing lossless Store and Forward adapter remains bound to the batch route.
- The first distinct observation, first after a rule change or expired baseline, complete quality and null transitions, and requests flagged `force` or `reconnected` always pass selection. Both flags default to false. Mark the first actual reading after reconnect explicitly. A collector may force only its own source. A conflicting original still fails.
- Distinct arrivals at or below the live event-time high water mark pass conservatively. Following a late insertion, the next reading beyond that mark re-establishes the baseline. This can store extra values in a disordered stream. Exact existing originals return a replay without manufacturing a new sample.

The exclusive-owner JSON-lines CLI `rustyhistorian run STATE` accepts the following commands. Use native JSON integers for CLI IDs, times and counters. The CLI must have sole ownership while the service is stopped.

```jsonl
{"op":"set_recording","tag":8,"expected_revision":1,"recording":{"rule":{"mode":"on_change"},"heartbeat_ms":60000}}
{"op":"recording","tag":8}
{"op":"ingest_live","sample":{"source":1,"epoch":1,"number":1,"event":{"tag":8,"event_id":"pump-10","event_time":{"unix_nanos":1500000000,"precision":9},"value":{"type":"float","value":5.2},"quality":{"class":"good"}}}}
```

See [ADR 0041](../adr/0041-live-recording.md) for retry, backup and recovery boundaries.

## Reading a version

Send the JSON body to `POST /v2/history/query`. Example for an ORIGINAL comparison across two tags in a one-second interval.

```json
{"mode":"multi_raw","tags":["8","9"],"range":{"start_ns":"1000000000","end_ns":"2000000000"},"max_rows_per_tag":64,"version":"original"}
```

All requested tags must be permitted for the reader. Supply 1–4 distinct identifiers. Receive `{"series":[[...],[...]]}` in tag order, including empty arrays. Capture the selected version and all tag snapshots under one engine lock. Execute after releasing the lock, serially with one deadline and shared result and file budgets. Reserve one snapshot permit per tag from the four available. Combined row allowance is 4,096 and combined event payload allowance is 8 MiB. If any limit fails the entire request fails. Narrow the interval or use single-tag raw pagination. Separate requests can observe different cuts.

Single-tag modes use `"tag":"8"` instead of tags. Raw accepts `max_rows` and an optional opaque `after`, returning rows and next. First and latest return observation or null. Aggregate accepts `max_samples` and returns quality counts, extrema and arithmetic average over eligible samples. The endpoint mode latest and the historical version latest are independent. In wire responses the absence of operation means process. For an import operation.kind is import. Corrections expose kind revision, actor, reason, last_ns and rows. The position sequence orders revisions. See [local protocol](foreground.md) for trusted local access.

## Numeric intervals

Use a reader authorized for the tag. Send the request to `POST /v2/history/query`. This example returns up to six ten-second intervals.

```json
{"mode":"intervals","tag":"8","range":{"start_ns":"1735689600000000000","end_ns":"1735689660000000000"},"width_ns":"10000000000","version":"original"}
```

The response contains a `buckets` array with exactly one entry for each requested interval, including gaps. Each bucket starts at the query start plus an integer multiple of the positive width. The exclusive end is clamped to the requested end. Both bounds are required. The server rejects more than 1,024 buckets and enforces the response byte limit, deadline and revision limits before returning any result.

- The version defaults to LATEST. A single pinned cut covers the whole request. At tied timestamps the native commit position orders first and last. Both are full observations, including bad and missing-value events.
- `count`, `good`, `uncertain`, `bad` and `unknown` are decimal strings. They measure sample coverage. A gap has count zero. No assumptions about time coverage or interpolation are made.
- `minimum` and `maximum` retain the earliest good observation at the extremum. `average` is the arithmetic mean of good numeric observations using exact accumulation and one binary64 rounding. With no good input all three fields are null.
- `status` is `missing` for no observations, `invalid` for observations without any good values, `partial` for mixed eligibility, and `valid` for only good observations. Raw retrieval remains available for exact samples.

## Comparing and calculating

The browser route `/history` is read-only for a reader certificate. It sends a compare request with one tag, range and max_rows, and displays the captured original and latest arrays with exact HTTPS identifiers. No version selector applies to compare. Keep max_rows at or below 2,048 per series. The page uses 512. Use the table to inspect exact values, provenance and quality. Timing, count and source-scoped authorization failures abort the entire comparison. A history editor cannot read observations through its editing permission. Its dedicated frontier endpoint exposes the global sequence for optimistic updates without granting general service status.

```json
{"mode":"interpolated","tag":"8","at_ns":"1500000000","max_gap_ns":"1000000000","max_samples":512,"version":"original"}
```

```json
{"mode":"time_weighted","tag":"8","range":{"start_ns":"1000000000","end_ns":"2000000000"},"max_hold_ns":"500000000","max_samples":512,"version":"latest"}
```

These numeric modes charge contextual scans against max_samples, from 1 to 4,096. Interpolated returns at_ns, status, value and the observed typed anchor when exact. For that anchor use the original typed payload for full integer precision. Time weighted returns range, status, average and string durations covered_ns, invalid_ns and missing_ns. See [ADR 0029](../adr/0029-versioned-calculations.md) for gap handling, coverage and arithmetic.

## Tag and operations clients

Use `Content-Type: application/json` on all POST requests. Each line is a separate tag request. Register source 1 locally before creating its tags. Skip creation when using an existing tag. Names, description and unit form replacement metadata. A stale revision must be re-read and reviewed. Retirement preserves history and prevents new identities.

```json
{"operation":"create","tag":"8","source":"1","kind":"float","metadata":{"name":"Pressure","engineering_unit":"bar"}}
{"operation":"search","contains":"Press","max_rows":20}
{"operation":"read","tag":"8"}
{"operation":"update","tag":"8","expected_revision":"1","metadata":{"name":"Pump pressure","engineering_unit":"bar"}}
{"operation":"retire","tag":"8","expected_revision":"2"}
```

Search returns tags. Create returns 201. Other successes return 200. Tag replies carry definition, revision, metadata, recording, retired and changed_ns. The backup role posts `{"name":"shift-01"}` to create backup-shift-01. Use 1–64 lowercase letters, digits or hyphens. The 201 response includes captured sequences and copied_bytes. The operator reads configuration, load, ingest, queries, maintenance and storage. Counters start over on process restart. Monitor native_wal.requires_recovery, unarchived_rows, pending_expiration, active_archive_bytes, archive_errors and busy_responses alongside disk space and collector queue age.

The service bounds the TLS listener to 16 connections, four ingest buffers, four engine jobs and two history jobs. Write bodies are at most 8 MiB, queries and tag operations 16 KiB, backup requests 1 KiB. Text is limited to 16 KiB of UTF-8. event_id and scheme use ASCII letters, digits, dot, colon, dash or underscore, up to 128 and 64 bytes respectively. Precision 0–9 must be consistent with timestamp divisibility. Preserve UTC offset minutes when known. A missing value requires non-good quality. Preserve the source's unsigned 32-bit status and positive mapping revision. Query bounds and context apply even to authorized readers. Use smaller pages or ranges when necessary.

## Bounded history requests

The file planner streams at most 64 file references per execution window plus one lookahead key. A wide range still incurs verification and query work, subject to the deadline and result limits. HTTP 422 with `{"code":"capacity"}` rejects the entire operation. The same code covers other work limits. An oversized encoded result can return `response_limit`. Neither is a successful empty page. Never keep a partial series from a failed response.

Reduce the **time range** first. For example, split [a,c) into [a,b) and [b,c), using the identical tag and version. Keep decimal nanosecond strings exact. Use a new cursor chain for each interval. A split read on a live server can see different commit cuts, revisions and retention floors. Use a quiescent restored copy when one consistent report is required. Do not average averages or splice interpolation contexts at the boundary. An original backfill with widely separated timestamps can also require a long scan of the archive. Bound its time span before submission. Never bisect a correction or an ambiguous write to work around an error.

`GET /v2/health` confirms a registered client can reach the listener. It does not check disk space, writer health or query completeness. Monitor `GET /v2/operations/status` using an operator leaf and alert on recovery required, growing backlogs and failed maintenance. There is no promised per-second quota. Respect concurrent job limits and bounded queues.

## Failures and retries

Errors include a machine-readable code where the server can send JSON. A handshake rejection, dropped connection or proxy failure need not return a JSON body. Preserve input and the original request identity after any ambiguous outcome.

| HTTP | Action |
|---|---|
| 400, 413, 415 | Fix invalid JSON, cursor or media type. Respect request limits. Restart an expired cursor as a new snapshot. |
| 403, 404, 405 | Check the certificate permission, resource and verb. Never widen permissions automatically. |
| 409 | Inspect identity conflict, name collision, retired tag, revision, backup name or epoch. Never blindly replace a correction guard. |
| 410 | Preserve the full rejected batch outside automated delivery. Review retained_from_ns with an operator. |
| 422 | Reduce query scope or batch size where appropriate. Investigate capacity errors before replay. |
| 503 | Back off with jitter for busy. For disk_full or unavailable, alert and verify recovery and storage first. |
| 504 | Query deadline. Narrow the request and check contention. A failed query is never an empty result. |

After loss of an ingestion reply retry the same bytes and verify receipt count, positions and content. For a correction repeat the original guard, batch, reason and end. For an ambiguous backup inspect the named package before creating another one. Reconnect long-running clients periodically. Connection age is limited to 60 seconds. Keep retry budgets bounded.

## Client examples

With credentials in the current private directory, use curl with TLS 1.3 and OpenSSL or LibreSSL PEM support. Windows Schannel uses a different client credential mechanism. For a PEM lab on Windows use a verified [portable build](https://curl.se/windows/) that reports LibreSSL or OpenSSL in curl --version. Replace PORT and set REPO to the source root. The [first sample](../../examples/original.json) and [comparison](../../examples/query.json) match [the runnable lab](../../examples/quickstart.mjs). Its `--serve` option prints a temporary directory and port and waits for Enter. In that lab the first command verifies an existing original and returns a replay.

```sh
curl --fail-with-body --http1.1 --tlsv1.3 --max-time 15 --cacert ca.pem --cert collector.pem --key collector.key --json "@$REPO/examples/original.json" "https://127.0.0.1:$PORT/v2/ingest"
curl --fail-with-body --http1.1 --tlsv1.3 --max-time 15 --cacert ca.pem --cert reader.pem --key reader.key --json "@$REPO/examples/query.json" "https://127.0.0.1:$PORT/v2/history/query"
```

[Python 3](../../examples/read.py) and [JavaScript](../../examples/read.mjs) accept the PEM directory and port. Run `node read.mjs PRIVATE_DIRECTORY PORT` from the directory containing the client examples. The JavaScript example uses query.json, a strict server check and a bounded response. [PowerShell](../../examples/Read-History.ps1) supports an already trusted server and a client certificate in the current user's store with `-ReaderThumbprint`. Alternatively use `./Read-History.ps1 -PemDirectory PRIVATE_DIRECTORY -CurlPath ABSOLUTE_CURL_PATH -Port PORT` with a trusted PEM-capable curl. It requests a single ORIGINAL page. The local certificate store locator differs from the SHA-256 DER fingerprint configured at the server. Never import the disposable lab CA into a machine-wide trust store.

## Collector Store & Forward

A Rust acquisition client may call the existing library from a bounded worker. Its transport function must implement the constraints below. The caller retains responsibility for validating and bounding source input, preserving a failed enqueue and scheduling retries.

```rust
use rustyhistorian::{Batch, Error, outbox::Outbox};

fn acquire(queue: &mut Outbox, input: &Batch) -> Result<(), Error> {
    queue.enqueue(input)
}

fn send_oldest(
    queue: &mut Outbox,
    authenticated_post: impl FnOnce(&[u8]) -> Result<(u16, Vec<u8>), Error>,
) -> Result<bool, Error> {
    queue.forward_v2(authenticated_post)
}
```

Use `rustyhistorian::outbox::Outbox` in the acquiring client, on its own private local path. Enqueue a validated ORIGINAL batch before any send. Keep ownership at acquisition until enqueue succeeds. Each pending file includes a SHA-256 checksum, a synchronized payload and an ordered name. The collector takes an exclusive owner lock. Keep one owner for the life of the queue. Closing that owner explicitly releases the lock even if a child process still holds a duplicate file descriptor. A competing opener must leave the directory intact and report the ownership conflict. Bound storage by configured logical bytes, at most 4,096 files and 8 MiB per payload. Account separately for filesystem allocation. Backpressure at capacity. Quarantine interrupted .partial files for investigation. They consume quota and never transmit automatically.

Call `forward_v2` in FIFO order with a synchronous transport callback. Both endpoints use `rustyhistorian::ingest_v2` for decimal fields, typed events and bounded receipt decoding. A local adapter with direct engine access can instead use the typed `forward_one` callback. The trusted adapter authenticates the server and binds the entire reply to the request. The queue checks cardinality, positions and fresh labels. A replay may return a different original label. Only a confirmed response authorizes removal. Delay and retry transient failures with bounded backoff in the adapter. A conflict, rejected epoch or retention fence blocks the head for explicit investigation. Preserve the pending data. No automatic drop, reclassification as import, or correction.

For each invocation the transport receives one JSON byte slice. POST it unchanged to /v2/ingest using the configured collector certificate and authenticated server, accepting no redirects. Return the HTTP status and complete response bytes. Apply a connection and body deadline, cap reads at 8 MiB before buffering and propagate interruptions. The queue checks both encoded sizes and enforces a strict HTTP 200 response with at most 4,096 receipts. An HTTP error returns DeliveryStatus with its numeric code. A 403 requires credentials or scope review. On 410 preserve the original batch and escalate the retention conflict. Never trust a response belonging to a different request. An application should perform synchronous forwarding on a dedicated worker and preserve sole queue ownership. Bound admission upstream if the worker is blocked.

The Windows loopback integration test reconnects to a real TLS listener after deliberately suppressing a successful response and reopening the sender. It checks a full-width unsigned value and timestamp above the JSON safe integer range, the original commit position and receipt time, and an unauthorized attempt. Tests also cover signed zero, noncanonical replies, wrong row counts, status 410, excessive payloads and a successful replay using a different label.

This library supplies durable staging and replay, with an application-supplied transport. It is separate from the server WAL. A process exit between server commit and confirmation leaves the original queued. Reopen validates files before forwarding. Directory synchronization follows the existing platform contract. Physical power interruption, storage controller behavior and a packaged remote collector remain unqualified.
