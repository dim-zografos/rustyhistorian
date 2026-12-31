# Operating a single historian

Use the [installation guide](release/INSTALL.md) to create a fresh isolated node and the [API guide](design/api-v2.md) for wire formats. Only an administrator with trusted local access should provision state or restore a store.

## Configuration

For a managed node, preserve the generated configuration. For manual setup start with [server.example.json](../examples/server.example.json). Replace the two fingerprint placeholders. Relative certificate and backup paths start at the JSON file's directory. Protect the file and private key from other accounts. Validate the candidate file as the service user before a controlled restart. Unknown configuration fields are rejected.

| Setting | Default or requirement | Effect |
|---|---|---|
| `listen`, `allow_non_loopback` | `127.0.0.1:8086`, false | Keep the default until DNS, trust, firewall and network boundaries are tested. |
| `server_certificate`, `server_key`, `client_ca` | Required | PEM server chain, matching private key and trusted client issuer. |
| `clients` | 1–256 registered identities | One permission per SHA-256 leaf pin. A reader can be scoped to up to 4,096 tags. |
| `archive_interval_ms` | 2,500 ms, range 25–60,000 | Maintenance interval. Inspect queue growth after changes. |
| `ingest_group_window_ms` | 0 ms, range 0–10 | Wait for grouping writes. A successful new receipt still requires a recoverable, visible observation. |
| `query_timeout_ms` | 8,000 ms, range 25–60,000 | History work deadline. Narrow requests before raising the budget. |
| `retention_seconds` | 1–9,223,372,036 | Fixed duration for the whole historian. |
| `retention_months` | 1–3,600 | Calendar months for the whole historian. |
| `retention_years` | 1–300 | Calendar years for the whole historian. |
| `backup_directory` | Optional | Existing protected writable directory for online capture. A backup identity needs this directory. |

## Tags and data quality

Keep the numeric tag ID stable across name and description changes. Use a tag administrator to set the source, value type, engineering unit and description. Retire a tag when acquisition ends. Preserve historical identity when names are reused. The trusted local source registry and HTTPS tag operations have different authority.

A process occurrence is identified by source, tag and UTC nanosecond. Preserve precision, offset and original quality when forwarding. A repeated label alone cannot identify a duplicate. Signed, unsigned, float, Boolean and text values keep their type. Preserve nulls and bad or uncertain quality. Never substitute zero for a missing reading. A denied or failed query cannot establish an empty history.

