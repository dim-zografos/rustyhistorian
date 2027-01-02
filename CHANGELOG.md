# Changelog

## [1.0.0-rc.2](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.2) · 2 January 2027 · unsigned pre-release

- Package native Administration with the service. Add local mutual TLS provisioning, Windows Installer setup and a one-time Ubuntu setup command.
- Fix collector outbox reopening on Linux when a child process inherits a file descriptor.
- Add revisioned live recording policies, ordered per-tag delivery and durable retry decisions. Existing lossless ingestion remains unchanged.
- Add native tag properties, loopback certificate profiles and global calendar retention. Keep the native client in its own workspace.
- Consolidate daily Parquet files by type, verify indexed reads and preserve pinned backups and readers during replacement.
- Add interval statistics with explicit gaps, sample quality coverage and exact integer extrema.
- Require local hard links for the daily layout. Preserve an independent pre-change backup before evaluation.

## 1.0.0-rc.1 (unsigned pre-release)

- Credit Dimitrios Zografos, include Apache-2.0 and NOTICE, and add offline About information to both console views. Earlier private assemblies of this candidate have different hashes. Use a fresh lab for this build.

- Freeze the native WAL generation with anchored checkpoint recovery, catalogue 7, immutable Parquet schema 2 and online backup manifest 3.
- Use HTTP v2 with mutual TLS, immutable process originals, occurrence imports, guarded corrections and independent ORIGINAL and LATEST views.
- Include the offline history and administration consoles, per-certificate permissions, backup capture and maintenance diagnostics.
- Remove the obsolete preview SCM name. Use RustyHistorian on Windows and rustyhistorian.service on Linux.
- Introduce staged release workloads, target-specific dependency inventories and unsigned package builds.

**Upgrade warning.** Preserve the old executable, credentials and a verified independent recovery copy. Stop and unregister obsolete service names before cutover. Incompatible preview stores and backups are rejected. There is no automatic conversion. Never run two versions on one store or initialize over an existing directory. Validate on a separate restored copy before switching clients. Rollback uses the prior executable with its matching copy and reconciliation of any writes since the cut.

No stable release yet. See the release checklist for the outstanding gates.
