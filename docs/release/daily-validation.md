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
