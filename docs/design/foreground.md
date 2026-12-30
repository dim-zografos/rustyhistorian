# RustyHistorian foreground engine interface

Use `init` only with an absent or empty directory. `{"op":"measurement_backend"}` reports `native`. The current [versioned history model](api-v2.md) requires catalogue 7. A local owner controls the process. Do not expose this trusted stream to network clients.

The `rustyhistorian` executable provides a local JSON Lines process interface for synthetic development and process recovery tests. Create a dedicated state directory with `rustyhistorian init <state-directory>`, then run `rustyhistorian run <state-directory>`. The engine opens the existing journal, acquires exclusive ownership and writes `{"status":"ready"}` after the recovery checks. An end of input stops the process. Use a fresh directory for independent tests.

| Request | Input and output |
| --- | --- |
| `register_source` | Positive `source` and `epoch` integers. Identical registration is idempotent. |
| `register_tag` | `tag` with `id`, scoped `source` and one of `float`, `signed`, `unsigned`, `boolean` or `text`. |
| `create_tag` | The same `tag` plus `metadata` with `name`, optional `description` and optional `engineering_unit`. Returns the saved revision. |
| `update_tag` and `retire_tag` | Tag ID and `expected_revision`. Updates also include replacement `metadata`. Retiring blocks new identities and preserves rows and old retries. |
| `tag` and `find_tags` | Fetch a tag by ID with optional historic revision, or search active names using `contains` and `max_rows`. Matching is case-sensitive. |
| `set_recording` and `recording` | Edit with tag, expected_revision and recording, or inspect a tag with an optional revision. See [policy syntax](api-v2.md#live-recording). |
| `ingest_live` | One ordered `sample` for an explicitly sampled stream. Inspect outcome before looking for a receipt. |
| `compact` | Consolidate one UTC date and type. Repeat until the result is null. Keep generation names private. |
| `ingest` | `batch` with `source`, `epoch` and an `events` array. Returns durable receipts in request order. Retry identical process content after ambiguous delivery. |
| `import_original` | `batch` uses each event label as its distinct occurrence identifier at that tag and time. |
| `correct` | `batch`, `expected_sequence`, optional exclusive `end_ns` and `reason`. The trusted local process assigns actor `local-owner`. Use authenticated HTTPS for individual attribution. |
| `multi_raw` | Ordered `tags`, `range`, `max_rows_per_tag` and optional `version`. Returns nested arrays in tag order. |
| `flush` | Publish up to 4,096 committed rows in one or more immutable Parquet segments, preserving whole commits. Returns the new persisted sequence and counts. |
| `raw` | Positive `tag`, `range` with `start_ns` and optional exclusive `end_ns`, and `max_rows`. Returns ordered typed observations. |
| `raw_page` | The same input as `raw` with optional `after`. Returns ordered `rows` and `next`, which is null on the last page. Pass `next` back as `after` with the original tag and range. |
| `intervals` | Numeric tag, finite range, positive integer `width_ns` and optional version. Returns the [bucket array](api-v2.md#numeric-intervals) with integer counts. |
| `aggregate` | Positive numeric `tag`, the same `range` and a `max_samples` budget between 1 and 4,096. Returns quality counts, the original extrema and the arithmetic mean for the complete range. |
| `interpolated` | Numeric `tag`, `at_ns`, `max_gap_ns`, `max_samples` and optional version. Returns the observed anchor when exact. |
| `time_weighted` | Numeric `tag`, finite `range`, `max_hold_ns`, `max_samples` and optional version. Returns average and accounted durations. |
| `first` and `latest` | Positive `tag` and the same `range`. Return one observed measurement or null if the range is empty. The selected observation keeps its original quality. |
| `event` | `source`, `epoch` and `event_id` as supplied at ingestion. Diagnostic over retained labels. Returns null when absent and fails on ambiguity or excessive scan cost. |

For raw, raw_page, first, latest, aggregate, intervals and multi_raw include `"version":"original"` or `"version":"latest"`. Default latest. The endpoint called latest selects the last observed row of the chosen version.

Each request has an `op` field and its input members. Each response has a `status` and, for completed commands, a `data` member. Request failures have `status: "error"` and data with `code` and `message`. An oversized line yields a capacity error and closes the session. The frame limit is 8 MiB including the line ending. The journal separately limits per-batch rows, typed payload bytes, SQLite pages and total journal events. The local binary uses full-width JSON integers, which need a lossless parser. A stable remote API has its own versioning and transport requirements.

```json
{"op":"register_source","source":1,"epoch":1}
{"op":"register_tag","tag":{"id":8,"source":1,"kind":"unsigned"}}
{"op":"ingest","batch":{"source":1,"epoch":1,"events":[{"tag":8,"event_id":"meter-1","event_time":{"unix_nanos":1,"precision":9},"value":{"type":"unsigned","value":18446744073709551615},"quality":{"class":"good","original":{"scheme":"synthetic","code":192,"mapping_revision":1}}}]}}
{"op":"raw","tag":8,"range":{"start_ns":0,"end_ns":2},"max_rows":100}
{"op":"raw_page","tag":8,"range":{"start_ns":0,"end_ns":2},"max_rows":100}
{"op":"aggregate","tag":8,"range":{"start_ns":0,"end_ns":2},"max_samples":100}
```

Pipe `rustyhistorian simulate 1701 500` into `rustyhistorian run <state-directory>` to generate deterministic registrations and writes. The simulator streams bounded batches of analog, signed, unsigned, discrete and string values, with bad and uncertain values, missing payloads, out-of-order time and repeated IDs. The writer and query contracts are specified in [ADR 0028](../adr/0028-native-only.md).

Raw queries combine published Parquet files and recent Arrow rows through DataFusion. Each read captures the current committed frontier. A flush during a captured read preserves that read's result. The prototype bounds query results, the number and total size of candidate files, and memory used by plan execution.

The first page of `raw_page` fixes the committed frontier for the traversal. Later pages exclude newly committed observations, including late data within the original time range. The cursor is usable with the same local state after flush and restart. Serialize it with a lossless JSON parser and carry it over verbatim. See the pagination contract.
