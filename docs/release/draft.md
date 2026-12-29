# RustyHistorian 1.0.0-rc.1

**Draft prerelease for isolated evaluation.** Created by Dimitrios Zografos. First-party license Apache-2.0. No public binaries, signed release or production support are available yet.

## Highlights

- Collect typed industrial readings over HTTPS v2 with mutual TLS. Retain source time, reception time and quality. Reconcile uncertain delivery with original retries.
- Compare ORIGINAL and LATEST at a single commit, including late data, explicit imports and point or range corrections.
- Monitor the native WAL, archives and ingestion in the offline console. Capture a live backup and verify recovery in a separate store.
- This assembly includes personal creator attribution, offline About information, example clients, a configuration template, the [OpenAPI document](../openapi.json), license texts and a target-specific software inventory.

## Installation and status

Use the [quick start](../../README.md#quick-start) for a disposable source example. For an approved test package follow the [Windows instructions](INSTALL.md#windows) or [Ubuntu instructions](INSTALL.md#ubuntu). Provision service identities and credentials separately. Windows requires the supported x64 Visual C++ runtime. A browser can be closed while the historian runs.

Windows 11 x64 foreground tests passed. Windows Server 2022 and 2025 passed the installed MSI and SCM rehearsal. Ubuntu 24.04.5 passed the portable package and systemd rehearsal. Synthetic backup exchange passed in both directions on CI development builds. The [qualification report](qualification.md) tracks Windows 11 service installation, DEB, boot, upgrade, rollback, security and physical failure checks.

## Download inventory

These are the intended names for an approved review set. No public release URL exists. The hosted rehearsal generated the Windows packages and the Linux tarball, with separate internal manifests, SBOMs and build metadata. The Ubuntu DEB and final download sets remain pending.

| Contents | Windows x64 | Ubuntu x64 |
|---|---|---|
| Installer | `rustyhistorian-1.0.0-rc.1-windows-x86_64.msi` | `rustyhistorian_1.0.0-rc.1_amd64.deb` |
| Portable | `rustyhistorian-1.0.0-rc.1-windows-x86_64.zip` | `rustyhistorian-1.0.0-rc.1-linux-x86_64.tar.gz` |
| Download checksums | `rustyhistorian-1.0.0-rc.1-windows-x86_64-SHA256SUMS` | `rustyhistorian-1.0.0-rc.1-linux-x86_64-SHA256SUMS` |
| CycloneDX SBOM | `rustyhistorian-1.0.0-rc.1-windows-x86_64-sbom.cdx.json` | `rustyhistorian-1.0.0-rc.1-linux-x86_64-sbom.cdx.json` |
| Build metadata | `rustyhistorian-1.0.0-rc.1-windows-x86_64-build.json` | `rustyhistorian-1.0.0-rc.1-linux-x86_64-build.json` |

Both Windows archives contain the same executable. This local review set is **unsigned**. No GitHub attestation has been issued. Keep Windows security protections enabled. Obtain the checksum list from a separately trusted channel and compare before installation. Verify the selected file on Windows with PowerShell.

```powershell
Get-FileHash -Algorithm SHA256 .\rustyhistorian-1.0.0-rc.1-windows-x86_64.msi
```

On Ubuntu with all four downloads alongside the trusted platform list, use `sha256sum --strict -c rustyhistorian-1.0.0-rc.1-linux-x86_64-SHA256SUMS`. The expanded local assembly has a separate SHA256SUMS covering every component. Neither a hash nor an attestation establishes an Authenticode signature.

## Performance evidence

The [new branded foreground build](../../benchmarks/release-candidate.md#branded-windows-foreground-qualification) passed the 30-minute audit. Its hourly recovery audit is pending. The complete historical reference below remains tied to its own binary.

An earlier RC executable with SHA-256 `d280afaa8890ccb491828ed166d37a7a14ea3593acac57a85db133693bc88ef6` sustained 30,124.46 new durable observations/s for 30 minutes and 30,124.73/s for an hour. It ran on Windows 11 x64 in the foreground on a Ryzen 5 5500U with 12 logical CPUs and 7.35 GiB RAM. The load used 32,000 offered positions/s across 1,000 tags, loopback mTLS, 1,024 attempts per batch, a 15-second horizon and concurrent queries, archive, expiry, compaction and backup. Durable success required recovery and visibility. Duplicates and late acknowledgements are excluded.

The hour completed 10,125 historical queries. Scheduled acknowledgement p99 was 143.12 ms. Reconciliation accounted for all identities including 404,692 retained observations at 8.80 total logical bytes each after compaction. These [measurements](../../benchmarks/release-candidate.md#remapped-windows-package-qualification) are specific to that workload and executable. The updated console changes the executable digest. The new artifact has separate functional checks.

## Security, limitations and upgrades

Use role-specific client certificates and protected local volumes. Read the [security policy](../../SECURITY.md) before providing access. Never disclose a live configuration, industrial data or a private key in an issue. This single-node candidate has no failover or physical power-loss qualification. A query exceeding its historical file budget returns a capacity error. A collector must store pending work durably during disconnection.

Use a clean lab for each RC assembly. No in-place update between private assemblies carrying the same version is supported. Preserve the old executable, stop or spool writers and verify an independent backup before cutover. Incompatible stores are rejected. Restore to a new directory, verify both history versions and reconcile later deliveries before reconnecting. See the [recovery procedure](../operations.md#upgrade-and-disaster-recovery) and [changelog](../../CHANGELOG.md).
