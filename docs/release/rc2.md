# RustyHistorian 1.0.0-rc.2

[Download the unsigned pre-release](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.2) · 2 January 2027 · Dimitrios Zografos

[Tagged source](https://github.com/dim-zografos/rustyhistorian/tree/v1.0.0-rc.2) · [Package verification](installed-rc2.md#tagged-packages). Keep the service on an isolated x86-64 lab system with synthetic data.

## Changes since RC1

- Install the service and native Administration application together. Use the Windows wizard or the Ubuntu first-run command to provision a local operator profile.
- Configure a revisioned recording rule in native tag properties. Opt in through the [live API](../design/api-v2.md#live-recording). Batch ingestion and historical repairs keep their existing semantics.
- Retrieve numeric intervals with good-value extrema, exact sample counts by quality class and explicit gaps. Compare ORIGINAL and LATEST on the same retained history.
- Consolidate checkpoints into [daily Parquet generations](../adr/0042-daily-archive.md). Allow local hard links. Monitor temporary storage, wait for consolidation to finish and use an online backup for transfer.
- Set one global retention period in seconds, UTC calendar months or years. Exceeding available recording space refuses new writes without acknowledgement. Preserve unresolved deliveries in the collector.

## Candidate inventory

The server build targets Windows 11, Windows Server 2022 and 2025, and Ubuntu 24.04 LTS. The table lists the files built from the protected tag. See [release status](../STATUS.md) for outstanding qualification. The native [administration client](../../desktop/README.md) has its own lockfile and target checks. Both application binaries and their combined notices and SBOM are included in the new package pipeline. Follow the [installed evaluation guide](INSTALL.md) and [setup decision](../adr/0043-local-setup.md).

| Asset | Windows x86-64 | Ubuntu x86-64 |
|---|---|---|
| Installer | `rustyhistorian-1.0.0-rc.2-windows-x86_64.msi` | `rustyhistorian_1.0.0-rc.2_amd64.deb` |
| Portable | `rustyhistorian-1.0.0-rc.2-windows-x86_64.zip` | `rustyhistorian-1.0.0-rc.2-linux-x86_64.tar.gz` |
| Checksums | `rustyhistorian-1.0.0-rc.2-windows-x86_64-SHA256SUMS` | `rustyhistorian-1.0.0-rc.2-linux-x86_64-SHA256SUMS` |
| Inventory | `rustyhistorian-1.0.0-rc.2-windows-x86_64-sbom.cdx.json` | `rustyhistorian-1.0.0-rc.2-linux-x86_64-sbom.cdx.json` |
| Provenance record | `rustyhistorian-1.0.0-rc.2-windows-x86_64-build.json` | `rustyhistorian-1.0.0-rc.2-linux-x86_64-build.json` |

## Hosted installation results

The [tagged installation checks](installed-rc2.md#tagged-packages) verified Windows Server 2022 and 2025, Ubuntu 24.04, a 10-signal HTTPS workload and cross-platform recovery. Each service reconciled 320 retained observations after restart and restore. Clean Windows 11 without development tools, alternate-user UAC, actual reboot and physical fault testing remain open. No external attestation was issued.

## Private Windows build

The local Windows x86-64 **server** bundle at `dist/review-windows-854da53/` was built from `854da537fc4e96887490366cbe98645a43caec13`. The expanded payloads were checked locally, with no service installation. The four checksums cover the MSI, ZIP, CycloneDX inventory and private build record. This local build is unsigned. It has no published tag or external attestation.

| File | Local SHA-256 |
|---|---|
| Server executable | `7866b1b0c613e3aecea0e08d4913788ed9319d9f3b3ebb96b539766e5406770b` |
| Windows MSI | `2a36c3952e964822b9f78016429194b8f981c8c015e2f8f8c1f4e65aff305cb9` |
| Windows ZIP | `ab1263e077d1dc063eb03593bf4d33089aeb4504e1bcf80a2c0be0d08d820924` |

The [delivery screens and restoration fixtures](daily-validation.md#revised-expiry-scheduling-on-windows) cover the executable above. The short high-rate run exceeded the expiry growth criterion. Both later unfiltered Windows foreground runs passed with independent recovery verification. See the [30 minutes](daily-validation.md#audited-30-minutes-on-the-revised-windows-executable) and [60 minutes](daily-validation.md#audited-hour-on-the-revised-windows-executable) for methods, host and limits. Keep this bundle private.

## Verification, rollback and limitations

Follow the [installation and verification guide](INSTALL.md). Require a trusted checksum source. No Windows Authenticode signature is available. Use mutually authenticated TLS with source-specific collector access and separate read and tag administrator roles. Review the [security policy](../../SECURITY.md) before sharing any diagnostic information.

The [RC1 measurements](../../benchmarks/release-candidate.md) belong to earlier binaries. Do not assign their throughput, latency, service evidence or qualification status to this build. The [release checklist](checklist.md) still applies.

Stop or spool writers. Keep the original binary, configuration and a verified pre-change backup. Rehearse on a fresh restore. Do not install two candidates into the same program directory. New live cursors and larger consolidated generations require the new runtime for further maintenance. Roll back using the matching earlier backup and reconcile subsequent source deliveries before resuming collection.

## Foreground upgrade rehearsal

On 31 December 2026 the Windows x64 check used Node 26.15.1, the extracted RC1 release executable (SHA-256 `faf6d34844cef70e162f2d427ceb7252ee85d4c96e7979158251343b72dd038b`) and the local RC2 ZIP executable above. Verify the trusted package and binary hashes first. Run the following in a fresh lab with at least 9 GiB free.

```sh
node tests/candidate-upgrade.mjs PATH_TO_RC1 PATH_TO_RC2 PRIVATE_LAB_PARENT
```

The [fixture](../../tests/candidate-upgrade.mjs) creates a disposable store and pre-change backup under the lab parent. RC2 restored the RC1 backup and reconciled original values, revisions, metadata, quality, the retention fence, float bits and a live WAL suffix. A new synthetic steam flow tag exercised the [recording example](../desktop-preview.md#choose-when-to-record) plus one filtered delivery. Three samples were stored and three filtered. The recording policy, last filtered decision, prior corrections and exact retries survived restart and a fresh RC2 backup and restore.

For rollback the fixture restored the untouched pre-change backup with RC1 in a different directory. It recreated the tag and replayed the three selected originals from a separate synthetic log. It verified the resulting history on reopen. A real operator must preserve reviewed tag changes and a source record of subsequent accepted measurements, or keep writers stopped until deciding whether to roll back. RC1 cannot reconstruct RC2 filtering decisions. Never open an upgraded store with an older runtime. This exercise covers the foreground data path. See the [installed results](installed-rc2.md#tagged-packages) for MSI upgrade, DEB reinstall and service coverage. A real reboot remains unverified.
