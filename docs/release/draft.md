# RustyHistorian 1.0.0-rc.1

**Unsigned pre-release for isolated evaluation.** Created by Dimitrios Zografos. First-party license Apache-2.0. Use synthetic data. Production qualification is incomplete.

## Highlights

- Collect typed industrial readings over HTTPS v2 with mutual TLS. Retain source time, reception time and quality. Reconcile uncertain delivery with original retries.
- Compare ORIGINAL and LATEST at a single commit, including late data, explicit imports and point or range corrections.
- Monitor the native WAL, archives and ingestion in the offline console. Capture a live backup and verify recovery in a separate store.
- This assembly includes personal creator attribution, offline About information, example clients, a configuration template, the [OpenAPI document](../openapi.json), license texts and a target-specific software inventory.

## Installation and status

Use the [quick start](../../README.md#quick-start) for a disposable source example. For a release package follow the [Windows instructions](INSTALL.md#windows) or [Ubuntu instructions](INSTALL.md#ubuntu). Provision service identities and credentials separately. Windows requires the supported x64 Visual C++ runtime. A browser can be closed while the historian runs.

Windows 11 x64 foreground tests passed. Windows Server 2022 and 2025 passed the installed MSI and SCM rehearsal. Ubuntu 24.04.5 passed the portable package and systemd rehearsal. Synthetic backup exchange passed in both directions on CI development builds. The [qualification report](qualification.md) covers the earlier rehearsal. See the GitHub release for tagged MSI and DEB checks. Remaining work includes Windows 11 service installation, boot, upgrade, rollback, security and physical failure checks.

## Download inventory

The [GitHub release](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.1) groups five downloads per target. The two source archives GitHub generates automatically contain no compiled packages.

| Contents | Windows x64 | Ubuntu x64 |
|---|---|---|
| Installer | `rustyhistorian-1.0.0-rc.1-windows-x86_64.msi` | `rustyhistorian_1.0.0-rc.1_amd64.deb` |
| Portable | `rustyhistorian-1.0.0-rc.1-windows-x86_64.zip` | `rustyhistorian-1.0.0-rc.1-linux-x86_64.tar.gz` |
| Download checksums | `rustyhistorian-1.0.0-rc.1-windows-x86_64-SHA256SUMS` | `rustyhistorian-1.0.0-rc.1-linux-x86_64-SHA256SUMS` |
| CycloneDX SBOM | `rustyhistorian-1.0.0-rc.1-windows-x86_64-sbom.cdx.json` | `rustyhistorian-1.0.0-rc.1-linux-x86_64-sbom.cdx.json` |
| Build metadata | `rustyhistorian-1.0.0-rc.1-windows-x86_64-build.json` | `rustyhistorian-1.0.0-rc.1-linux-x86_64-build.json` |

Both Windows archives contain the same executable. The release is **unsigned**. No GitHub attestation has been issued. Keep Windows security protections enabled. Obtain the checksum list from a separately trusted channel and compare before installation. Verify the selected file on Windows with PowerShell.

```powershell
Get-FileHash -Algorithm SHA256 .\rustyhistorian-1.0.0-rc.1-windows-x86_64.msi
```

On Ubuntu with all four downloads alongside the trusted platform list, use `sha256sum --strict -c rustyhistorian-1.0.0-rc.1-linux-x86_64-SHA256SUMS`. The expanded local assembly has a separate SHA256SUMS covering every component. Neither a hash nor an attestation establishes an Authenticode signature.

## Performance evidence

On Windows 11 x64, the foreground executable with SHA-256 `b5329782522db6d4a6c072f158df9f7ef875c650e2c900db7398d88b1922f1b2` sustained 30,125.00 new durable observations/s for 30 minutes and one hour. The Ryzen 5 5500U reference machine had 12 logical CPUs and 7.35 GiB RAM. The test offered 32,000 positions/s across 1,000 tags with loopback mTLS, 1,024 attempts per batch, 15 s event-time retention, concurrent queries, archive, expiry, compaction and backup. Durable success required recovery and visibility. Intentional duplicates and acknowledgements outside the window do not count toward throughput.

The hour completed 10,133 historical queries. Scheduled acknowledgement p99 was 78.71 ms. The offline replay initially stopped at a free-space guard. A fresh audit of the same trace confirmed 108,458,192 identities including 420,802 retained observations at 8.63 total logical bytes each. The [workload, limitations and evidence](../../benchmarks/release-candidate.md#branded-windows-foreground-qualification) are specific to this executable. The unsigned hosted packages have separate installation evidence.

## Security, limitations and upgrades

Two indirect time libraries carry [maintenance advisories](../dependency-policy.md). Review the locked versions before evaluation. Use role-specific client certificates and protected local volumes. Read the [security policy](../../SECURITY.md) before providing access. Never disclose a live configuration, industrial data or a private key in an issue. This single-node candidate has no failover or physical power-loss qualification. A query exceeding its historical file budget returns a capacity error. A collector must store pending work durably during disconnection.

Use a clean lab for each RC assembly. No in-place update between private assemblies carrying the same version is supported. Preserve the old executable, stop or spool writers and verify an independent backup before cutover. Incompatible stores are rejected. Restore to a new directory, verify both history versions and reconcile later deliveries before reconnecting. See the [recovery procedure](../operations.md#upgrade-and-disaster-recovery) and [changelog](../../CHANGELOG.md).
