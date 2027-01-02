# RustyHistorian 1.0.0-rc.2 • install and operate

Unsigned engineering candidate by Dimitrios Zografos. First-party license Apache-2.0. Use isolated x86-64 hosts. Windows 11, Windows Server 2022 and 2025, and Ubuntu 24.04 LTS are targets. Hosted service tests passed on Windows Server 2022 and 2025 and Ubuntu 24.04. A clean Windows 11 installation, alternate-user elevation, actual reboot and production qualification remain open. Keep recovery copies. Never connect this candidate to a live plant.

## Before installation

1. Obtain the platform checksum list over an authenticated channel. With all four Ubuntu downloads present run `sha256sum --strict -c rustyhistorian-1.0.0-rc.2-linux-x86_64-SHA256SUMS`. On Windows compare `Get-FileHash -Algorithm SHA256 <file>` with its entry in `rustyhistorian-1.0.0-rc.2-windows-x86_64-SHA256SUMS`. The expanded local assembly has a different manifest named SHA256SUMS. A local checksum alone cannot establish authenticity.
2. Reserve a local, access-controlled volume for the live store and a separate protected location for backups. Budget for WAL, the largest compaction overlap, temporary catalogue files and recovery copies. Keep time synchronized. Production sizing requires a measured workload. Use a local filesystem capable of hard links across the entire state root. Avoid network filesystems and synchronized folders. The administration application and service are separate processes. Stop writers and verify an independent backup before an upgrade. Never run two preview versions against one store.

## Windows

1. On a fresh Windows x64 evaluation host, verify the MSI checksum. Install the Microsoft Visual C++ x64 Redistributable and enable .NET Framework 4.8 if requested. Administration requires an interactive desktop, DirectComposition and a compatible Direct3D 12 device. The service runs independently.
2. Open the MSI from the account that will operate Administration. Review the unsigned publisher warning and the Apache-2.0 information. Choose a new direct subfolder of Program Files. Keep the default data path or choose a fresh local NTFS path like `D:\RustyHistorian\data`. Allow at least 9 GiB free on each volume. Keep the separate runtime reserve and size the store for the workload.
3. Check the user SID, loopback port (default 8086) and optional desktop shortcut before approving UAC. Setup initializes the store, generates credentials and starts the automatic RustyHistorian service under Local Service. Recovery requests restart after 5 seconds, 30 seconds and 5 minutes. Setup probes mutual TLS and the native writer.
4. Launch **RustyHistorian Administration** from Finish or the Start menu. Check the service and writer indicators. Closing the window leaves the service running.

For unattended deployment from the intended user account, use `msiexec.exe /i rustyhistorian-1.0.0-rc.2-windows-x86_64.msi /qn /norestart`. Set `RHOWNER` to the approved account SID when deploying as SYSTEM. Optional properties are `INSTALLDIR`, `DATADIR`, `RHPORT` and `DESKTOP=1`. Existing registered stores retain the original owner, port, credentials and data location. Inspect `LastFailure` under `HKLM\SOFTWARE\RustyHistorian\Setup` and the Windows Installer and SCM events after a failure. Never delete or initialize over a partially populated directory.

The MSI keeps configuration, access, integration, logs and backups under `%ProgramData%\RustyHistorian`. The shortcut uses the protected `access\admin.json` profile. Only administrators may delegate the collector key. Service access to working files uses its service SID. Setup creates no firewall rules or system trust entries.

If the window does not open, check the installed profile from PowerShell as the intended operator. The probe verifies the certificate, service and native writer without using a graphics device. A successful probe with no window points to a separate launch or display problem. Check the interactive session and display driver before changing credentials.

```powershell
$admin = Join-Path $env:ProgramFiles 'RustyHistorian\rustyhistorian-admin.exe'
$profilePath = Join-Path $env:ProgramData 'RustyHistorian\access\admin.json'
$probe = Start-Process $admin -ArgumentList ('--probe "' + $profilePath + '"') -Wait -PassThru -WindowStyle Hidden
if ($probe.ExitCode -ne 0) { throw 'Check operator permissions, credentials and service readiness.' }
```

