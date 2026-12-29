# ADR 0033 · Reclaim the native WAL witness at a sealed boundary

Accepted for the engineering preview. Extends [ADR 0028](0028-native-only.md) and preserves [ADR 0003](0003-durable-acknowledgement.md).

## Authority and failure model

A completely missing acknowledged tail can look like an interrupted append if recovery relies only on a data file's length. Each physical commit group therefore still synchronizes a frame and then a separate 56-byte witness before visibility. The witness stores the segment number, end offset, final logical sequence and checksum. It contains no observations, event labels, per-row acknowledgements, tag identities or quality codes. It cannot answer duplicate queries. Those use retained originals and explicit occurrences, including the verified immutable history. The SQLite FULL transaction publishes Parquet membership, masks, counts and contiguous coverage together. An event-time expiry decision alone never permits witness reclamation.

The failure model covers process termination and explicit I/O errors under exclusive ownership. Acknowledged synchronization is assumed persistent across process death. This does not cover coordinated rollback, malicious replacement or host power loss. Require separate NTFS and ext4 qualification.

## Decision and ordering

1. Under the writer, consult the committed catalogue frontier. Keep every mark in any file still needed for an unarchived suffix, including a group straddling a checkpoint. Rotate a completely covered active segment into a synchronized empty successor. Remove only entire sealed segments in order and synchronize directory changes on Linux.
2. Remember the final witnessed position of the last removed file and its byte offset. During replay reconstruct these offsets from the verified stream. Keep this final record as the anchor. Its segment must immediately precede the first remaining file, and its logical sequence must be covered by the catalogue.
3. Stage a new header, that exact anchor and the complete unmodified suffix in `wal/commits.rhi.next`. Check checksum, adjacency, increasing positions, source length, anchor and final writer frontier. Sync the new file, reread and compare its length and SHA-256 with the intended contents. Bound copy scratch to 28 KiB. No active file is truncated.
4. Replace `wal/commits.rhi` with a same-directory rename under exclusive ownership. Close the old destination handle first. Sync the directory on Linux. Only after publication adjust tracked byte positions. A failure fences writes and backup capture until successful reopen. A read pin never authorizes discard of an outstanding WAL suffix.
5. The authoritative pathname is the only recovery input. Both the longer pre-replacement and shorter post-replacement streams can recover the same cut. A missing or corrupt authoritative file fails closed. Never promote a staged file. After successful verification discard a leftover regular file at the reserved temporary name. Backup copies the active witness and data cut before releasing the writer. Independent backup validation uses normal WAL replay.

The WAL 2 header retains RHIDX002. The checksummed u64 formerly fixed at zero now identifies the first record's retired segment when nonzero. Zero means the stream starts from segment one. A nonzero value requires an actual first record before the earliest surviving segment. Sequence ordering and committed coverage still apply. The previous reader rejects nonzero headers. No downgrade after first rewrite. API v2, catalogue 7, frame layout, Parquet schema 2 and manifest 3 remain unchanged. Preserve previous roots, backups and matching binaries together.

## Bounds and trade-offs

Let L be the number of witness records for extant files, and D the count of older records excluding the one anchor. Rebuild only when D is positive and at least L. Otherwise D is less than L or zero. After successful collection the witness is bounded by 48 + 56 × (1 + 2L) bytes, independent of total elapsed groups. Fully drained nonempty stores use 104 witness bytes plus a 48-byte WAL data header. A never-written root uses two headers. Uncheckpointed traffic remains subject to byte, segment and memory limits. The temporary file takes at most one additional header, anchor and L records. The steady-state WAL quota counts authoritative files, so budget temporary space separately. A failed stage can occupy this space until reopen. Never weaken either barrier to free space.

In-place prefix removal would expose torn metadata. Separate per-observation receipts would retain expired work. A separate generation manifest would add another publication boundary. Rewriting the verified suffix trades occasional writer time and temporary disk for a single recovery pathname. Record the native_witness_reclaim span, latency, throughput, reclamation and restore checks when increasing load.

## Tests

Use the native engine, isolated child workers and backup API. Cover repeated rotations with expiry, a deferred rewrite spanning multiple live files, exact ORIGINAL and LATEST replay across backup and restore, bad or missing anchors, a damaged authoritative stream with a good stage, process exits at staging and either side of replacement, disk full and synchronization failures. Verify writer fencing, two reopens and byte accounting. Real filesystem power interruption remains a lab gate.
