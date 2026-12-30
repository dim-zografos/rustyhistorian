# RustyHistorian 1.0.0-rc.2 • install and operate

Unsigned engineering candidate by Dimitrios Zografos. First-party license Apache-2.0. Use isolated x86-64 hosts. Windows 11, Windows Server 2022 and 2025, and Ubuntu 24.04 LTS are targets. Installed service, physical durability, security and final executable qualification remain open. Keep recovery copies. Never connect this candidate to a live plant.

## Before installation

1. Obtain the platform checksum list over an authenticated channel. With all four Ubuntu downloads present run `sha256sum --strict -c rustyhistorian-1.0.0-rc.2-linux-x86_64-SHA256SUMS`. On Windows compare `Get-FileHash -Algorithm SHA256 <file>` with its entry in `rustyhistorian-1.0.0-rc.2-windows-x86_64-SHA256SUMS`. The expanded local assembly has a different manifest named SHA256SUMS. A local checksum alone cannot establish authenticity.
2. Reserve a local, access-controlled volume for the live store and a separate protected location for backups. Budget for WAL, the largest compaction overlap, temporary catalogue files and recovery copies. Keep time synchronized. Production sizing requires a measured workload. Use a local filesystem capable of hard links across the entire state root. Avoid network filesystems and synchronized folders. The server package operates independently of the separately built native administration client. Before testing an upgrade, stop writers, verify a backup and uninstall the earlier preview program files. Use a fresh restore. Never run two preview versions against one store.
3. Issue a TLS server leaf with its DNS name or IP in subjectAltName and serverAuth usage. Install the PEM chain leaf first, matching private key and trusted client CA. Issue separate clientAuth leaves. Keep the CA signing key off the server. Calculate each leaf's SHA-256 over DER using `openssl x509 -in collector.pem -noout -fingerprint -sha256`. Remove colons and lowercase the 64 hex digits. Protect all private keys and never commit them.
4. Copy server.example.json into the protected configuration directory as server.json in UTF-8. Keep the template separate from the operational file. Replace both placeholders. Each fingerprint gets exactly one role. Keep clients' private keys on clients. Add only necessary role entries. Relative PEM and backup paths start at the JSON file's directory.

```json
{
  "listen":"127.0.0.1:8086",
  "server_certificate":"server-chain.pem",
  "server_key":"server-key.pem",
  "client_ca":"client-ca.pem",
  "archive_interval_ms":2500,
  "ingest_group_window_ms":2,
  "query_timeout_ms":8000,
  "clients":[
    {"certificate_sha256":"<collector DER hash>","permission":{"role":"collector","source":"1"}},
    {"certificate_sha256":"<reader DER hash>","permission":{"role":"reader","tags":["8"]}}
  ]
}
```

TLS 1.3 and client certificates are mandatory. The listener defaults to loopback. Non-loopback requires the explicit `allow_non_loopback` flag, a matching certificate and network allowlist. No installer opens a firewall port. Do not configure production listeners with port zero.

## Windows

Use 64-bit PowerShell 7.5+ as an administrator on the test host. Use a protected, empty Program Files location. The reviewed x64 MSVC executable imports VCRUNTIME140.dll and the Universal CRT. Verify the supported Microsoft x64 Visual C++ runtime is installed before starting. Use the organization's approved runtime package. The MSI installs payload only. The ZIP is a portable alternative. Extract it under an administrator-owned directory with no user write access. Verify content before running privileged scripts. Keep the entire folder together.

