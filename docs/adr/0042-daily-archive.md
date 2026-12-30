# ADR 0042 · UTC archive generations

Local engineering candidate. Extends [the pinned read cut](0039-windowed-history.md). The native WAL and its synchronized witness remain the only journal.

## Decisions

A checkpoint is a bounded set of immutable fragments. It publishes immediately by UTC event day and declared kind. A separate consolidation plan selects one changed day and kind in sequence order. The worker holds a maintenance lease while preparing the replacement outside the HTTPS engine mutex. Writers may continue to commit. A pass handles up to 256 input generations and repeats while work remains. The default service schedule and explicit owner compact command use the same implementation. No row or file-size setting is exposed.

The worker sorts individual output groups by tag, event timestamp and commit position. Flush at 8,192 rows or 8 MiB of sample payload, whichever comes first. The reader decodes batches of at most 1,024 rows. File lengths, offsets, day and stored counts use 64-bit fields. Parquet footer space still grows with the number of row groups. Fail a replacement if the group index exceeds its format guard of 65,536 entries. The old generation remains authoritative on preparation failure. Files larger than the request limit require this reader for maintenance. No existing files change at startup.

After file sync and directory sync, compare the complete ordered typed input and decoded output by streaming SHA-256. Publish the verified generation, its group index, retirement records and calendar intent together in SQLite FULL mode. Keep an ambiguous candidate for restart classification. Maintenance verifies the old generation before streaming. Cutoff changes never mutate an existing file in place. Readers and backups pin immutable names until completion.

The fixed path is `archive/YYYY/MM/YYYY-MM-DD-<type>.parquet` under the state root. Each populated day and type has one physical consolidated file. NTFS and equivalent local Linux filesystems can expose that same file via two hard links. The catalogue generation under `catalogue/segments` is authoritative. The calendar name is for inspection after consolidation. Never edit either path. A staged hard link replaces the calendar name after publication. On restart or restore the catalogue drives repair of missing names and interrupted replacements. A surprising digest or non-regular entry fails closed. Filesystems without same-volume hard links are unsuitable for this layout. A calendar directory alone is never a backup.

## Integrity and space

For larger generations the catalogue stores a digest for each compressed row group plus the footer and page indexes, bound to the generation digest. Verify the header, file length and footer before using typed min/max bounds. Check every selected range against the group digest before decoding. For a single matching large generation, the raw query cut captures its index before releasing the writer. If at most one group intersects the bounds, supply the verified rows to the same DataFusion visibility, pagination and ordering plan. Broader scans verify whole files before Parquet pruning. A selective read cannot attest to the integrity of unrelated groups. Startup and backup verify complete generations. The index is removed transactionally with its generation. Snapshot readers retain their earlier catalogue cut.

The preflight uses combined source lengths plus a margin, rechecking Arrow allocation, group metadata and room for the next chunk during encoding. This is an estimate. Incompressible data and filesystem allocation can still cause an explicit write failure. Backup accounts for active files, WAL range, SQLite pages and manifest. Restore checks the manifest size and each file copy. Calendar recovery reuses existing data blocks. The host workload reserve is independent of the service reserve.

## Evidence still required

The Windows fixture covers 12,288 unsigned samples, a late insertion, concurrent pins, restore, selective corruption, interrupted calendar replacement, partial and full expiry and all five types before the Unix epoch. Recheck on native Linux. The [Windows large-file trial](../release/daily-validation.md) covers a single text generation. A final release needs representative high-density access and rewrite costs, physical fault injection and sustained mixed workloads. Timing of catalogue publication, retention and whole-file validation can still delay the writer.
