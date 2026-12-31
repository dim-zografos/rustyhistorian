# Native segmented measurement WAL

Use `rustyhistorian init <new-state>` in an empty root. Catalogue 7, native journal generation 2, physical Parquet schema 2 and backup manifest 3 implement [ADR 0028](../adr/0028-native-only.md). Earlier preview formats are rejected. SQLite is the metadata and coordination store. [Process API](api-v2.md) describes the retry, import and revision contracts.

## Format version 2

All multibyte integers are little-endian. Fields are byte-packed with no padding. Every length is checked before allocation. Files and records use SHA-256 integrity digests through the existing library.

| Structure | Fields in write order |
| --- | --- |
| Segment header | 8-byte magic `RHWAL002`, segment ID as u64, 32-byte digest of the preceding 16 bytes. Segments are numbered from one. |
| Witness header | 8-byte magic `RHIDX002`, u64 anchor segment (zero for a full stream), 32-byte digest of the preceding 16 bytes. |
| Frame | 4-byte magic `RHW2`, u32 payload bytes, payload, 32-byte digest of the magic, length and payload. The payload begins with a u32 observation count. |
| Witness record | Segment ID as u64, frame end offset as u64, final logical sequence as i64, 32-byte digest of the preceding 24 bytes. |

The frame contains each measurement in logical sequence and row order. Its first seven i64 fields are source ID, source epoch, sequence, tag ID, source timestamp in nanoseconds, reception timestamp in nanoseconds and tag revision, in that order. They are followed by its u32 row position, u8 timestamp precision, i16 offset minutes, event ID and operation string. An empty operation denotes acquisition, i denotes an explicit import, and the revision JSON object contains last_ns, actor, reason and rows under revision. The enclosing row supplies the start, tag and commit position. The i16 minimum encodes an absent offset. Strings are prefixed with a u16 byte count and encoded as UTF-8.

The next u8 is the value discriminator. Codes 1 through 5 encode binary64 float, signed i64, unsigned u64, byte boolean, and length-prefixed text. Code 255 encodes an absent value. Normalized quality is one byte following the value. Codes 0 through 3 are Good, Uncertain, Bad and Unknown. The next byte is 0 for no original status or 1 for the original scheme string, u32 status code and u32 mapping revision. One frame can contain at most four logical batches of up to 4,096 observations apiece.

## Synchronization and recovery

The writer validates requests and stages the proposed retry and history changes in memory. It appends the frame and synchronizes the segment. It then appends the witness, synchronizes it and publishes the committed in-memory cut. Only then can callers receive success. A write or synchronization error makes the live writer unavailable until reopening resolves the outcome. A complete valid frame can survive an ambiguous failure before the client observes success.

Recovery verifies witness order, file boundaries, segment headers, frame checksums, sequences and identities. Missing or corrupt data named by a valid witness is an integrity error, including truncation of the previously acknowledged end of a segment. A single incomplete append beyond the witnessed frontier can be removed. A complete correctly framed append beyond that frontier is recovered, synchronized, and witnessed before query visibility. A partially written witness can be completed only when its bytes match the evidence from the verified frame. Even a complete last record can be visible in the OS cache after an interrupted sync. Recovery synchronizes the verified witness before returning the store. A failed recovery sync blocks admission, reads and replay until a successful reopen. The controlled failure model assumes acknowledged file synchronization survives process termination. Independent deletion or rollback of both the log bytes and their witness is outside that process-failure model.

Rotation creates and synchronizes a new numbered segment before it can receive a frame. An immutable older segment is read only during recovery. The byte limit covers the active segments and witness. The retained witness costs 56 bytes per physical commit. A full catalogue, witness or blocked archive can eventually backpressure ingestion. No circular overwrite is allowed. Linux synchronizes parent directories. Windows host power-loss and directory persistence are open gates.

## Archive checkpoint

The state root contains `catalogue/forgehistorian.sqlite3`, immutable files under `catalogue/segments/` and binary segment and witness files under `wal/`. The catalogue stores tag revisions, sources, retention, file manifests, checkpoint counters, sparse correction masks and their integrity guard. A retained measurement carries its own repeat evidence. The 56-byte witness is per synchronized group, never a separate table of observation IDs.

```text
source batch → source, epoch and tag validation → staged identity and time indexes
             → synchronized frame → synchronized witness → visible tail → receipt
visible tail → bounded whole sequences → verified immutable Parquet candidates
             → SQLite FULL commit of file set, masks, counts and checkpoint
             → detach covered rows → release covered WAL files in segment order
query cut    → pinned Parquet through checkpoint + copied Arrow tail through visible
             → version resolution → DataFusion event time and position order
```

A logical commit may end within a multi-request frame. Replay checks that frame and discards only covered logical positions. Only fully covered, closed files can be removed. An empty successor is created and synchronized when the active file is fully covered. A crash during deletion leaves either a longer or shorter covered prefix. Recovery verifies all surviving frames, the ordered witness records and catalogue coverage. File discovery never treats a gap in the unarchived suffix as retention.

## Opening, recovery and backup

No automatic conversion or earlier-format importer exists. Preserve each prior root, binary and backup together. Use fresh destinations for [version 3 backups and restores](backup-restore.md). Recovery verifies the guarded mask inventory even when the start of a masking interval expired. [Witness reclamation](../adr/0033-witness-reclamation.md) keeps the last sealed boundary and every subsequent mark. The synchronized replacement is published only after removing covered files. A nonempty fully drained stream leaves a 104-byte witness. Older readers cannot open a nonzero anchor header. Budget the adjacent staging file separately. At the configured WAL capacity the writer rejects further work. Never truncate this file independently.

## Lookup and read cuts

The tail orders by tag, UTC nanoseconds and commit position. A logical batch first prunes the active catalogue by source time and tag extent. A bounded negative index keyed by verified digest excludes only proven disjoint files. Checksums, row schema and typed values determine any possible match. Stream matching segments individually. The 512-file identity cache bounds memory and does not limit the number of segments visited. A very wide retry can hold the writer for the duration of this scan. The engine tracks no unbounded per-observation catalogue history.

A query copies bounded recent data and pins immutable history. ORIGINAL excludes correction rows. LATEST combines the captured interval masks with the same commit frontier in both branches before sorting, limits, page continuation or calculations. The retained cutoff applies to reads and retries before physical cleanup. See [query semantics](api-v2.md#reading-a-version) and [workload record](../../benchmarks/release-candidate.md).

## Migration and rollback

Historical conversion notes in older decisions apply only at their original revisions. The sole v1 journal is native. An incompatible deployment stays offline with its own matching executable and data. Preserve a verified recovery copy. Do not copy individual tables, WAL frames or segments between stores. Follow the [RC installation and rollback procedure](../release/INSTALL.md).
