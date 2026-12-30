# Changelog

## 1.0.0-rc.1 (unsigned pre-release)

- Credit Dimitrios Zografos, include Apache-2.0 and NOTICE, and add offline About information to both console views. Earlier private assemblies of this candidate have different hashes. Use a fresh lab for this build.

- Freeze the native WAL generation with anchored checkpoint recovery, catalogue 7, immutable Parquet schema 2 and online backup manifest 3.
- Use HTTP v2 with mutual TLS, immutable process originals, occurrence imports, guarded corrections and independent ORIGINAL and LATEST views.
- Include the offline history and administration consoles, per-certificate permissions, backup capture and maintenance diagnostics.
- Remove the obsolete preview SCM name. Use RustyHistorian on Windows and rustyhistorian.service on Linux.
- Introduce staged release workloads, target-specific dependency inventories and unsigned package builds.

**Upgrade warning.** Preserve the old executable, credentials and a verified independent recovery copy. Stop and unregister obsolete service names before cutover. Incompatible preview stores and backups are rejected. There is no automatic conversion. Never run two versions on one store or initialize over an existing directory. Validate on a separate restored copy before switching clients. Rollback uses the prior executable with its matching copy and reconciliation of any writes since the cut.

No stable release yet. See the release checklist for the outstanding gates.
