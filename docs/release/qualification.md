# Qualification status

30 December 2026 · RustyHistorian 1.0.0-rc.1 · Pre-tag rehearsal · **Stable release on hold**

The [native build and test workflow](https://github.com/dim-zografos/rustyhistorian/actions/runs/52618242778) and [installed service rehearsal](https://github.com/dim-zografos/rustyhistorian/actions/runs/52618264963) passed at [983b3fa](https://github.com/dim-zografos/rustyhistorian/commit/983b3fa54c5b7ac283179cff8e1487b7634bc1d6). GitHub-hosted VMs used fresh synthetic data and separate client certificates. The Windows 11 job was skipped. No production service, customer store, machine reboot or physical device failure was involved.

| Native target | Evidence | Still open |
|---|---|---|
| Windows Server 2022 Datacenter 10.0.20348 | MSI install, LocalService through SCM, clean restart, backup and separate restore, uninstall preserving state | Boot recovery, crash, ACL negatives, upgrade, rollback and physical faults |
| Windows Server 2025 Datacenter 10.0.26100 | Same MSI and lifecycle checks | Same remaining checks |
| Ubuntu 24.04.5 LTS, kernel 7.0.0-1020-azure | Portable tar extraction, stock systemd unit with a backup permission drop-in, service account, restart, separate restore and manual removal preserving state | DEB packaging and lifecycle, boot, crash, upgrade, rollback, access review and physical faults |
| Windows 11 x64 | Foreground benchmark, recovery and local fixtures only | Installed MSI and SCM lifecycle in an isolated lab |

The installed clients checked mTLS roles, console responses, tag metadata, values, timestamps, quality, ORIGINAL and LATEST comparison, commit positions and identical retries. Restarts were orderly. The engineering workflow separately restored synthetic backups in both directions between Windows Server 2022 and Ubuntu 24.04 using test builds. This included archived and live observations, corrections, retention and the witness. Repeat the exchange with the final distribution executables. These tests do not establish power-loss safety, installed browser authentication or long-term capacity.

## Rehearsal artifacts only

Rust 1.101.0, x86-64. The workflow verified 21 manifest entries per platform. The SBOM lists 262 Windows and 263 Linux Cargo dependencies. Private installation results apply only to the hashes below.

| File | SHA-256 |
|---|---|
| Windows MSI | `747db532eebb359839f23b63af87c3b7eb35d18d8ab323e1e4bd0a9717e8be46` |
| Windows ZIP | `573ad65684da9bddf180a6af6fb8cc7fb207c14f56d3be93e114cd4837b01893` |
| Windows executable | `f434158e81863052e09843e73f5a841dde195ecd3366763eea1595901247d30c` |
| Linux tar.gz | `2056235aecf1c81d0c959c78d1b7dfb772b076c2a5f74b7bf280031f29aaf406` |
| Linux executable | `d735cda66dcb481c414b646e2c1ba1242921f32d11bb11d1fd981182f9da3ed0` |

The first two Windows assemblies failed the embedded build-path check before distribution. Changing the runner image alone did not resolve it. Keeping Windows Cargo sources under the remapped checkout passed the same strict check. No path exception was added. The Ubuntu portable tests passed on all three runs. This run preceded approval of the DEB Maintainer address.

[Read the complete benchmark report](../../benchmarks/release-candidate.md#branded-windows-foreground-qualification). Both windows passed the independent audits. The first hourly audit stopped at a storage guard after the timed window. The repeat reconciled the same preserved trace against the backup and recovered store, including the compacted copy. No new timed run was performed.

## Promotion decision

The owner authorized an unsigned evaluation release after the tagged package, exchange and installation checks. See the [tagged release](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.1) for the corresponding run and hashes. The figures above identify the earlier rehearsal only. The [measured Windows workload](../../benchmarks/release-candidate.md#branded-windows-foreground-qualification) uses a separate executable. Its results cannot be transferred to the hosted builds. Verify final delivery bytes and the remaining [release gates](checklist.md), including security, rights, redistribution, signing and incident reporting. See the [installation protocol](../../tests/installed-candidate.md) and [release notes](draft.md).