An editor can import distinct original occurrences or explicitly correct an instant or interval. In the [comparison view](images/history.png), ORIGINAL preserves what arrived and LATEST applies authorized corrections at the same captured commit. Later arrivals inside a corrected span remain subject to the mask. Read the [revision rules](design/api-v2.md#reading-a-version) before calculating totals.

## Administration and monitoring

Use the [local desktop application](../desktop/README.md) with a private local profile and one certificate per configured role. The installed shortcut selects its provisioned profile. Direct launch without arguments reads the current user’s default profile. Operators can review service and storage counters, tag administrators manage the registry and backup operators initiate capture. Readers can compare observations. Refresh before relying on a snapshot. Closing the application leaves the service running. The existing embedded routes remain available to authorized clients while desktop qualification is pending.

Record readiness, committed and archived sequence, queues, pending expiry, history timeouts, maintenance errors, free space and the last verified backup. Observe rates over comparable intervals. Correlate with Windows SCM events or the systemd journal. A responsive listener alone cannot establish recoverability.

## When space runs low

A new WAL commit must leave a 256 MiB recovery reserve. The writer checks free space on the WAL and catalogue volumes before mutating the WAL. If the proposed write would enter the reserve it stops accepting new data and returns HTTP 503 `disk_full` immediately, without a receipt. It never waits for space, evicts history for capacity or silently samples. Reads and verified exact retries remain possible. A later request rechecks capacity. A physical write or sync failure after admission requires recovery before more writes. Keep unconfirmed originals in the collector's durable queue.

Operator status shows the smaller available byte count, the reserve and whether free space has reached the reserve. A large batch or archive replacement can be refused earlier. These are point-in-time checks. Allow extra space for other processes and replacement files. The qualification host separately keeps 8 GiB free.

## Retention and compaction

Retention is **off by default**. Set at most one non-null period in the service JSON. To keep one calendar month use `"retention_months": 1`. To keep ten years use `"retention_years": 10` and remove the previous setting. In the desktop operator profile choose **Storage & retention**, then **Save settings draft**. Merge the generated fields into the service configuration. Choose **Unlimited** to disable future advancement. Run `rustyhistorian check-config server.json` before restarting the service. Back up before shortening the period.

Startup and maintenance subtract the period from the current UTC clock. Calendar periods preserve the time of day and clamp a missing date to the final day of the destination month. For example, 31 March 2024 at noon minus one month is 29 February at noon. Samples at the cutoff remain eligible. The same cutoff applies to all tags, backfills and versions. Ensure the host clock is correct before enabling expiry.

Retention advances a logical event-time fence. A successful write can subsequently expire. Requests before that fence are rejected, including a retry after expiry. Retain external receipts independently when operational records require them. Increasing the configured duration cannot bring expired data back. Schedule a verified backup before shortening it.

The local candidate consolidates on a fixed [UTC calendar](adr/0042-daily-archive.md). Allow local hard links within one state volume. Checkpoints may precede the final calendar name. Query the service for the current cut. Never copy a single calendar link as a backup. The immutable generation and the calendar entry share storage, so deduplicate hard links when measuring disk use.

Physical removal can lag behind visibility. Compaction writes a replacement while readers or backups may hold prior files. Never remove individual segments, witness records, catalogue sidecars or WAL files manually. Track both the unarchived queue and rows waiting for expiry.

## Storage sizing

Measure a representative interval with your tags, timestamps, quality changes, strings, revisions and retention settings. Divide settled logical bytes by **retained observations** after archive, expiry and compaction finish. Count the catalogue and indexes, journal and witness as well as Parquet. Separately measure allocated filesystem bytes, peak temporary overlap and growth during stopped maintenance.

At 1,000 retained values/s for one day the count is 86,400,000. Multiplying by an illustrative 10 bytes per row gives 864 MB before temporary work and backups. Replace that assumption with a site measurement. Budget additional space for the largest concurrent backup, restored copy, compaction, outbox growth and failure response time. The [short-window results](../benchmarks/release-candidate.md#remapped-windows-package-qualification) are workload-specific.

## Troubleshooting

| Symptom | First action |
|---|---|
| TLS failure or access denied | Check clock, server name, certificate validity, chain, client fingerprint and exact role. Keep verification enabled. |
| Missing response to a write | Retain the original in the collector outbox. Retry the identical batch with bounded backoff and check every receipt. |
| HTTP 410 | Quarantine expired work and reconcile the reported cutoff. Do not silently advance the outbox. |
| HTTP 422 capacity | Reduce the requested interval or batch. Use the Raw continuation for additional rows at a fixed commit. Separate queries can see different commits. |
| Increasing lag or a fenced writer | Pause admission, retain client queues, inspect disk and service errors, and preserve the original store. Verify recovery before resuming. |
| Backup outcome unknown | Check the named capture and logs locally. Validate by isolated restore before relying on it. Do not overwrite or automatically repeat an ambiguous operation. |

## Upgrade and disaster recovery

1. Preserve the existing executable, configuration, protected keys, retention cutoff, collector positions and an independently stored backup. Test restore before cutover.
2. Pause delivery to the server while collectors spool locally. Stop through the native manager. Follow the [platform upgrade procedure](release/INSTALL.md#administration-and-recovery). Avoid installing one private assembly over another with the same version.
3. For disaster recovery, restore offline to an absent directory. Reapply service permissions. Compare tag metadata, both historical views, quality, expiry and retained retry receipts at the backup cut. Account for later acknowledgements from external evidence. Reopen twice.
4. Resume delivery only after verification. If validation fails, isolate the failed copy and return to the preserved executable with its matching store. Keep unresolved writes queued. See the [backup protocol](design/backup-restore.md).
