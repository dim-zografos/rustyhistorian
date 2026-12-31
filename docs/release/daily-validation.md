# RC2 · local daily archive validation

## Physical size and integrity

30 December 2026, Windows 11 x64 10.0.26300, Ryzen 5 5500U, 12 logical CPUs, 7,896,100,864 bytes RAM. Rust 1.101.0 MSVC debug. One run in an isolated directory on the development volume. No retention, no live filtering, one text tag, exact timestamps one nanosecond apart. The deterministic generator writes 16 KiB strings from a 64-character alphabet in 255-row batches. Two batches per checkpoint. Stop after the compressed inputs exceed 1 GiB plus 24 MiB. Verify the count, final file length, recovered identity and complete final event after closing and reopening. The temporary store is removed on success.

Set `RUSTYHISTORIAN_LARGE_LAB` to an existing private local directory. Run serially with at least 10.375 GiB free, with an independent 250 ms free-space monitor stopping below 8.18 GiB. Keep builds and other workloads idle.

```sh
cargo test --lib retained_text_file_exceeds_one_gib --offline --locked -j 1 -- --ignored --nocapture --test-threads=1
```

| Measurement | Before raw group selection |
|---|---:|
| Test sources | dbfe6e9 |
| Rows / checkpoint files / final groups | 89,250 / 175 / 175 |
| Compressed inputs, bytes | 1,101,331,411 |
| One retained Parquet file, bytes | 1,101,056,710 |
| Initial / lowest sampled free space, bytes | 11,333,472,256 / 9,123,524,608 |
| Checkpoint phase / consolidation, ms | 141,253 / 299,997 |
| Reopen / exact retransmission / one raw reading, ms | 31,918 / 177 / 16,783 |

Test executable SHA-256 `635311092cce9328eedebfbc76d540eb39b5d4ee2d011328c0c78b8f3505dbc7`. Total test time 490.43 s. A process observation before restart reported a peak working set to that point of 75,866,112 bytes. No final peak was sampled. Both generation and calendar names identify the same bytes. This test exercises actual retained data, not sparse file extension. It does not measure continuous ingestion, numerical compression, recovery from lost power or the release executable.

The original raw query verified the entire generation. A subsequent regression test damages the first group of a two-group file. A late point in the second group still reads correctly, selecting the first group fails and reopening rejects the store. A complete audit remains necessary to detect unrelated damage.

## Dense and sparse coverage on Windows

Run `node benchmarks/daily-scale.mjs PATH_TO_EXE PRIVATE_DIRECTORY` with at least 9 GiB free. The first day has 64 consecutive 4,096-row counter batches. Each of 512 other days contributes one observation. Insert one additional late sample into the first day. Verify the one-file-per-day count, unchanged identity of the next day's file, exact late point, counts, quality totals, extrema and averages by day. Repeat those aggregate assertions after restore and check replay. The 513 days are synthetic event dates. Timing includes local control operations.

[First optimized candidate](../../benchmarks/evidence/windows-rc2-daily-72f17d0.json) at 72f17d0. The first daily consolidation took 910 ms. Replacing the 838,707-byte dense day with 262,145 rows took 817 ms and produced 841,915 bytes. The entire store measured 3,652,528 logical file bytes for 262,657 observations. Raw retrieval of the late point took 10.94 ms. Reading 513 intervals took 703 ms before and 783 ms after restore. The fixture checks aggregates over every retained row. It does not compare the serialized content of every row. Do not compare this counter workload to the large text test.

## Why maintenance changed

On 72f17d0 the three unfiltered 90-second screens measured 10,165, 20,137 and 29,948 unique acknowledgements/s in the scheduled window. At the highest rate all 2,880,000 attempts were ultimately accounted for, including 168,750 duplicates. The sender submitted 13,824 attempts after the window. Scheduled ACK p95/p99 were 636/902 ms and service ACK p99 was 579 ms. The candidate failed delivery and latency gates.

A separate 48-second profile used the same reference machine and the same 32,000 offered/s settings with backup at 24 seconds. The partial expiry stage reached 675.39 ms, engine occupancy reached 675.92 ms, engine wait reached 675.88 ms, and native ingest reached 66.93 ms. These are maxima of nested stages. Do not sum them. The service had been repeatedly consolidating a growing partition and decoding it again inside the writer on partial expiry. [ADR 0042](../adr/0042-daily-archive.md) records the change. The profile does not qualify a sustained rate.

## 30 December 2026 · first audited half hour after separating expiry

