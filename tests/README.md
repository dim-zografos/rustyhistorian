# Integration tests


The [workspace integration tests](../crates/rustyhistorian/tests) cover the normal engine, foreground protocol and HTTPS entry points. Keep crate-local tests next to their code. Use synthetic data with explicit units, UTC instants, source time zones where relevant, and quality flags. Use isolated temporary state for recovery cases and assert the acknowledgements and data visible after reopen.

Run `bash tests/systemd-lab.sh <native-linux-executable>` in an isolated Ubuntu session with a running systemd user manager, OpenSSL, curl and Python 3. This starts one transient unit with synthetic data, observes a durable HTTPS receipt, terminates the service process and verifies restart, replay, history and clean stop. The script prints the location of the synthetic result files. It removes its temporary signing and client keys on exit.

Run `pwsh -File tests/windows-scm-lab.ps1 -Binary <native-windows-executable> -OpenSsl <openssl.exe>` in an elevated PowerShell 7.5+ session on an isolated Windows host with the pinned Node runtime. The script requires the RustyHistorian service name to be available. It registers a synthetic instance as LocalService, verifies automatic startup configuration, stops only its verified service process, and tests SCM restart, HTTPS history, exact receipt replay and orderly stop. It removes its registration and generated private keys. It leaves the local outcome and synthetic state in its printed evidence directory. [Microsoft SCM commands](https://learn.microsoft.com/en-us/windows/win32/services/configuring-a-service-using-sc) · [LocalService account](https://learn.microsoft.com/en-us/windows/desktop/services/localservice-account)

Both service fixtures and the Linux disk-full lab require the native WAL. Always use separate generated roots.

Run the installed system unit and controlled reboot cases separately on the native target matrix. A WSL2 user-unit pass is development evidence. Use the same synthetic receipt and history checks on each qualified target.

Run `sudo bash tests/linux-enospc-lab.sh <native-linux-executable> native full` on an isolated Linux test host where a private mount namespace can be created. The lab fills a dedicated 16 MiB tmpfs to ENOSPC, checks archive, retention and journal error reporting, frees its synthetic filler, then verifies reclaim, archive recovery and durable replay. For native stores it also checks that a failed append blocks further writes until recovery, and that replay discards an incomplete unacknowledged frame. Reproduce storage faults separately on the production filesystem and hardware.

Use `bash tests/linux-enospc-lab.sh <Linux-executable> native smoke` without privileges to validate the fixture, retention, archive and replay only. This mode skips mounting and filling, and prints null fault results. No smoke result qualifies an actual disk-full test.

### Native backup exchange

Run these commands on the producing and receiving host respectively with Node 26 and an unused package and store path. Transfer only the synthetic package directory between them. Preserve the expected record alongside the backup. Repeat in the reverse direction with new paths.

```text
node tests/native-backup-exchange.mjs produce <producer-executable> <package> <new-origin>
node tests/native-backup-exchange.mjs verify <receiver-executable> <copied-package> <new-restore>
```

Generate a fresh fixture with both endpoints implementing ADR 0033. The exchange checks the 160-byte witness with one reclaimed anchor at sequence 3 and a live mark at 4. Verify checksums and require the complete witness digest to match on the new host before and after retries. Preserve older packages with their producing revision.

The check compares restore information, tag metadata, rejection of a batch crossing retention, retained retries, a bad-quality late null, an archived unsigned maximum, a range correction, its expected sequence, both history versions and binary64 negative zero, the smallest positive subnormal and the successor of one. Compare the exact binary64 bit strings to avoid JSON normalizing negative zero. Older experimental formats must fail explicitly. Verify each direction between releases and on both operating systems. The live service configuration and credentials remain outside that package.


## Native platform acceptance

| Suite | Required evidence |
| --- | --- |
| Deployment and service | On all four supported OS versions, verify native installation, automatic start after a host reboot in an approved test environment, operation with the web client closed, graceful stop, automatic restart after process failure, and retention of configuration and historical storage across upgrade. |
| Storage and data | On native Windows and Ubuntu, validate file replacement and locking, acknowledgement and disk flushing, recovery following abrupt termination, and reopen of historical data after disk-full and truncated-write faults. Use isolated limited-size volumes to exercise disk-full behavior. |
| Compatibility | Verify upgrades and reopen or export and import native-produced fixtures in both directions. Check timestamp precision, event ordering, quality flags, checksums, and query results against the same expectations. |
| Performance | Collect ingest, read, and recovery measurements on both native platforms. Capture filesystem, build profile, durability settings, machine, and resource metrics. |

Record the exact OS version, filesystem and mount or volume settings, fault mechanism, recovery observations, and limits of each result. Keep short native checks in pull request CI and schedule longer fault and performance runs when targets and suitable runners exist.

### Checking service fixtures without installation

Run `node tests/service-fixture-smoke.mjs <executable> <openssl>` to exercise the SCM client using two disposable loopback foreground processes and private synthetic credentials. It checks active backend, operator counters, receipt replay, exact Raw history and a final foreground reopen. It does not register a service, change account permissions or qualify SCM.

The SCM and transient systemd fixtures retain `write-status.json` and `verify-status.json`. Check the expected journal on initial start, restart and final stopped-store reopen. Require one live row, one new observation before process exit and one replay after restart. A separate operator certificate reads diagnostics. The collector and reader retain their existing permissions. Do not retain generated private keys or publish host-specific diagnostic artifacts.

## Incomplete synthetic RC runs

For an already stopped, interrupted 32,000/s RC hour lab only, use `node tests/interrupted-release.mjs <matching-executable> <mixed-lab-name>`. Never target a running lab or customer data. Require the exact 1,000-tag seed-1701 fixture, 8,192 initial samples, 1,024 attempts per live batch, 15 s horizon, a complete online backup and absent final client trace and results. The script hashes inputs, replays a cloned store and restores a separate backup under the configured lab root with a capacity preflight. It compares all surviving original VTQ to generated events, queries the latest view after another reopen, tests retained retransmission and verifies unchanged source digests. Only its new private recovery workspace is disposed. A report marked qualification false cannot replace the independent client receipt trace. For successful runs use the [full release verification](../benchmarks/release-candidate.md).

## Historical file budget

Run `node tests/global-retention.mjs <trusted-native-binary> [openssl]` with 1 GiB free above the 8 GiB reserve. A disposable loopback service applies ten years and one month to two tags, makes an online backup and reopens a restored copy with automatic expiry disabled. It checks the persisted fence and exact replay receipts.

With Node 26 and OpenSSL run `node tests/history-file-limit.mjs <trusted-native-binary> [openssl]` in the checkout. Allow 1 GiB above the 8 GiB reserve. A disposable fixture writes 513 fragments, checks a complete local read, reopens over loopback mTLS and verifies every exact position, event time, value and quality across two Raw pages. The Rust integration test separately places a sample on each of 513 UTC dates and checks late publication between pages.

## Client certificate rotation

Run `node tests/tls-rotation.mjs <trusted-native-binary> [openssl]` in the same isolated environment. A private loopback fixture issues two valid leaves and a deliberately expired leaf with the same key and issuing CA. Before and after a cold configuration change, check the current client, a valid unpinned fingerprint, the explicitly pinned expired client and an absent certificate. Require a second successful request after denials. No system time, machine trust, installed identity, production traffic or operating system service changes are needed.
