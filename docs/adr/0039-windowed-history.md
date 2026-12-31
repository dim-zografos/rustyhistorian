# ADR 0039 · Bounded historical file traversal

Local candidate. Extends [the version rules](0028-native-only.md) without a storage conversion.

## Context

A fixture with one unsigned observation on each of 513 UTC dates returned a capacity error during snapshot creation. The file-count and byte ceilings rejected a small result even when a client could supply a cursor.

## Decision

Capture up to 64 file references plus one key under the writer owner. Traverse the existing catalogue range index by (minimum event time, maximum event time, unique name). For excess input, take a separate SQLite read transaction and acquire its read mark before releasing the owner. Its catalogue cut stays stable. The store read pin protects the corresponding paths through compaction and retirement. Drop both on result, error or cancellation. Small selections need no extra connection.

For each window verify immutable inputs, apply the same commit cut and visibility mask, and merge the bounded ordered result with the next window using Arrow and DataFusion. Preserve the extra row needed to distinguish a final page from a continuation, including equal timestamps. Prune later windows only if their minimum time exceeds the full ascending result boundary. For latest, skip a suffix only when its files belong to earlier UTC days. A raw non-paged overflow remains an explicit error. A new page validates its existing cursor, sequence, version, range and retention fence.

Retained-identity checks and partial expiry counts stream matching files rather than rejecting large selections. Keep the 512-entry negative cache and its independent coordinate bound. Revision work and output limits remain in force.

## Operational costs

Large read transactions can delay SQLite WAL checkpoint progress. HTTPS admission and deadlines remain bounded. Do not retain local snapshots indefinitely. A cold, wide original retry still occupies the writer during verification. Current fragments use whole-file checksums. A new daily-file layout will need independently verified, indexed row groups before narrow queries can safely skip bytes inside a file. This decision does not change the active storage format.
