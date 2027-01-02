# RustyHistorian documentation

[Download the unsigned RC2 pre-release](../README.md#installation-and-downloads) for an isolated evaluation. Follow the [installation guide](release/INSTALL.md) to start the service and record a pressure reading. Developers can also run the [disposable source example](../README.md#run-the-disposable-source-example) to exercise retries and recovery.

[Tour the native desktop](desktop-preview.md) for a walkthrough of tag setup, recording rules, sample inspection, retention and backups. These screens show the RC2 development build. RC1 uses the [embedded console](operations.md#administration-and-monitoring).

## Set up a node

| Task | Guide |
|---|---|
| Getting started | [Installed first measurement](release/INSTALL.md#first-measurement) · [Disposable example](../README.md#quick-start) |
| Installation | [Windows](release/INSTALL.md#windows) · [Ubuntu](release/INSTALL.md#ubuntu) · [Provisioning](release/INSTALL.md#provision-a-new-store) |
| Configuration | [Settings, defaults and limits](operations.md#configuration) · [Example JSON](../examples/server.example.json) |
| Security | [Trust boundaries](../SECURITY.md) · [Certificate replacement](release/INSTALL.md#certificate-replacement) |

## Connect and read data

| Task | Guide |
|---|---|
| Industrial data model | [Tags, quality and versions](operations.md#tags-and-data-quality) · [Glossary](../GLOSSARY.md) |
| Data ingestion | [Roles, batches and corrections](design/api-v2.md#roles-and-routes) · [Original sample](../examples/original.json) |
| Historical retrieval | [Version selection](design/api-v2.md#reading-a-version) · [Comparison and calculations](design/api-v2.md#comparing-and-calculating) · [Query limits](design/api-v2.md#bounded-history-requests) |
| API reference | [HTTPS v2](design/api-v2.md) · [Numeric intervals](design/api-v2.md#numeric-intervals) · [Live recording](design/api-v2.md#live-recording) · [OpenAPI 3.1](openapi.json) · [Client examples](design/api-v2.md#client-examples) |
| Store & Forward | [Collector outbox](design/api-v2.md#collector-store--forward) · [Failures and retries](design/api-v2.md#failures-and-retries) |

## Operate and recover

| Task | Guide |
|---|---|
| Administration and monitoring | [Native desktop client](../desktop/README.md) · [Desktop design review](design/desktop-administration.md) · [Console roles and counters](operations.md#administration-and-monitoring) · [Trusted local commands](design/foreground.md) |
| Retention and compaction | [Expiry and file lifecycle](operations.md#retention-and-compaction) |
| Backup and restore | [Capture and recovery protocol](design/backup-restore.md) · [Operator commands](release/INSTALL.md#administration-and-recovery) |
| Performance and storage sizing | [Measured workload](../benchmarks/release-candidate.md#branded-windows-foreground-qualification) · [Capacity planning](operations.md#storage-sizing) |
| Incident response | [Troubleshooting](operations.md#troubleshooting) · [Upgrade and disaster recovery](operations.md#upgrade-and-disaster-recovery) |

## Understand and contribute

- [Architecture](design/architecture.md) · [Durability contract](adr/0003-durable-acknowledgement.md) · [Version visibility](adr/0030-revision-visibility.md) · [WAL recovery](adr/0033-witness-reclamation.md)
- [Build and test](release/developer.md) · [Contributing](../CONTRIBUTING.md) · [Conduct](../CODE_OF_CONDUCT.md) · [Security reports](../SECURITY.md#report-privately)
- [RC2 installed results](release/installed-rc2.md#tagged-packages) · [RC1 qualification](release/qualification.md) · [Release gates](release/checklist.md) · [RC1 notes](release/draft.md) · [RC2 packages and limits](release/rc2.md) · [Daily archive validation](release/daily-validation.md) · [Changelog](../CHANGELOG.md) · [Roadmap](../ROADMAP.md)