**Failed retention gate.** Windows 11 foreground on battery, same machine as above, Rust 1.101.0 MSVC x64 release, Node 26.15.1. Commit `9c2b55a`, SHA-256 `f64ecfcf47e8f7fe1b2cbd6bff21319ae0c4462949a0d85534d0ace6729f9cfc`. This was a fresh, unfiltered loopback mTLS run with native WAL during operation, after restart and on restore. Use the [reference workload](../../benchmarks/release-candidate.md#reference-configuration) and `scripts/qualify.mjs` with stages `screen` then `half` and fresh labels. The 1,000-tag manufacturing workload offered 32,000 attempts/s with 1,024-row batches, 15-second retention, 3-second late data, 500 ms archive scheduling and online backup halfway through. No profiler or warm-up. The [10k](../../benchmarks/evidence/windows-rc2-9c2b55a-screen-10k-2026-12-30.json), [20k](../../benchmarks/evidence/windows-rc2-9c2b55a-screen-20k-2026-12-30.json) and [30k](../../benchmarks/evidence/windows-rc2-9c2b55a-screen-30k-2026-12-30.json) screens met delivery criteria. Their query samples were insufficient for qualification.

The [timed result](../../benchmarks/evidence/windows-rc2-9c2b55a-half-2026-12-30.json) accounts for 57,600,000 attempts including 3,375,000 duplicates. There were 54,224,036 new durable acknowledgements inside the window (30,124.46/s) and 964 more after it closed. No late submissions, unresolved delivery or failed history requests. Scheduled ACK p50/p95/p99 were 50.57/72.89/94.10 ms. Raw, latest and aggregate p99 were 202.36/143.32/201.68 ms across 5,048 successful requests. Server CPU was 2,631.73 seconds over 1,799.22 seconds of samples, with 91,836,416 bytes peak working set. Physical disk transfer counters were unavailable.

The [independent audit](../../benchmarks/evidence/windows-rc2-9c2b55a-half-audit-2026-12-30.json) checked the online backup and reconciled 54,233,192 identities including 8,192 seed observations. Of these, 53,812,762 were outside retention and 420,430 remained visible. After expiry and compaction the retained rows occupied 2,275,534 bytes of Parquet (5.41 bytes/row) and 2,603,366 logical database bytes (6.19 bytes/row) including 327,680 bytes of catalogue, 48 bytes of WAL and 104 bytes of witness. These numbers exclude filesystem allocation slack, backups and temporary files. This is a short rolling window. No inference about long-term storage or platform readiness follows.

Reproduce the failed check with the following command. Expect exit code 1 with only `pendingExpiry backlog` listed.

```sh
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc2-9c2b55a-half-2026-12-30.json benchmarks/evidence/windows-rc2-9c2b55a-half-audit-2026-12-30.json 30000
```

The service enforced the cutoff but pending physical expiry peaked at 363,055 rows at 388.115 s, exceeding the 96,000 limit. At this peak 450 segments remained active and 82 were retired. The queue later recovered to 6,157 expired rows. When readers delayed file collection, the 32-file high-water mark suppressed extra work. Four 8,192-row passes could retire at most 32,768 ordinary rows/s before whole-file packing losses. From 303.450 to 324.634 seconds the reclaimed count advanced by 552,738, about 26,092 rows/s. See [the revised scheduling rule](../adr/0042-daily-archive.md). Keep the original thresholds for the next executable.

## Revised expiry scheduling on Windows

30 December 2026. Clean source `854da537fc4e96887490366cbe98645a43caec13`, release executable SHA-256 `7866b1b0c613e3aecea0e08d4913788ed9319d9f3b3ebb96b539766e5406770b`. Same host, compiler, power source and unfiltered reference configuration as the half hour above. The three fresh 90-second runs used native WAL, 1,000 tags, 15-second retention, loopback mTLS and backup at 45 seconds. Reproduce with `node scripts/qualify.mjs PATH_TO_EXE screen FRESH_LABEL OPENSSL_PATH` on an isolated volume. Set `RUSTYHISTORIAN_BENCHMARK_DIR` to an existing private root with at least 11 GiB free including the reserve.

| Target and evidence | Attempts/s offered | Unique durable/s in window | Pending expiry mean change, rows |
|---|---:|---:|---:|
| [10,000](../../benchmarks/evidence/windows-rc2-854da53-screen-10k-2026-12-30.json) | 10,800 | 10,164.84 | +2,506.25 |
| [20,000](../../benchmarks/evidence/windows-rc2-854da53-screen-20k-2026-12-30.json) | 21,400 | 20,146.10 | +3,422.50 |
| [30,000](../../benchmarks/evidence/windows-rc2-854da53-screen-30k-2026-12-30.json) | 32,000 | 30,119.64 | +16,111.75 |

All three passed the short delivery check. At 32,000 attempts/s the sender accounted for 2,711,250 unique durable observations and 168,750 duplicates inside the window. Scheduled ACK p50/p95/p99 were 53.61/71.46/93.27 ms. Online backup took 1.82 s and restore took 1.80 s. There were 85 raw, 84 latest and 84 aggregate successes with no failed queries. Each mode requires at least 100 observations for the latency gate and the minimum mixed window is 900 seconds.

**Retention remains open.** At the highest rate the pending physical expiry peak was 39,557 rows (limit 96,000) and the last sample was 2,900. The mean of the last four samples exceeded the first four by 16,111.75 rows (limit 16,000). The first group started before the first full retention window elapsed. Preserve this failure and the original thresholds. The different observation durations rule out a direct comparison of peak backlog with the earlier half hour. Require a fresh `half` run and its independent audit before `hour` on this executable. Use a separate label for each stage and keep builds and other tests idle through the audit.

### Restored history on the packaged executable

The extracted server had the same executable digest. The following single local control runs used synthetic source dates and disabled retention. Timings include serialization.

- [Dense and sparse daily fixture](../../benchmarks/evidence/windows-rc2-854da53-daily-scale-2026-12-30.json). The 513-day test verified bucket results covering 262,657 observations before and after restore. A late point replaced the dense day in 1.96 s (838,707 to 841,915 bytes). Point lookup took 19.88 ms. The interval requests took 1.21 s before and 1.38 s after restore.
- [Five-type calendar fixture](../../benchmarks/evidence/windows-rc2-854da53-calendar-history-2026-12-30.json). The 1-, 5- and 10-year float queries returned 12, 60 and 120 points in 49.66, 165.12 and 408.67 ms. Late backfill was visible before flush. Restore reconciled 2,649 observations including 2,048 extra unsigned points. Reproduce with `node benchmarks/calendar-history.mjs PATH_TO_EXE PRIVATE_DIRECTORY`. The 602 checkpoint segments in this fixture measure sparse history before daily consolidation.

## Audited 30 minutes on the revised Windows executable

**Passed on 30 December 2026.** The same Windows 11 host was connected to external power. The [binary](rc2.md#private-windows-build) is unchanged from the revised screens. The [capture](../../benchmarks/evidence/windows-rc2-854da53-half-2026-12-30.json) and [independent audit](../../benchmarks/evidence/windows-rc2-854da53-half-audit-2026-12-30.json) used checkout `2c534e5`, which adds documentation and evidence to the executable source `854da53`. Use the same unfiltered reference configuration and `half` stage. Recheck the pair without a running server using Node 26.

```sh
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc2-854da53-half-2026-12-30.json benchmarks/evidence/windows-rc2-854da53-half-audit-2026-12-30.json 30000
```

All 57,600,000 attempts were delivered. The service acknowledged 54,224,036 new observations inside the scheduled window (30,124.46/s), plus 964 after close and 3,375,000 duplicates. Scheduled ACK p50/p95/p99 were 32.59/47.66/62.12 ms. Raw, latest and aggregate p99 were 80.69/54.72/82.71 ms across 5,066 successful queries. There were no failed requests or maintenance errors. Physical expiry peaked at 40,067 pending rows, with a mean change of +1,428.77 and 5,263 remaining in the final sample. All limits passed. The earlier failed half hour used battery power. Changes in CPU time and latency cannot be attributed to the scheduling fix alone.

Server CPU was 1,376.36 s over 1,799.58 s of samples. Peak working set was 87,642,112 bytes. Minimum free space was 13,636,599,808 bytes. Physical I/O counters were unavailable. The online backup took 699.56 ms, its sample restore took 725.06 ms and native reopen took 87.18 ms. Independent verification reconciled the backup at 27,120,692 identities, including 457,567 visible rows. Final reconciliation covered 54,233,192 identities including the seed. Of these 53,800,318 were outside retention and 432,874 remained visible.

The isolated storage copy occupied 11,976,645 logical bytes before cleanup, 3,927,487 after draining and 2,598,434 after four compactions and revalidation. Settled space included 2,348,426 bytes of Parquet (5.43 bytes per retained observation), 249,856 bytes of catalogue, 48 bytes of WAL and a 104-byte witness. Total space was 6.00 logical bytes per retained observation under 15-second retention. The same allocation and workload limitations apply as above.

## Audited hour on the revised Windows executable

**Passed.** The 60-minute capture started on 30 December 2026 on external power. Offline verification finished on 31 December local time. Same native Windows foreground binary, hardware, driver settings, unfiltered batch route and rolling retention as the 30-minute repeat. Checkout `0d2c086` adds only evidence and documentation to the tested source since the preceding run. No local builds or test suites ran during either capture or independent replay. Documentation work took place during the hour's offline audit. The [capture](../../benchmarks/evidence/windows-rc2-854da53-hour-2026-12-30.json) and [audit](../../benchmarks/evidence/windows-rc2-854da53-hour-audit-2026-12-30.json) bind the executable and client trace digests. Recheck with the following command.

```sh
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc2-854da53-hour-2026-12-30.json benchmarks/evidence/windows-rc2-854da53-hour-audit-2026-12-30.json 30000
```

All 115,200,000 attempts were delivered. The service acknowledged 108,449,036 unique observations inside the scheduled window (30,124.73/s), with 964 more after close and 6,750,000 intentional retries. There were no unsent positions, drain submissions, unresolved transport outcomes, ingestion errors, query failures or reported maintenance errors. The service completed 714 compactions. Pending expiry peaked at 40,577 rows, changed by −267.92 between the first and last sample groups and ended at 5,404. The last sample showed 7,712 unarchived observations. Server CPU was 2,784.97 seconds over 3,599.90 seconds of samples, peak working set 92,434,432 bytes and minimum free space 13,804,937,216 bytes. Physical I/O counters were unavailable.

| Operation | Count | p50 ms | p95 ms | p99 ms |
|---|---:|---:|---:|---:|
| Scheduled batch to acknowledgement | 112,500 | 32.18 | 43.37 | 52.89 |
| Durable batch acknowledgement | 112,500 | 26.60 | 36.65 | 46.00 |
| Raw | 3,380 | 54.07 | 67.06 | 80.17 |
| Latest | 3,380 | 28.80 | 39.48 | 49.29 |
| Aggregate | 3,379 | 55.08 | 69.25 | 82.00 |

Online backup took 729.75 ms and its sample restore took 920.19 ms. Native reopen took 64.15 ms. The midpoint audit verified 54,234,156 identities and 468,429 visible rows. The final audit reconciled 108,458,192 identities including the seed. Of these 108,036,833 were outside retention and 421,359 remained visible. Reconciliation includes independent source reconstruction, retained values, timestamps, quality, retries, tag metadata and the midpoint commit prefix. Counts before the retention cutoff do not imply those rows are still available.

The isolated storage copy occupied 4,007,064 logical bytes before cleanup, 3,791,336 after draining and 2,526,484 after compaction and revalidation. Settled space included 2,276,476 bytes of Parquet (5.40 bytes per retained observation), 249,856 bytes of catalogue, 48 bytes of WAL and a 104-byte witness. Total space was 6.00 logical bytes per retained observation. Peak overlapping segment bytes during offline replacement were 4,245,417. These measurements cover the 15-second window on this workload only. Disk allocation, installed services, selective recording throughput, long retention, native Linux and device faults require separate evidence.

## One retained file over 1 GiB on the packaged server

[Windows evidence](../../benchmarks/evidence/windows-rc2-854da53-daily-text-2026-12-30.json) from 30 December 2026 UTC, 31 December local time. Same packaged server digest, reference machine and external power as the audited hour. Run `node benchmarks/daily-text.mjs PATH_TO_EXE PRIVATE_DIRECTORY` with a trusted binary and at least 12 GiB free on the result volume. Never use an installation directory. The opt-in fixture checks space before expensive operations and samples the actual volume every 250 ms. A breach of the reserve plus 320 MiB, or a failed space check, aborts the disposable workload. The large-file control session allows up to ten minutes per response. Server and sustained test deadlines are unchanged.

The first run encountered Windows access denied during consolidation under restricted filesystem permissions. No success record was saved. A fresh isolated run with hard link support completed. A deterministic xorshift32 generator (seed 1701) produces 16 KiB base64 text per event. Each checkpoint contains two batches of 240 readings, with two nanoseconds between source times. One additional late reading fills a gap in the same UTC day. Retention and filtering were off.

| Phase | Result |
|---|---|
| 186 checkpoints | 1,101,869,876 bytes in 27.56 s |
| Initial consolidated file | 1,101,515,403 bytes in 24.70 s |
| Late replacement | 89,281 rows, 1,101,527,766 bytes in 28.70 s |
| Input and replacement overlap | 2,203,060,775 bytes before collection |
| Writer peak working set | 91,439,104 bytes across 82 samples |
| Restart and restored open | 1.53 s and 1.59 s |
| Last-point query after restart and restore | 28.72 ms and 30.70 ms |
| Three-point retry after restart and restore | 5.25 s and 5.78 s |
| Offline backup and restore | 4.35 s and 6.31 s |
| Minimum free bytes including backup and restore | 10,319,671,296 |

The test verifies count, one active file, immediate late visibility, exact first, inserted and final events on both opens, replay without a changed storage snapshot and identical SHA-256 of the entire restored daily file. It does not independently compare every generated payload. The three-point batch spans the first and last groups. Its multi-second delay warrants investigation before assuming fast scattered retries. The single-row lookup and multi-point retry exercise different operations. All timings include local process protocol work. Synthetic high-entropy text is unsuitable for numeric storage sizing.
