# ADR 0043 · Local setup and package qualification

31 December 2026 · Accepted for the RC2 evaluation path. Supersedes the first-run and packaging restrictions in [ADR 0037](0037-release-packages.md). The [durability contract](0003-durable-acknowledgement.md) is unchanged.

## Decision

Ship the same locked administration and server executables in each platform's two distributions. Keep provisioning outside the historian and outside the desktop process. The MSI performs initial configuration. On Ubuntu an administrator selects the local login in one explicit first-run command after DEB installation. The archives remain suitable for manual provisioning. Never provision from a normal service start.

## Identity and trust

Create a unique local issuer and independent server, operator, tag administrator, reader, backup and collector keys. Destroy the issuer signing capability after generation. The collector can write only to source 1. Its credential directory is administrator-only. The initial local operator can use the separate roles in the desktop profile. The reader scope is tag IDs 1–4096. The default profile cannot edit history. Adding an editor or another source requires explicit authorization. Use a protected offline issuer for planned replacement. Account retirement requires key revocation and service restart even if local file permissions are removed.

Keep the listener on loopback. Provision neither a firewall exception nor an operating system trust anchor. The [manual setup procedure](../release/INSTALL.md#manual-configuration) remains available for enterprise identities. A service restart is a deliberate operator action after reviewing changes to trust or retention.

## Windows

Author Windows Installer tables directly and use the system .NET Framework for a small [embedded bootstrap](../../installers/windows/Setup.cs). This avoids a scripting host or development tools at installation. Resolve the [initiating account](https://learn.microsoft.com/en-us/windows/win32/msi/usersid) before elevation and check the requested identity. The [deferred action](https://learn.microsoft.com/en-us/windows/win32/msi/custom-action-in-script-execution-options) validates paths, ownership and prerequisites. Verify both executable hashes before launching with elevated privileges. Use a protected machine profile with read access scoped to the intended user and a separate service SID for storage. Never infer the operator from SYSTEM. The service uses Local Service and automatic recovery.

The installer owns its payload and service registration. Its operational state survives removal. Reuse an existing installation only through registered paths. An unrelated service or an unmanaged data directory blocks automatic adoption. On failure retain diagnostic information and state for recovery. A rollback must stop new registrations or restore the original managed service without erasing keys or measurements. The RC1 payload upgrade and rollback are separate from restoring an RC1 database. Never reopen RC2 history in RC1.

### Launch from Finish

The [Windows rehearsal](../release/installed-rc2.md#installed-graphics-rehearsal) showed that a logged asynchronous action could leave no usable window. Use an immediate [embedded executable action](https://learn.microsoft.com/en-us/windows/win32/msi/custom-action-type-2) from the full UI only. Its single literal argument selects a separate read-only launch path. Check the interactive user against the provisioned SID, resolve the registered Program Files directory and verify both installed hashes before starting Administration with the fixed access profile. Wait for startup only. Never request elevation, impersonate another operator, accept an arbitrary command or start a desktop from the service. Silent setup never invokes this path.

The hosted test checks the actual process, owner, session and profile, closes the window normally and submits measurements afterwards. A direct launch can collect diagnostics but cannot satisfy this check.

## Ubuntu

A dedicated non-login identity owns state. Configuration stays under root control. The desktop user receives only the client profile. The setup command operates on fixed paths, checks the local login and refuses populated state. Limit systemd writes to service state and the designated backup directory. Revalidate an enabled node on package update. Package removal retains credentials and data.

## Evidence required

Owner dispatch on protected main runs the [installed rehearsal](../../tests/installed-candidate.md) with the actual unsigned packages. Release qualification repeats the lifecycle with the exact protected tag and checks cross-platform exchange. Verify package contents, both dependency graphs, authorizations, retry decisions, original and revised history, backup, recovery, upgrade and removal. Hosted service probes cannot verify graphical interaction, alternate UAC credentials, a development-tool-free system or recovery after a real reboot. Keep these distinctions in the release record. Never publish a local assembly or change an existing release tag.
