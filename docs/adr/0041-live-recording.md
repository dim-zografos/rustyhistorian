# ADR 0041 · Opt-in live recording

Accepted for local candidate testing. See [the HTTP contract](../design/api-v2.md#live-recording) and [ADR 0003](0003-durable-acknowledgement.md).

## Scope

The lossless collector, import and correction paths stay independent of recording settings. Only an authenticated collector matching the source can request live selection or override it. The CLI requires exclusive local ownership. The desktop uses the existing tag administrator certificate and tag revision check.

A policy is a sparse part of a tag revision. Metadata and policy edits commit in one transaction. Reading a revision resolves the most recent policy at or before that revision. In the absence of an edit, the rule is All. Changing only a name or description cannot reset a live baseline. Invalid edits roll back together.

## Order and failure model

One live request carries one real sample. The collector persists its in-flight request until it receives a definitive reply. A consecutive delivery number per source epoch and tag makes an exact retry distinguishable from a new, equal-valued sample even when the previous decision was filtered. There is one SHA-256 request fingerprint, number, event-time high water mark, baseline timestamp and decision flag per active stream. Only the current epoch occupies the slot. Neither events nor receipts are persisted in the catalogue. A retained ORIGINAL at the baseline timestamp supplies the actual typed comparison and original quality, independently of LATEST corrections. The current retention fence also applies to retries.

The optional recording catalogue extension v1 is created transactionally by the first explicit setting or live submission. It adds two tables to catalogue 7 without rewriting existing files. Opening a pre-extension store leaves it unchanged. The WAL format and synchronized witness do not change. Use a pre-change backup for rollback to a version without live support.

- Native admission validates scope, epoch, event, retention, type, conflict and capacity before selection. It stages a potential row privately. A filter decision or replay advances only the bounded cursor in a FULL transaction. A filtered reply carries no receipt.
- For a new selected row the single writer commits one pending cursor with its expected next sequence before the ordinary synchronized WAL append. No competing write may consume that sequence. Publication makes the row query-visible. A second FULL transaction promotes the cursor before success. An uncertain commit blocks further admissions and backup capture until reopen.
- Recovery resolves a pending slot against the recovered native sequence before admitting work. The exact expected sequence promotes it. Its predecessor discards the intent. Any other cut is an integrity failure. An uncommitted request must be resent. Observed acknowledgements keep their existing durability contract.
- The cursor is part of the backup catalogue cut. Out-of-window deliveries are rejected. Loss of the collector's own cursor requires operator reconciliation. Guessing a new number, resubmitting through a different route or enabling a silent fallback can change the recorded history.

## Evidence and limits

Windows synthetic tests interrupt the actual writer before append and after visibility, recover and retry. Additional tests cover archive readback, backup and restore, retention, UTC edges, full-width integers, quality, reconnect, force, policy changes and conflicts. The single-delivery path deliberately pays extra synchronization and point lookup costs. The unfiltered throughput target cannot be inferred for this path. Physical power loss, native Linux and sustained qualification remain separate gates.
