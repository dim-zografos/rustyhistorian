# Backup and restore

**Current contract** · Under [ADR 0028](../adr/0028-native-only.md) the only accepted package contains manifest 3, catalogue 7, native WAL 2 and active Parquet schema 2. Run `rustyhistorian backup <stopped-state> <new-backup>` with exclusive access or use `POST /v2/operations/backup` with the backup identity during operation. Restore via `rustyhistorian restore <package> <new-root>`. Keep the incomplete marker on failure. Preserve failed destinations for diagnosis. Back up service configuration and credentials separately under appropriate access controls.

The capture pins files, copies WAL and witness and detaches the catalogue under the engine lock. Up to 128 MiB of logical catalogue pages can be copied into an isolated SQLite memory image for later compaction. Larger images can extend the lock duration. The copy must reconcile covered and recent observations, the retention fence, sparse interval guard, active Parquet inventory, source and tag revisions. Reconcile both versions, exact quality, retries and the collector frontier against the restored cut before reconnecting writers. An older restore cannot establish which later observations were delivered. See the [exchange checks](../../tests/README.md#native-backup-exchange).

## Historical preview procedures

The following earlier formats and routes remain only as context for dated evidence.

Use an existing, access-controlled parent directory for a new backup on a local filesystem. Windows inherits the parent ACL. Linux creates the backup and restore directories with owner-only permissions. An independent volume allows recovery if the historian volume is lost.

## Capture

For a stopped installation, run `rustyhistorian backup <state-directory> <new-backup-directory>`. The state directory must be available to the CLI's exclusive owner. The new backup directory must be absent.

For a running service, configure `backup_directory` and a dedicated mutual TLS client with permission `{"role":"backup"}`. Call `POST /v1/operations/backup` with `{"name":"shift-17"}`. The service creates `backup-shift-17` within the configured directory. Names accept 1–64 lowercase ASCII letters, digits or hyphens. The service runs one requested backup at a time. HTTP 201 reports the name, committed and archived sequence, and copied byte count. HTTP 409 means the backup name already exists. If a response is lost, check its directory for the completed manifest before choosing another name.

Allow the service account to write to the configured backup root. With the hardened systemd unit, authorize an external backup root through `ReadWritePaths` in a drop-in for that directory. Grant the installed Windows service identity access through the backup root ACL. [systemd execution configuration](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html) · [Windows service accounts](https://learn.microsoft.com/en-us/windows/win32/services/service-user-accounts)

The journal capture temporarily holds the journal owner. Under the backup capture protocol reserve up to 128 MiB of logical catalogue pages plus SQLite overhead in RAM for one service backup. Small native catalogues compact into the backup after capture. Larger catalogues and legacy journals compact under ownership. Expect longer pauses for these or for large WAL copies. Archived file transfer runs with ingestion and queries active. Plan enough capacity for an extra journal copy and the active Parquet files. A backup can hold retired file generations until it finishes. Manage completed backup copies through the installation's backup policy. The service leaves incomplete copies available for diagnosis.

## Backup versions

A SQLite reference backup uses manifest version 1. A native backup uses version 2. Capture copies the SQLite metadata snapshot and all surviving WAL files, including the independent witness, before releasing the journal owner. Completion validates the copied frames and witness against the captured sequence and row counts. The manifest binds the ordered range of numbered files, lengths and digest. Parquet files remain pinned through transfer. Plan for writer latency during capture and for simultaneous retention of active and retired files. Recovery preserves the original backend automatically. To convert a version 1 restore, follow the [native migration procedure](native-wal.md#migration-and-rollback).

## Restore

Run `rustyhistorian restore <backup-directory> <new-state-directory>`. Use an absent directory. The tool checks the manifest, journal and referenced segment digests, then opens and validates the restored cut. The restore includes tag revisions, exact typed observations and source time, quality status, replay identities, the retained boundary and the pending archive tail. Restore an older cut only with an operator-approved recovery point.

The source backup may come from another supported operating system. Provision service credentials, TLS client policy and service settings separately. Start a test process against the restored state and verify representative Raw reads and original receipt replays before pointing an installed service at it.

A failed or interrupted restore can leave a new directory with a `restore.incomplete` marker. The service rejects it. Retry from the completed backup into another absent directory. Keep source and backup paths under the installation's access controls. Digests detect corruption during restore and assume a trusted backup root.
