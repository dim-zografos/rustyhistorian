# ADR 0038 · Disk admission and global retention

Accepted for local candidate development. The catalogue 7, WAL 2, Parquet 2, backup 3 and HTTP v2 formats remain readable. No migration or online configuration writer is involved.

## Capacity

The WAL budget in 4 KiB units controls only measurement buffering. SQLite metadata may grow independently under its normal page limit and bounded cache. Remove the engine-wide 1 GiB historical file quota. Keep immutable batch sizes and the WAL rotation, witness and recovery limits.

Before a new frame, check catalogue space and the proposed WAL append including witness and rotation bytes. Leave 256 MiB available to support recovery. Stop accepting new writes on insufficient space. Return a failure without a receipt and without sleeping, throttling or auto-expiring data. A later submission rechecks capacity. A replay-only group needs no append. An append group that cannot fit fails together. An ambiguous physical failure still fences the writer for recovery per [ADR 0003](0003-durable-acknowledgement.md).

Preflight archive candidates and backup targets, including a conservative allowance for catalogue copies. Recheck during segment copy. Free-space inspection cannot reserve filesystem blocks or prevent races with another writer. Capacity remains an operator responsibility. The 8 GiB engineering-host reserve remains separate.

Use fs4 1.1.1 without default features for volume availability on Windows and Linux. It adds one package using already locked platform dependencies. Calendar arithmetic uses the already locked time 0.3.55 with direct defaults disabled. Both have MIT or Apache-2.0 terms. No new application unsafe code.

## Expiry

Use one optional service policy for every tag. A positive duration in seconds or UTC calendar months or years advances the existing durable event-time fence at startup and during maintenance. Clamp dates to the last valid day, retain nanoseconds and keep the cutoff inclusive. Reject conflicting units. Disabling or extending retention cannot lower the fence. No expiry on capacity pressure.

An operator can draft the JSON patch in the console. A host administrator verifies the merged configuration, backs up and restarts the service. No remote permission to modify local files is added. Test conflicting units, month ends, leap years, independent metadata growth and simulated preflight refusal separately from failed WAL synchronization.