```powershell
$msi = (Resolve-Path .\rustyhistorian-1.0.0-rc.2-windows-x86_64.msi).Path
$job = Start-Process msiexec.exe -ArgumentList "/i `"$msi`" /qn /norestart" -Wait -PassThru
if ($job.ExitCode -ne 0) { throw "MSI result $($job.ExitCode)" }
$bin = "$env:ProgramFiles\RustyHistorian"
$root = "$env:ProgramData\RustyHistorian"
New-Item -ItemType Directory -Path $root -ErrorAction Stop
icacls.exe $root /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F'
if ($LASTEXITCODE) { throw 'ACL setup failed' }
New-Item -ItemType Directory -Path "$root\config","$root\data","$root\logs","$root\backups" -ErrorAction Stop
```

Override `INSTALLDIR` on the MSI command line if required. Only create a **fresh** root this way. Reject pre-existing directories or reparse points. Inspect ACLs including the owner and parent before adding secrets. Put server.json and PEM files in config. For a new store only, run the common provisioning steps below with `$bin\rustyhistorian.exe` and `$root\data`. Register from the protected directory, optionally supplying absolute `-Config` and `-DataDirectory` paths. Use `-Startup Demand` for preflight until verified.

```powershell
& "$bin\Service.ps1" -Action Register -Startup Demand
icacls.exe $root /grant:r 'NT SERVICE\RustyHistorian:RX'
if ($LASTEXITCODE) { throw 'Root permission failed' }
icacls.exe "$root\config" /grant:r 'NT SERVICE\RustyHistorian:(OI)(CI)RX'
if ($LASTEXITCODE) { throw 'Config permission failed' }
foreach ($folder in 'data','backups','logs') {
    icacls.exe "$root\$folder" /grant:r 'NT SERVICE\RustyHistorian:(OI)(CI)M'
    if ($LASTEXITCODE) { throw 'Service permission failed' }
}
Start-Service RustyHistorian
Get-Service RustyHistorian
```

The service runs as LocalService with its service SID. Confirm effective permissions on inherited files, private key, binary and any custom locations. Check mTLS readiness, queries, storage and backup. Then use `Set-Service RustyHistorian -StartupType Automatic`. Verify with `sc.exe qc RustyHistorian` and `sc.exe qfailure RustyHistorian`. Restart delays after a crash are 5 s, 30 s and 5 min. Use `Stop-Service RustyHistorian` for a controlled stop. Inspect SCM events in the System log and operator diagnostics. The logs directory is for protected diagnostic exports. No rotating Windows application log is promised.

## Ubuntu

On the target use `sudo apt install ./rustyhistorian_1.0.0-rc.2_amd64.deb` with approved dependency sources. The package provisions the system identity and installs the unit without starting a listener. Reserve the account name and ensure no conflicting account exists. Keep configuration in /etc/rustyhistorian owned by root:rustyhistorian with directory mode 0750 and files 0640. State uses /var/lib/rustyhistorian with mode 0700 owned by rustyhistorian. Use a local ext4 or XFS test volume. Validate the actual mount and flush guarantees separately.

For the portable build verify and unpack the tarball to an empty staging directory. Run the contained executable in the foreground with a dedicated non-root account. For system integration prefer the package. A manual installation must provide the same account, file ownership, /usr/bin/rustyhistorian, unit, directories and daemon-reload.

Run initial provisioning as the service account. For online backup create a separate private writable directory outside the state tree. The unit uses ProtectSystem=strict. Allow that specific directory with a systemctl edit drop-in under [Service] using `ReadWritePaths=/var/backups/rustyhistorian`, then reload. Use an independent volume for survivability.

```sh
sudo -u rustyhistorian /usr/bin/rustyhistorian check-config /etc/rustyhistorian/server.json
sudo systemctl daemon-reload
sudo systemctl start rustyhistorian
systemctl status rustyhistorian
sudo journalctl -u rustyhistorian --since today
# After client verification
sudo systemctl enable rustyhistorian
```

The service notifies readiness, restarts on failure and limits repeated starts. Stop with `sudo systemctl stop rustyhistorian`. Investigate the journal and resolve the fault before resetting a failed unit.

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
- Upgrade only after validating a recovery copy and stopping collectors and service. On Windows run `Service.ps1 -Action Remove` with matching paths, then uninstall the prior MSI with `msiexec.exe /x <prior-msi>`. Install the new package, check configuration, register and verify again. On Ubuntu run apt install on the newer package, recheck configuration and permissions and explicitly start and verify. For rollback stop and use the matching old executable and recovery copy. Do not assume format downgrade.
- For removal deregister Windows first, then uninstall the MSI. For Ubuntu use `sudo apt remove rustyhistorian`. The external data, configuration, backups and secrets remain. Retain the identity and protect those paths until a separately authorized disposal.