For a custom installation, set `$admin` to the installed application path.

The ZIP is for manual deployments. Extract to a protected directory and use the manual provisioning section. Use Service.ps1 only for this model with PowerShell 7.5+, explicit data and configuration paths and reviewed service SID permissions. Never register a second service over the managed MSI.

## Ubuntu

On a fresh Ubuntu 24.04 x86-64 host with systemd, install the DEB with its recommended desktop libraries and choose the intended local login. Run these commands from that user's graphical session. For disconnected installations, stage the DEB and its Ubuntu dependencies in a trusted local package source first.

```sh
sudo apt install --install-recommends ./rustyhistorian_1.0.0-rc.2_amd64.deb
sudo rustyhistorian-setup "$(id -un)"
systemctl status rustyhistorian
```

Open RustyHistorian Administration in the application menu. On headless systems use the HTTPS interface. The setup command requires fresh directories, provisions certificates and enables the unit. It checks the authenticated profile as the selected user. The service uses private state in /var/lib/rustyhistorian, configuration in /etc/rustyhistorian and backups in /var/backups/rustyhistorian. Access and integration credentials live under /etc/rustyhistorian-local. Inspect `journalctl -u rustyhistorian` before retrying a failed start. Never rerun initialization on a populated node.

The portable tarball supports foreground use with a dedicated non-root account. Provide the configuration and access controls manually. Use the DEB for the native unit, desktop launcher and first-run helper. For a graphical client, provide the libraries listed by `dpkg-deb -f rustyhistorian_1.0.0-rc.2_amd64.deb Recommends`. X11 requires libxkbcommon-x11-0 in addition to libxkbcommon0. A headless profile probe does not load these libraries.

## First measurement

1. Fresh setup registers source 1 at epoch 1 with unlimited retention. In Tags create float tag 8 on source 1 named Pump.Pressure with engineering unit bar. Leave recording at All. Check the policy and source in tag properties.
2. Assign the dedicated collector to one trusted local application. Move only integration/ca.pem, collector.pem and collector.key to that application's private credential directory through an administrator-controlled channel. Restrict key access to its identity. Never give it the Administration profile. Keep the server binding on loopback.
3. Configure its HTTPS client for TLS 1.3, server verification via ca.pem and mutual authentication using the collector pair. POST the included original.json unchanged to `https://127.0.0.1:8086/v2/ingest` as application/json. Expect one receipt. A retry of that exact payload returns the same position with replayed true. See the bundled api-v2.md for wire types and failure handling. An optional developer example uses Node 26. From the package folder, run `node send.mjs --send-example COLLECTOR_DIRECTORY 8086` with the protected collector directory. The standard installation and desktop console require no Node runtime.
4. In sample inspection compare ORIGINAL and LATEST for tag 8 from 2025-01-01 00:00 UTC through 00:01. Both contain 5.2 bar with source status 192. The initial local reader covers IDs 1 through 4096. Use explicit reviewed scopes for additional tags.
5. In Backups request a new name such as first-check. Record the returned commit. Copy the completed package to a protected independent volume with the matching configuration and recovery instructions.

Setup creates separate operator, tag administrator, reader, backup and collector identities with one-year leaf lifetimes. No historical editor is enabled. The installation CA private key is discarded. Plan a controlled replacement with an offline CA well before expiration. For an additional collector, authorize a new clientAuth certificate fingerprint and source in the protected configuration, with the corresponding CA in client_ca. Register new source IDs through the exclusive local command interface. Validate, restart and verify both permitted and denied calls. Do not copy the existing collector identity to additional clients.

## Manual configuration

For portable installations, issue the server certificate with an IP subject alternative name and serverAuth usage. Keep the CA signing key offline. Use separate clientAuth leaves and hash each DER leaf with SHA-256. Place the 64 lowercase hex characters in server.example.json in place of its placeholder. Review all roles and scopes, save as server.json and protect the private keys. Relative paths resolve from the configuration file. A remote listener requires explicit allow_non_loopback, a matching certificate and network controls.
## Provision a new store

