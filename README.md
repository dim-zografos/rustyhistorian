<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/wordmark-dark.svg">
  <img src="assets/brand/wordmark.svg" alt="RustyHistorian" width="370">
</picture>

**Open-source industrial historian built in Rust.**

[![Candidate 1.0.0-rc.2](assets/badges/version.svg)](CHANGELOG.md)
[![HTTPS API v2 with mutual TLS](assets/badges/api.svg)](docs/design/api-v2.md)
[![Apache-2.0](assets/badges/license.svg)](LICENSE)

RustyHistorian records industrial measurements on a single machine. Each observation carries a source time, a reception time and quality information. An engineer can correct a faulty reading and still retrieve the original record. Collectors can safely retry retained measurements after a lost response.

Use it to investigate a pressure excursion, reconcile a disconnected collector or compare a corrected production interval with the readings that arrived at the time. The server runs independently of the browser and any SCADA system.

[Quick start](#quick-start) · [Installation](#installation-and-downloads) · [Documentation](docs/README.md) · [API](docs/openapi.json) · [Release status](docs/release/qualification.md)

> **Local RC2 development.** The published unsigned pre-release is RC1. Evaluate on isolated systems with synthetic data. Windows 11 service installation, physical durability and upgrade qualification remain open. Keep live plant data on a qualified system.

## Quick start

From a source checkout, install the [native build prerequisites](docs/release/developer.md) for your platform. Use the pinned Rust toolchain, Node.js 26.15.1 and an OpenSSL executable with TLS 1.3 on your PATH. Run these commands in the repository root.

```sh
cargo build --locked --release -j 1 --bin rustyhistorian
node examples/quickstart.mjs
```

The [example](examples/quickstart.mjs) creates a temporary store and certificates, binds to loopback and writes a pressure sample of 5.2 bar. It retries the sample, sends out-of-order data, backfills history, corrects eight readings and checks a restored backup. It stops its own processes and removes its temporary private keys. The final line should read `Restored tag and both 60-row views match.`

## Local administration

The next candidate includes a [native desktop client](desktop/README.md) for the local service. It opens the per-user profile automatically and uses role-specific certificates over local HTTPS. Closing the window leaves the historian running. The RC1 packages and history screenshot describe the earlier embedded console.

![Native Windows tag administration with synthetic data](docs/images/desktop-tags.png)

## Explore the history

The reader view compares ORIGINAL and LATEST at one commit. In this example the eight corrected points fall below the original readings. Both series preserve source timestamps.

![Comparison of 60 synthetic pressure readings with eight corrected values](docs/images/history.png)

The operator view shows recent writes, archive work, query activity and errors. Separate certificate roles manage tags and create online backups. Restore requires offline access to a new directory.

[Earlier RC1 operator view](docs/images/admin.png)

Both images use the candidate's actual embedded console and synthetic responses from the quick start. [Capture details](assets/README.md)

## Installation and downloads

Download the [v1.0.0-rc.1 packages, checksums and SBOMs](https://github.com/dim-zografos/rustyhistorian/releases/tag/v1.0.0-rc.1) from GitHub Releases. Follow the [verification instructions](docs/release/draft.md#download-inventory) before installation. Windows binaries have no Authenticode signature.

| Native x86-64 target | Install | Earlier RC1 verification |
|---|---|---|
| Windows 11 | [MSI or portable ZIP](docs/release/INSTALL.md#windows) | Foreground runtime and extracted payloads verified. Installed SCM checks pending. |
| Windows Server 2022 and 2025 | [Windows service](docs/release/INSTALL.md#windows) | MSI, SCM restart, restore and uninstall tested on hosted VMs. |
| Ubuntu 24.04 LTS | [DEB or portable tarball](docs/release/INSTALL.md#ubuntu) | Portable bundle and systemd tested on a hosted VM. See the release notes for the DEB run. |

Provision a protected store, server certificate and role-specific client identities before enabling startup. An MSI installs the files. The administrator registers the service separately. See [configuration and recovery](docs/operations.md) before upgrading an existing deployment.

## Integrate a collector

For selective recording, configure a tag in **Properties** and opt into [live ingestion](docs/design/api-v2.md#live-recording). A filtered reply carries no measurement receipt. The [interval query](docs/design/api-v2.md#numeric-intervals) preserves actual extrema and marks gaps. See the [local candidate notes](docs/release/rc2.md).

A collector authorized for source 1 can send this batch to `POST /v2/ingest` after provisioning tag 8. Send 64-bit identifiers and nanoseconds as decimal strings.

```json
{"source":"1","epoch":"1","events":[{"tag":"8","event_id":"line-8-0","event_time":{"unix_nanos":"1735689600000000000","precision":9,"offset_minutes":0},"value":{"type":"float","value":5.2},"quality":{"class":"good","original":{"scheme":"source","code":192,"mapping_revision":1}}}]}
```

An authorized reader can submit the following comparison to `POST /v2/history/query`. The start is inclusive and the end exclusive.

```json
{"mode":"compare","tag":"8","range":{"start_ns":"1735689600000000000","end_ns":"1735689660000000000"},"max_rows":512}
```

A new acknowledgement requires both recovery evidence and visibility to a new query. Keep a durable collector outbox through disconnection. Retry an uncertain original unchanged and check the returned receipt before removing it. Reconcile requests outside retention separately.

[Client examples in curl, Python, JavaScript and PowerShell](docs/design/api-v2.md#client-examples) · [Store & Forward](docs/design/api-v2.md#collector-store--forward) · [Limits and errors](docs/design/api-v2.md#failures-and-retries)

## Architecture

```mermaid
flowchart LR
  Client[Collector outbox] --> API[HTTPS v2 and mTLS]
  API --> Writer[Bounded writer]
  Writer --> WAL[Native WAL and witness]
  WAL --> Hot[Recent data]
  Hot --> Archive[Arrow batches]
  Archive --> History[Parquet segments]
  Archive --> Meta[SQLite catalogue]
  History --> Query[Consistent read]
  Meta --> Query
  Hot --> Query
  Query --> Result[DataFusion and version selection]
```

One Rust engine handles ingestion, historical reads, retention and compaction. SQLite holds metadata and transactional coordination. The native WAL is the only measurement journal. [Architecture and recovery](docs/design/architecture.md)

## Measured performance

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
