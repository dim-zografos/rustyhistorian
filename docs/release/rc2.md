# RustyHistorian 1.0.0-rc.2 · internal draft

Unsigned evaluation candidate by Dimitrios Zografos. No RC2 tag, public assets or attestations. Keep the service on an isolated x86-64 lab system with synthetic data.

## Changes since RC1

- Configure a revisioned recording rule in native tag properties. Opt in through the [live API](../design/api-v2.md#live-recording). Batch ingestion and historical repairs keep their existing semantics.
- Retrieve numeric intervals with good-value extrema, exact sample counts by quality class and explicit gaps. Compare ORIGINAL and LATEST on the same retained history.
- Consolidate checkpoints into [daily Parquet generations](../adr/0042-daily-archive.md). Allow local hard links. Monitor temporary storage, wait for consolidation to finish and use an online backup for transfer.
- Set one global retention period in seconds, UTC calendar months or years. Exceeding available recording space refuses new writes without acknowledgement. Preserve unresolved deliveries in the collector.

## Candidate inventory

The server build targets Windows 11, Windows Server 2022 and 2025, and Ubuntu 24.04 LTS. The following are planned delivery names. Check [local status](../STATUS.md) for what has actually been built. The native [administration client](../../desktop/README.md) has its own lockfile and target checks. Keep its distribution separate until its packaged graphics dependencies and notices have been reviewed.

| Asset | Windows x86-64 | Ubuntu x86-64 |
|---|---|---|
| Installer | `rustyhistorian-1.0.0-rc.2-windows-x86_64.msi` | `rustyhistorian_1.0.0-rc.2_amd64.deb` |
| Portable | `rustyhistorian-1.0.0-rc.2-windows-x86_64.zip` | `rustyhistorian-1.0.0-rc.2-linux-x86_64.tar.gz` |
| Checksums | `rustyhistorian-1.0.0-rc.2-windows-x86_64-SHA256SUMS` | `rustyhistorian-1.0.0-rc.2-linux-x86_64-SHA256SUMS` |
| Inventory | `rustyhistorian-1.0.0-rc.2-windows-x86_64-sbom.cdx.json` | `rustyhistorian-1.0.0-rc.2-linux-x86_64-sbom.cdx.json` |
| Provenance record | `rustyhistorian-1.0.0-rc.2-windows-x86_64-build.json` | `rustyhistorian-1.0.0-rc.2-linux-x86_64-build.json` |

## Verification, rollback and limitations

Follow the [installation and verification guide](INSTALL.md). Require a trusted checksum source. No Windows Authenticode signature is available. Use mutually authenticated TLS with source-specific collector access and separate read and tag administrator roles. Review the [security policy](../../SECURITY.md) before sharing any diagnostic information.

The [RC1 measurements](../../benchmarks/release-candidate.md) belong to earlier binaries. Do not assign their throughput, latency, service evidence or qualification status to this build. The [release checklist](checklist.md) still applies.

Stop or spool writers. Keep the original binary, configuration and a verified pre-change backup. Rehearse on a fresh restore. Do not install two candidates into the same program directory. New live cursors and larger consolidated generations require the new runtime for further maintenance. Roll back using the matching earlier backup and reconcile subsequent source deliveries before resuming collection.