Substitute real local paths. Never initialize over existing state. Run `rustyhistorian check-config CONFIG`, `rustyhistorian init STATE` and `rustyhistorian run STATE` with exclusive access. Enter each local JSON request on its own line. Require ready and successful replies. Close standard input to exit before service startup.

```json
{"op":"register_source","source":1,"epoch":1}
{"op":"create_tag","tag":{"id":8,"source":1,"kind":"float"},"metadata":{"name":"Line 8 discharge pressure","engineering_unit":"bar"}}
{"op":"measurement_backend"}
```

Expect native. For later tag changes use a tag_admin client. Authenticate a registered client to GET /v2/health and expect ready. Verify the first measurement and both versions using api-v2.md. The host command interface is trusted local access. Do not export it over the network.

## Certificate replacement

1. Monitor the expiry of server, client and issuing certificates in UTC. Check validity, SAN, usage and issuer before deployment. Have a second administrator review the client fingerprint, source or tag scope and intended role. Never share a leaf between roles.
2. Stage protected replacement files and the new configuration. Validate with `check-config` using the provisioned account. Check the server name and chain independently with a validating client. A successful configuration parse alone cannot prove peer trust or host identity.
3. For planned rotation, pause collectors into their durable outboxes, stop the service and deploy the reviewed trust set. Restart and exercise each affected role. For a compromised leaf, remove its fingerprint immediately and terminate existing sessions with a controlled service stop. Never roll back to compromised keys.
4. Verify the retired identity no longer receives application data. Reconcile pending batches and monitor errors, then resume delivery. Securely retain the incident evidence. Use the organization's approved key revocation and disposal procedure.

## Administration and recovery

- Use separate certificate identities for operator, tag_admin and backup at /admin. A reader uses /history. Select client identities in isolated browser profiles. The browser must trust the server chain. Remove compromised fingerprints and rotate credentials by validating a replacement file, stopping the service, replacing credentials and restarting. Test denied access with the previous leaf.
- The operator view shows uptime, jobs, journal and archive sizes, counters, expiry and maintenance errors. Check unarchived rows and pending expiration over time. Sustained growth, timeouts, an unavailable writer or a recovery flag require stopping admission and checking free space, clock, service events and the storage volume. The outage procedure preserves the state and queues. Do not truncate files or remove an incomplete marker.
- Configuration inputs are capped at 256 KiB. Archive interval and query timeout accept 25–60000 ms. Group window is 0–10 ms, default 0. Review drafted changes offline. After backup and review of the deletion policy set at most one positive global period in `retention_seconds`, `retention_months` or `retention_years`. Calendar periods use UTC and clamp to the last valid date. Omit all three to disable expiry. The cutoff advances against server time and excludes older event times even on retry. Removing the setting cannot revive expired history. Automatic compaction may temporarily require both old and new segments.
- Configure an existing private backup_directory and a separate backup permission. Capture a named online backup from /admin or the API. Preserve the package and client position at the returned commit. Alternatively stop and run `rustyhistorian backup STATE NEW_PACKAGE`. Protect configuration, keys and collector outboxes separately. Store copies away from the source volume. Monitor space independently.
- Restore offline with `rustyhistorian restore PACKAGE NEW_STATE` to an absent, protected path. Reapply ACLs. Verify the returned counts, metadata, ORIGINAL and LATEST, quality, expiry cutoff and a known retry via an isolated service. Account for all later writes from client evidence before reconnecting. Never overwrite the source during a restore.
- Before upgrade, verify a recovery copy and stop acquisition. MSI replaces the RC1 program payload. Unmanaged services and existing unmanaged data require a separate migration rehearsal. Preserve the old binary, configuration and credentials, stop and deregister the old service with its exact paths and verify the RC1 backup with RC2 in a separate location. Never point a fresh installation at existing unmanaged data. Use the manual package to operate a restored, separately managed installation. Roll back with the original RC1 backup and reconcile subsequent deliveries.
- On Ubuntu upgrade the package with apt. Previously enabled units restart after validation. Inspect ownership and confirm the writer before resuming.
- Remove managed packages with Installed Apps or `sudo apt remove rustyhistorian`. State, keys, configuration and backups remain. Protect them until explicitly retired. Never delete data to repair installation metadata.
