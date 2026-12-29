# RustyHistorian single-node architecture

**1.0 release candidate** · [ADR 0036](../adr/0036-v1-release.md) freezes the single native engine. The [HTTP v2 contract](api-v2.md) and [storage specification](native-wal.md) define current behavior.

```mermaid
flowchart LR
  Collector[Collector outbox] --> API[Axum and mutual TLS]
  Console[Offline console] --> API
  API --> Writer[Bounded single writer]
  Writer --> WAL[Native WAL and witness]
  WAL --> Recent[Recent observations]
  Recent --> Archive[Arrow batches]
  Archive --> Files[Immutable Parquet]
  Archive --> Catalogue[SQLite metadata and coverage]
  API --> Cut[Consistent read cut]
  Catalogue --> Cut
  Recent --> Cut
  Files --> Cut
  Cut --> View[DataFusion and version selection]
```

A new receipt requires synchronized recovery evidence and visibility to a new snapshot. Originals are verified against retained history on retry. Edits share the commit order. Read cuts pin required files and merge recent observations with archived rows before version-aware limits and calculations. Publication verifies segment contents and coordinates catalogue coverage before [witness reclamation](../adr/0033-witness-reclamation.md). Compaction and expiry respect pins and retention fences. Recovery rejects inconsistent state. A capture spans the matching metadata, native journal and history generation. See [restore](backup-restore.md) and [durability](../adr/0003-durable-acknowledgement.md).
