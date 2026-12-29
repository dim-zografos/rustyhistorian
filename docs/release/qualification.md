# Qualification status

RustyHistorian 1.0.0-rc.1 is an engineering candidate for isolated evaluation. It has no production qualification or public binary release.

The [Windows benchmark record](../../benchmarks/release-candidate.md) identifies every measured executable by its hash. The benchmark is a foreground process with a local synthetic client. The [release draft](draft.md) describes the planned inventory. An artifact from a new build needs its own verification.

| Target | Current evidence | Remaining work |
|---|---|---|
| Windows 11 x64 | Foreground workload, offline restore, synthetic HTTPS and extracted candidate payloads | Installed SCM lifecycle, ACLs, update, rollback and removal |
| Windows Server 2022 and 2025 x64 | Automated native build and test workflow defined | Verify both installed environments independently |
| Ubuntu 24.04 x64 | systemd unit, package scripts and CI tests defined | Native package installation, lifecycle, service isolation, rollback and removal |
| All targets | Automated error and recovery tests | Exchange backups in both directions, physical failure tests, independent security and redistribution review |

See the [release gates](checklist.md) and the [installation guide](INSTALL.md). Never use a production host to exercise destructive failure scenarios.
