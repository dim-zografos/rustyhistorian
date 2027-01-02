<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/wordmark-dark.svg">
  <img src="assets/brand/wordmark.svg" alt="RustyHistorian" width="370">
</picture>

**Open-source industrial historian built in Rust.**

[![Candidate 1.0.0-rc.2](assets/badges/version.svg)](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.2)
[![HTTPS API v2 with mutual TLS](assets/badges/api.svg)](docs/design/api-v2.md)
[![Apache-2.0](assets/badges/license.svg)](LICENSE)

[Quick start](#quick-start) &nbsp;·&nbsp; [Downloads](#installation-and-downloads) &nbsp;·&nbsp; [Desktop tour](docs/desktop-preview.md) &nbsp;·&nbsp; [API](docs/design/api-v2.md) &nbsp;·&nbsp; [Documentation](docs/README.md)

</div>

RustyHistorian stores the history of industrial signals on a single Windows or Linux machine. Send it pressure readings, valve states, production counters or machine modes. Later, you can ask **what the instrument reported, when it happened and how the source rated its quality**.

The service runs independently of the administration console. A collector or application can write and query data over HTTPS without a cloud account or a SCADA installation.

> **[Download RustyHistorian 1.0.0-rc.2](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.2)** · Unsigned pre-release for isolated evaluation with synthetic data. Includes the native Administration app for Windows and Ubuntu. [Installation tests and limitations](docs/release/installed-rc2.md#tagged-packages)

[![RustyHistorian desktop preview showing boiler, cooling, feed and reactor tags with types, units and sources](docs/images/desktop-tags.png)](docs/desktop-preview.md)

## What a historian records

A **tag** identifies one signal over time. For a pump discharge pressure tag, a value of 5.2 bar is only part of the record.

| Question | What the historian keeps |
|---|---|
| Did the pressure drop before the pump stopped? | Source timestamps with nanosecond precision and a separate reception time, so late arrivals can be placed in event order. |
| Was the sensor working? | Good, uncertain, bad or unknown quality, plus the original source code when provided. A missing value stays distinct from a measured zero. |
| Did the collector send the same reading twice? | A retained original is identified by source, tag and UTC timestamp. An exact retry returns the original receipt. A conflicting value requires an explicit correction. |
| What changed after calibration? | **ORIGINAL** preserves the first recorded history. **LATEST** applies authorized corrections. A comparison reads both versions at the same commit. |

Tags support signed and unsigned 64-bit integers, floating-point values, booleans and text. Renaming a tag preserves its numeric identity and retained history. [Data model and quality](docs/operations.md#tags-and-data-quality)

## Quick start

Choose an [installer](#installation-and-downloads) and follow [Windows setup](docs/release/INSTALL.md#windows) or [Ubuntu setup](docs/release/INSTALL.md#ubuntu). Open **RustyHistorian Administration** to [create a tag, authorize a collector and check the first measurement](docs/release/INSTALL.md#first-measurement). The service continues recording when you close Administration.

### Run the disposable source example

From a source checkout, install the [native build prerequisites](docs/release/developer.md) for your platform. Use the pinned Rust toolchain, Node.js 26.15.1 and an OpenSSL executable with TLS 1.3 on your PATH. Run these commands in the repository root.

```sh
cargo build --locked --release -j 1 --bin rustyhistorian
node examples/quickstart.mjs
```

The [example](examples/quickstart.mjs) creates a temporary store and certificates, binds to loopback and writes a pressure sample of 5.2 bar. It retries the sample, sends out-of-order data, backfills history, corrects eight readings and checks a restored backup. It stops its own processes and removes its temporary private keys. The final line should read `Restored tag and both 60-row views match.`

<details>
<summary>See the eight pressure corrections in the RC1 console</summary>

The original readings remain available after the correction. The reader can inspect both versions at the same timestamps. The [operator console](docs/images/admin.png) shows writes, archive activity and query counters.

![RC1 history view with sixty pressure readings and eight corrected values](docs/images/history.png)

</details>

## Desktop administration

The native application connects to a local service over mutual TLS using a per-user profile. It opens without a browser. Each action uses the certificate for its role. Closing the window leaves the historian recording.

| Configure a tag | Inspect recorded samples |
|---|---|
| [![Steam flow recording threshold and heartbeat](docs/images/desktop-properties.png)](docs/images/desktop-properties.png) | [![Eight original and latest readings side by side](docs/images/desktop-history.png)](docs/images/desktop-history.png) |
| Choose a live recording rule and heartbeat. | Check values, quality and source at each timestamp. |

| Review storage and retention | Capture an online backup |
|---|---|
| [![Free space, reserve and global calendar retention](docs/images/desktop-storage.png)](docs/images/desktop-storage.png) | [![Request a consistent backup by name](docs/images/desktop-backup.png)](docs/images/desktop-backup.png) |
| Review the active cutoff and prepare a settings draft. | Save a consistent copy while writes continue. |

[Tour all nine screens](docs/desktop-preview.md) · [Work through a 0.5% steam flow threshold](docs/desktop-preview.md#choose-when-to-record) · [Build the native client](desktop/README.md)

## Architecture

```mermaid
flowchart TD
  C[Collector with durable outbox] -->|HTTPS and mutual TLS| W[Validate and commit batch]
  W --> J[Native write-ahead log and witness]
  J --> R[Recent observations]
  R -->|Arrow batches| P[Compressed Parquet history]
  R --> Q[Consistent historical query]
  P --> Q
  M[SQLite catalogue] --> Q
  Q --> V[ORIGINAL or LATEST]
```

1. **Collect.** The collector keeps unconfirmed events in its own durable outbox during a disconnection. It can submit late data or retry an uncertain batch after reconnecting.
2. **Commit.** A new receipt means the server can recover the observation and a new query can see it. The native write-ahead log (WAL) holds recent writes. A synchronized witness records the commit boundary for recovery.
3. **Archive.** Background work writes compressed Parquet files from Arrow batches. SQLite tracks tags, metadata and archive coverage. The service verifies the files before retiring covered journal data.
4. **Read.** A query combines recent and archived samples at one consistent point. Request raw values, first or last readings, comparisons, aggregates, interpolation or a time-weighted average. Quality and coverage help distinguish a gap from a valid result.

[Architecture and DataFusion](docs/design/architecture.md) · [Durability contract](docs/adr/0003-durable-acknowledgement.md) · [Backup and restore](docs/design/backup-restore.md)

## Installation and downloads

[Version 1.0.0-rc.2](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.2) is unsigned. [Verify the SHA-256 checksums](docs/release/INSTALL.md#before-installation) before running setup. Windows may display an unknown publisher warning.

| Platform | Installer | Portable | Checksums | Package details |
|---|---|---|---|---|
| Windows x86-64 | [MSI](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-windows-x86_64.msi) | [ZIP](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-windows-x86_64.zip) | [SHA-256](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-windows-x86_64-SHA256SUMS) | [SBOM](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-windows-x86_64-sbom.cdx.json) · [Build record](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-windows-x86_64-build.json) |
| Ubuntu 24.04 x86-64 | [DEB](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian_1.0.0-rc.2_amd64.deb) | [tar.gz](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-linux-x86_64.tar.gz) | [SHA-256](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-linux-x86_64-SHA256SUMS) | [SBOM](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-linux-x86_64-sbom.cdx.json) · [Build record](https://github.com/dim-zografos/rustyhistorian/releases/download/v1.0.0-rc.2/rustyhistorian-1.0.0-rc.2-linux-x86_64-build.json) |

The [Windows wizard](docs/release/INSTALL.md#windows) registers the service and provisions the operator profile. The [Ubuntu DEB](docs/release/INSTALL.md#ubuntu) includes a one-time setup command. Portable deployments require manual provisioning.

The [RC2 installed checks](docs/release/installed-rc2.md#tagged-packages) covered Windows Server 2022 and 2025 and Ubuntu 24.04. Windows 11 without development tools, alternate-user elevation, real reboot and physical storage faults remain open. Read the [recovery procedure](docs/release/rc2.md#verification-rollback-and-limitations) before upgrading.

## Integrate a collector

RC2 adds opt-in [live recording](docs/design/api-v2.md#live-recording) and [numeric intervals](docs/design/api-v2.md#numeric-intervals). The ordinary batch endpoint below stays lossless.

A collector authorized for source 1 can write to a provisioned float tag with ID 8. Use a separate reader identity for the query. Send 64-bit identifiers and nanoseconds as decimal strings.

**Write a pressure reading** · `POST /v2/ingest`

```json
{
  "source": "1",
  "epoch": "1",
  "events": [{
    "tag": "8",
    "event_id": "line-8-0",
    "event_time": {
      "unix_nanos": "1735689600000000000",
      "precision": 9,
      "offset_minutes": 0
    },
    "value": { "type": "float", "value": 5.2 },
    "quality": {
      "class": "good",
      "original": { "scheme": "source", "code": 192, "mapping_revision": 1 }
    }
  }]
}
```

**Compare one minute of history** · `POST /v2/history/query`

```json
{
  "mode": "compare",
  "tag": "8",
  "range": {
    "start_ns": "1735689600000000000",
    "end_ns": "1735689660000000000"
  },
  "max_rows": 512
}
```

The range includes its start and excludes its end. Without a correction, both versions contain the same 5.2 reading. If the write response is lost, resend the original payload. Before clearing the outbox, check the receipt. A request outside retention requires separate reconciliation.

[Client examples in curl, Python, JavaScript and PowerShell](docs/design/api-v2.md#client-examples) · [Store & Forward](docs/design/api-v2.md#collector-store--forward) · [Limits and errors](docs/design/api-v2.md#failures-and-retries)

## Measured performance

**Local RC2 verification.** The Windows foreground executable built from `854da53` passed the [unfiltered half hour](docs/release/daily-validation.md#audited-30-minutes-on-the-revised-windows-executable) and [hour](docs/release/daily-validation.md#audited-hour-on-the-revised-windows-executable) with independent replay at 30,124.46 and 30,124.73 new durable observations/s. The hour used 1,000 tags and a 15-second retention window. After compaction, 421,359 retained observations occupied 5.40 Parquet bytes and 6.00 total logical bytes each. A [separate large-file fixture](docs/release/daily-validation.md#one-retained-file-over-1-gib-on-the-packaged-server) measured text data, late replacement and recovery. These tests cover the local executable only.

**RC1 engineering measurements**

The branded Windows 11 x64 foreground executable ran on an AMD Ryzen 5 5500U with 12 logical CPUs and 7.35 GiB RAM. The mixed workload used loopback mTLS, 1,000 tags, 1,024 attempts per batch, 15-second event-time retention, concurrent history reads, archiving, compaction and a midpoint backup.

| Duration | Offered/s | New durable/s | Scheduled ACK p99 | Successful queries | Settled bytes/retained row |
|---|---:|---:|---:|---:|---:|
| 30 min | 32,000 | 30,125.00 | 86.72 ms | 5,067 | 8.63 |
| 60 min | 32,000 | 30,125.00 | 78.71 ms | 10,133 | 8.63 |

The hour delivered 108,450,000 new observations and 6,750,000 intentional retries. Recovery verified 108,458,192 identities including the seed. After expiry and compaction, 420,802 observations remained at 8.08 Parquet bytes each. Total logical cost includes catalogue, journal and witness.

The [workload record](benchmarks/release-candidate.md#branded-windows-foreground-qualification) identifies the measured binary, the interrupted offline audit and the successful recheck. The [hosted packages](docs/release/qualification.md) have different digests. Plan additional space for writes, temporary generations and backups. Longer retention and different signals need separate measurements. [Sizing guidance](docs/operations.md#storage-sizing)

## Development and community

See the [build and test guide](docs/release/developer.md), [contribution policy](CONTRIBUTING.md), [code of conduct](CODE_OF_CONDUCT.md) and [roadmap](ROADMAP.md). Report vulnerabilities through the [private security process](SECURITY.md), outside public issues.

Created and initially maintained by [Dimitrios Zografos](https://github.com/dim-zografos). Copyright 2026 Dimitrios Zografos. Licensed under [Apache-2.0](LICENSE). See [AUTHORS](AUTHORS.md), [NOTICE](NOTICE) and [third-party notices](THIRD_PARTY_NOTICES.md).
