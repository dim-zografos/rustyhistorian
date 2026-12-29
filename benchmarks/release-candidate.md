# 1.0.0-rc.1 • native Windows workload record

Foreground evidence only. Historical commit references identify earlier engineering builds. The synthetic records omit the vendor sizing estimate. Binary hashes and all measured counts are preserved. A successful screen cannot qualify a sustained rate. Use the same binary and configuration across selected runs. These are native foreground server measurements with loopback mutual TLS. No installed-SCM, Ubuntu or vendor performance result is implied.

## Reference configuration

- Windows 11 x64 10.0.26300, Ryzen 5 5500U, 12 logical CPUs, 7,896,100,864 bytes of RAM. Shared development machine. Rust 1.101.0 MSVC x64 release binary at eedeabe, SHA-256 `e37ea8ec8bafbc3e4313d7636a430fb2b9244adf138b93e4782014bc5ac64a8e`. Initial release harness f8f2ee4. Scheduled-latency repeat at 54b5054. Node 26.15.1. No service profiler. Local documentation, example and tooling checks can share this host. Repeat on dedicated hardware for release.
- Seed 1701, manufacturing mix, 1,000 tags, 8,192 seed rows, open loop, three collector connections, 1,024 attempts per batch, eight pending slot numbers in the initial trials and 32 in the revised generator. Original identity includes tag, source and event time. Count fresh receipts within the scheduled interval. Exclude intentional duplicates, transport retries and any work delivered only after the window.
- Archive every 500 ms, normal maintenance and compaction, 2 ms group window, 15 s event-time retention and 3 s late arrivals. One history client rotates raw, latest and aggregate every 350 ms. Sample operational status every 4 s. Back up halfway through. Verify journal choice, retained replay and native reopen after termination. A short rolling horizon exercises frequent expiry. It cannot represent multi-year cold history.
- Require at least 100 samples for each latency gate, acknowledgement p95/p99 at most 250/500 ms and each query mode p95/p99 at most 500/1,000 ms. Require successful delivery, active maintenance, no unaccounted errors, a bounded queue and stable archive, expiry and RSS under the [unchanged acceptance logic](harness/capacity.mjs). Independent [verification](harness/verify-trial.mjs) binds the capture and complete offline audit to the binary and client trace.
- Dedicated directory override `RUSTYHISTORIAN_BENCHMARK_DIR` must be an absolute non-root path. The tightly restricted live-set profile reserves 8 GiB plus 3 GiB working headroom, with a 1 GiB sampled lab ceiling and an earlier free-space stop at 10 GiB. Three 1 GiB allowances cover live, backup and restore pressure. At 32k × 15 s the nominal live input is 480k attempts before maintenance lag. A 512-byte budgeting factor gives about 246 MB per copy before overhead. The live-set estimate requires continuous health and space monitoring. Other profiles retain the conservative all-input preflight. Use an isolated volume.
- The storage sampler records logical file lengths, including retained backups, restores and artifacts in the lab. WAL includes the witness. Catalogue includes SQLite sidecars. Overlapping segment generations count as history. Peaks are non-simultaneous, may miss transient files and exclude physical allocation slack. The offline storage trial measures replacement overlap separately. Host free space includes other processes. Never equate recovered identities with retained rows.

## Reproduction

Run from the root with a matching release build. Set BIN to the native executable and OPENSSL to the local utility. Use fresh labels and preserve all results. Run stages sequentially. Review the preceding capture and audit before moving to the next sustained stage. The optional mixed stage repeats all tiers for 15 minutes each.

```sh
node scripts/qualify.mjs "$BIN" screen rc1-screen "$OPENSSL"
node scripts/qualify.mjs "$BIN" mixed rc1-mixed "$OPENSSL"
node scripts/qualify.mjs "$BIN" half rc1-half "$OPENSSL"
node scripts/qualify.mjs "$BIN" hour rc1-hour "$OPENSSL"
node scripts/qualify.mjs "$BIN" operations rc1-operations "$OPENSSL"
# Additional high-rate soak on a dedicated volume only
node scripts/qualify.mjs "$BIN" soak rc1-soak "$OPENSSL"
```

The 90-minute operations stage uses 3,200 offered/s, 3,000 unique/s target, 256 attempts per batch and 120 s retention. It models a few measurements per tag each second and more frequent small batch commits per observation. Its rolling horizon has 384,000 nominal positions and 67,500 scheduled batches, both under the one-hour 32k profile. Keep the 3 GiB budget and the same early stops only for this exact configuration. All other 90-minute configurations, including the additional 32k soak, use the conservative full-volume estimate. Further operational testing should include longer retention, late corrections and realistic cold histories. A short diagnostic is never sufficient. Keep raw labs private. The audited captures below can be rechecked without running a service by supplying the matrix, the matching audit and the target to `node benchmarks/harness/verify-trial.mjs`.

## Fresh diagnostic windows, 29 December 2026

| Unique target/s | Offered/s | Scheduled | Unique durable | Intentional replays | In-window unique/s | Ack p95 ms | Peak sampled lab bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|
| [10,000](evidence/windows-rc1-10k-screen-2026-12-29.json) | 10,800 | 972,000 | 915,047 | 56,953 | 10,164.84 | 36.15 | 7,875,395 |
| [20,000](evidence/windows-rc1-20k-screen-2026-12-29.json) | 21,400 | 1,926,000 | 1,813,149 | 112,851 | 20,146.10 | 37.28 | 25,657,608 |
| [30,000](evidence/windows-rc1-30k-screen-2026-12-29.json) | 32,000 | 2,880,000 | 2,711,250 | 168,750 | 30,125.00 | 37.67 | 38,044,928 |

Each 90 s test delivered all positions with zero drain submissions and no reported ingestion or query failures. Online capture and sample restore passed. All three explicitly failed the minimum-duration and latency sample-count screens. There were 84–85 successful requests per query mode at the top tier. Full audit is reserved for sustained runs. No qualification is claimed from this table.

## First 30-minute attempt

[Timed capture](evidence/windows-rc1-half-2026-12-29.json) at 32,000 offered/s. **Failed delivery.** Of 57,600,000 positions the client submitted 57,585,664. There were 54,211,504 fresh acknowledgements and 3,374,160 replays. 54,210,540 fresh acknowledgements arrived within the interval (30,116.97/s). Recovery counted 54,219,696 identities including 8,192 seed rows. The listener reported no ingestion, query or maintenance errors. The 432.88 ms online backup started at 900.005 s. It did not coincide with either group of omissions.

Fourteen slots overflowed before dispatch. The client trace missed 17900–17904, 17908, 17919–17920 and 54515–54520. The first loss was due at 572.800 s, the last at 1744.640 s. The eight-number queue represented 256 ms at one batch every 32 ms. Observed maximum generation and dispatch lag was 456.99 ms. Acknowledgements p50/p95/p99 were 20.25/41.57/65.12 ms with a 546.98 ms maximum. The maximum wait before response headers was 545.00 ms. No transport retry was recorded. The trace establishes client overflow but cannot isolate server, storage or OS scheduling as the cause of the longest wait. A dependency audit ran around the first event. This is not a causal attribution.

For the next attempt reserve 32 integer slot numbers (1.024 s at this offered rate). This changes the workload generator only. It still encodes at dispatch, schedules independently, counts overflow, forbids post-window submissions and preserves the in-window rate and backlog gates. Measure scheduled-to-receipt latency separately from sent-to-receipt latency. Require both p95 ≤ 250 ms and p99 ≤ 500 ms with matching sample counts. Retain up to 64 slow schedule observations to distinguish dispatch, generation and response delay. No change to historian capacity, durability or query work.

The [first offline audit](evidence/windows-rc1-half-audit-2026-12-29.json) confirmed 54,219,696 identities. It verified 431,440 retained rows and 53,788,256 below the cutoff. The final footprint was 3,736,493 logical bytes. Both delivery and client-slot coverage failed. A successful replay of the accepted subset cannot erase those omissions.

## 30-minute repeat at 54b5054

**Passed the local foreground trial and independent recovery audit.** [Matrix](evidence/windows-rc1-half-repeat-2026-12-29.json) · [Audit](evidence/windows-rc1-half-repeat-audit-2026-12-29.json). The same executable acknowledged 54,225,000 unique observations in 1,800 s and 3,375,000 duplicates. Every one of the 57,600,000 scheduled positions was sent. No unresolved replies, transport resets or drain submissions. In-window rate was 30,125 unique durable/s. Peak sender occupancy was two of 32 slots. The earlier pause did not recur, so this is not proof of causality or a maximum sustainable rate.

| Measurement | Count | p50 ms | p95 ms | p99 ms |
|---|---:|---:|---:|---:|
| Dispatch to receipt | 56,250 | 20.25 | 38.34 | 57.83 |
| Scheduled to receipt | 56,250 | 27.99 | 45.02 | 66.06 |
| Raw | 1,689 | 53.61 | 69.37 | 95.82 |
| Latest | 1,689 | 27.18 | 39.25 | 63.28 |
| Aggregate | 1,688 | 54.56 | 69.91 | 93.63 |

All 5,066 requests succeeded alongside 285 live compactions, active expiry and online backup. The service used 1,105.84 CPU seconds, with a sampled peak RSS of 86,966,272 bytes. Last-fifth versus first-fifth mean changes were +131.45 unarchived, +46.24 awaiting expiry, −0.023 queued batches and +8,505,158 RSS bytes. Reopen took 89.72 ms. Online backup took 534.35 ms and the sample restore 605.47 ms. Offline the backup replay verified 27,120,692 identities including 474,061 visible rows. Final replay verified 54,233,192 identities including the seed. Of these 53,800,812 fell below the cutoff, leaving 432,380 retained observations. The audit repeated after cleanup, archive and compaction.

| Storage measure | Logical bytes |
|---|---:|
| Maximum sampled total lab | 36,353,523 |
| Independent peaks for WAL, segments, catalogue | 10,319,672 / 4,779,124 / 2,429,320 |
| Independent peaks for backup, restore, artifacts | 10,382,087 / 10,381,456 / 3,761,533 |
| Recovered state before maintenance | 11,828,447 |
| State after archive and reclamation | 3,838,892 |
| Settled state after 11 offline compactions | 3,758,174 |
| Active Parquet / catalogue / WAL header / witness | 3,532,742 / 225,280 / 48 / 104 |
| Largest offline candidate / overlapping generation bytes | 26,415 / 3,639,875 |

The offline copy removed seven unreferenced files totaling 96,513 bytes. Both visible counts and retained VTQ were rechecked. Settled Parquet was 8.17 bytes per retained observation and the entire logical database 8.69. Minimum free space recorded was 12,267,839,488 bytes. These measurements do not count filesystem block allocation or show an upper bound on unsampled transient usage.

```sh
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc1-half-repeat-2026-12-29.json benchmarks/evidence/windows-rc1-half-repeat-audit-2026-12-29.json 30000
```

## Interrupted one-hour attempt

The first hour started at approximately 08:17 local time on 29 December 2026. A session interruption ended the load around 09:02. The midpoint package and state survived. No final client trace or matrix was produced. Do not infer throughput, delivery or a successful qualification from this attempt.

The [separate interruption inspection](evidence/windows-rc1-hour-interrupted-2026-12-29.json) used [a disposable clone](../tests/interrupted-release.mjs). It checked that all source file digests remained unchanged. The online package restored with 471,350 visible rows and 54,233,192 cumulative identities. The interrupted store reopened with 81,757,320 cumulative identities, 470,089 not yet physically removed and 446,032 visible. Another 24,057 were already below the cutoff and awaiting reclamation. Two process starts produced identical ORIGINAL and LATEST digests for this process-only workload. The reader checked 1,000 tag definitions, timestamps, quality and values against the generator with separate seed and live clock origins inferred from surviving data. One retained retry per open had the same position and receipt time. The missing client trace precludes a delivery or lost-acknowledgement verdict. No interrupted result enters the sustained acceptance gate.

## One-hour repeat at 54b5054

[Matrix](evidence/windows-rc1-hour-repeat-2026-12-29.json). In 3,600 seconds at 32,000 offered/s all 115,200,000 positions were submitted. All 108,450,000 fresh acknowledgements arrived within the interval (30,125/s) and 6,750,000 were intentional replays. No client overflow, refused work, transport resets or drain submissions. Peak queue occupancy was 17 of 32 integer slots. The release executable's digest matches both 30-minute trials. No profiling or build was active during the timed window.

| Measurement | Count | p50 ms | p95 ms | p99 ms | Maximum ms |
|---|---:|---:|---:|---:|---:|
| Dispatch to receipt | 112,500 | 36.51 | 82.43 | 128.20 | 537.72 |
| Scheduled to receipt | 112,500 | 42.39 | 95.21 | 139.39 | 647.24 |
| Raw | 3,374 | 112.71 | 178.25 | 230.44 | 645.48 |
| Latest | 3,374 | 68.80 | 128.65 | 178.11 | 452.75 |
| Aggregate | 3,373 | 116.26 | 177.93 | 238.63 | 490.99 |

All 10,121 historical requests succeeded. Scheduled latency reached at least 250 ms on 81 batches. The sample maxima exceed some percentile thresholds. Keep the distinction between an observed percentile and a hard response deadline. Last-versus-first fifth mean changes were +33.82 unarchived, −1,424.12 awaiting expiry, −0.041 queued batches and +9,073,095 RSS bytes. Service CPU usage totaled 4,285.08 seconds and peak sampled RSS was 94,306,304 bytes. CPU cost per second and latency increased compared with the half-hour repeat. These runs do not isolate the cause. The process reported 671 compactions, no maintenance errors, 704.99 ms for the online capture and 774.52 ms for the sample restore. Reopen took 171.27 ms.

The largest sampled lab size was 25,952,590 logical bytes. Independent sampled maxima were WAL 10,417,651, Parquet 6,068,707, catalogue 2,466,256, backup 7,209,922, restore 7,209,292 and harness files 7,555,284 bytes. Minimum free space recorded was 15,138,258,944 bytes.

**Passed the local foreground trial and independent recovery audit.** The [offline replay](evidence/windows-rc1-hour-repeat-audit-2026-12-29.json) checked 54,233,192 identities and 458,764 retained VTQ rows at the midpoint. The final cut reconciled 108,458,192 identities including the seed. Of these 108,055,872 were below the retention cutoff, leaving 402,320 visible. The windows are intentionally short. Expired identities cannot be used to divide the cost of the retained database.

The reopened state occupied 3,978,092 logical bytes. After 46 expiry steps it occupied 3,733,427 bytes. After 27 offline compactions and 93,536 rewritten rows the total was 3,521,829 bytes. This includes 3,271,821 Parquet, 249,856 catalogue, 48 WAL header and 104 witness bytes. The largest replacement was 31,552 bytes and peak overlapping segment generations held 3,503,506 bytes in this offline trial. The second complete replay matched the retained rows, metadata, retry and expiry accounting. Settled cost was 8.13 Parquet and 8.75 total logical bytes per retained observation. These measurements do not include external backup copies in the settled cost.

```sh
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc1-hour-repeat-2026-12-29.json benchmarks/evidence/windows-rc1-hour-repeat-audit-2026-12-29.json 30000
```

The timing and audit steps used the same executable. The audit revision differs because new tests, documentation and a separate operational workload were committed after the timed run. The independent clean build and interruption inspection started only after the timed window. Do not use the duration of this concurrent offline replay as a restart metric.

## 90-minute operating trial on the remapped package

The [timed run](evidence/windows-rc1-operations-2026-12-29.json) used 7285a70 on the same host with the remapped Windows payload, executable SHA-256 `d280afaa8890ccb491828ed166d37a7a14ea3593acac57a85db133693bc88ef6`. This is a different executable digest from the high-rate reference above. The operations profile targets 3,000 new durable observations/s with two minutes of retention. The service ran in the foreground. All 17,280,000 offered positions were sent in 67,500 batches over 5,400 seconds. 16,267,500 new acknowledgements arrived within the window, or 3,012.5/s. There were 1,012,500 intentional repeats, no resets, ambiguous outcomes, omissions, overflows or drain submissions. The client used at most three of 32 pending slots.

| Operation | Count | p50 ms | p95 ms | p99 ms | Maximum ms |
|---|---:|---:|---:|---:|---:|
| Dispatch to durable acknowledgement | 67,500 | 18.57 | 32.23 | 68.29 | 447.69 |
| Schedule to durable acknowledgement | 67,500 | 26.99 | 41.41 | 77.13 | 460.56 |
| Raw | 5,033 | 178.00 | 207.70 | 242.00 | 506.27 |
| Latest | 5,033 | 92.93 | 188.15 | 211.65 | 477.58 |
| Aggregate | 5,032 | 180.59 | 208.78 | 243.48 | 467.90 |

The service used 4,109.52 CPU seconds and peaked at 61,378,560 sampled RSS bytes. Last versus first fifth means changed by +6,358,787 RSS bytes, +72.21 unarchived, −26.82 awaiting expiry and zero queued batches. Sample maxima were 1,928 unarchived, 2,697 awaiting expiry and one queued batch. All 15,098 queries succeeded. The engine reported 1,069 compactions, 1,097,494 compacted observations and no maintenance errors. Midpoint capture took 1,495.22 ms, sample restore 1,929.90 ms and final reopen 185.39 ms.

The largest sampled lab size was 30,314,981 logical bytes. Independent sampled maxima were WAL 2,504,111, Parquet 8,457,675, catalogue 2,720,376, backup 8,659,089, restore 8,658,462 and harness files 4,515,280 bytes. Minimum volume free space was 10,833,412,096 bytes. The sample includes other activity on the volume. File lengths exclude allocation slack.

**First audit failed after a successful timed window.** The original mixed-age synthetic seed was correctly rejected as outside retention. Replaying only its surviving rows in one new request exceeded the historical identity file budget. At the midpoint cut, 255 retained positions from seed sequence 5 spanned 669.73 seconds and selected 958 of 966 segments by tag and time bounds. The engine refuses more than 512. The 120-second lower retention horizon does not exclude future-dated seed values. A client backfilling widely separated timestamps should bound the time range per request.

The [audit fix](harness/audit-cut.mjs) at 0bdbaec only bisects a partially expired historical seed subset on this specific file-budget error. It checks the original mixed request's expiry rejection first, sends probes serially to disposable restores, rejoins replies in order and verifies every original position, reception time and retained VTQ. It never splits a timed submission or live retry, accepts a newly inserted row or changes runtime thresholds. Other errors and unsplittable inputs still fail. Re-audit used the original trace and backups, without a new timed run.

**Passed after offline re-audit.** [The evidence](evidence/windows-rc1-operations-audit-2026-12-29.json) records four subdivisions, all in midpoint seed sequence 5. No other probes needed subdivision. The backup matched 8,141,942 identities and all 363,121 visible rows. Final recovery matched 16,275,692 identities including the seed. Of these 15,916,687 had fallen below the time cutoff, leaving 359,005 visible observations. Replay after settlement also matched.

Storage at reopening totaled 8,482,150 logical bytes (23.63 per visible observation), with 960 active segments. After 25 expiry steps it occupied 8,419,866 bytes. Another 758 offline compactions rewrote 1,539,257 rows. The largest replacement was 34,821 bytes with up to 7,954,722 overlapping segment bytes. Settled size was 3,798,125 bytes including 3,322,837 Parquet, 475,136 catalogue, a 48-byte WAL header and a 104-byte witness. This is 9.26 archived and 10.58 total logical bytes per retained observation. Capacity planning must account for the higher operating footprint and work needed to reach this compacted state. This profile does not qualify unrestricted historical lookups or long retention.

```sh
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc1-operations-2026-12-29.json benchmarks/evidence/windows-rc1-operations-audit-2026-12-29.json 3000
```

## Remapped Windows package qualification

All records in this section use the native release executable `d280afaa8890ccb491828ed166d37a7a14ea3593acac57a85db133693bc88ef6` on the same Windows 11 reference machine. The package at e782fa5 contains that exact executable in the MSI and portable ZIP. Runtime sources and the contract are unchanged. The high-rate profile retains the original seed, mixed signals, 32 scheduled slots, 1,024 attempts per batch, 15-second horizon, late arrivals, 2 ms groups, 500 ms archive tick, backup at half-time and 8 GiB reserve. No builds during timed runs.

### Diagnostic series at 7fdb871

| Target | Offered/s | First measured unique/s | Repeat unique/s | Late submissions, first / repeat |
|---|---:|---:|---:|---:|
| 10,000 | 10,800 | [10,164.84](evidence/windows-rc1-package-screen-10k-2026-12-29.json) | [10,164.84](evidence/windows-rc1-package-screen-repeat-10k-2026-12-29.json) | 0 / 0 |
| 20,000 | 21,400 | [20,146.10](evidence/windows-rc1-package-screen-20k-2026-12-29.json) | [20,146.10](evidence/windows-rc1-package-screen-repeat-20k-2026-12-29.json) | 0 / 0 |
| 30,000 | 32,000 | [30,119.64](evidence/windows-rc1-package-screen-30k-2026-12-29.json) | [30,119.64](evidence/windows-rc1-package-screen-repeat-30k-2026-12-29.json) | 512 / 0 |

All six 90-second windows lacked the duration and per-mode sample counts needed to qualify. The first 30k diagnostic also **failed delivery**. The final partial batch was submitted during drain. On repeat, all requests were dispatched inside the window. An acknowledgement after the deadline never enters the numerator, even when submitted on time.

### Half hour at 7fdb871

[Timed capture](evidence/windows-rc1-package-half-2026-12-29.json) and [offline audit](evidence/windows-rc1-package-half-audit-2026-12-29.json) passed. Of 57,600,000 positions offered, 3,375,000 were intentional repeats. Of 54,225,000 unique acknowledgements, 54,224,036 arrived in time for **30,124.46 new durable/s**. All 56,250 batches were sent inside the window with no resets, ambiguity, omission or overflow. All 5,065 queries succeeded. The client used at most 2 of 32 pending slots.

| Metric | p50 ms | p95 ms | p99 ms | Maximum ms |
|---|---:|---:|---:|---:|
| Dispatch to acknowledgement | 20.35 | 38.82 | 59.64 | 132.40 |
| Schedule to acknowledgement | 28.20 | 45.36 | 67.50 | 142.03 |
| Raw | 53.84 | 68.90 | 96.39 | 117.02 |
| Latest | 27.42 | 39.67 | 68.37 | 91.53 |
| Aggregate | 55.15 | 70.34 | 103.14 | 136.42 |

Service CPU 1,141.95 seconds, peak sampled RSS 89,759,744 bytes, 287 online compactions, no maintenance errors, 492.13 ms online backup, 469.58 ms sample restore and 105.03 ms reopen. Peak sampled lab size 27,820,615 logical bytes. Free space stayed at or above 12,926,078,976 bytes. Mean unarchived work changed by −32.86 rows and pending expiry by +1,308.34 across the outer fifths.

The audit matched 27,120,692 identities with 452,001 retained rows at backup. On reopen it accounted for 54,233,192 identities including the seed, 53,795,448 before the cutoff and 437,744 visible. Reopened bytes totaled 4,193,666. Cleanup on the disposable clone found one unpublished 26,384-byte orphan. After 44 expiry passes and 10 offline compactions the verified copy occupied 3,796,671 bytes including 3,571,239 Parquet, 225,280 catalogue and 152 combined WAL and witness. Settled cost was **8.16 Parquet and 8.67 total logical bytes per retained observation**.

### Interrupted package hour

The earlier stop left no complete client trace. It **does not qualify**. The [recovery-only record](evidence/windows-rc1-package-hour-interrupted-2026-12-29.json) comes from `tests/interrupted-release.mjs` with the packaged executable and lab `mixed-win32-Uo9YMX`. On isolated copies, 470,293 visible rows at backup and 451,084 at reopen matched the surviving synthetic history in ORIGINAL and LATEST. The source and backup hashes stayed unchanged. The count of 80,072,248 identities cannot establish which client requests were acknowledged.

### One hour at b9229aa

The [fresh timed capture](evidence/windows-rc1-package-hour-2026-12-29.json) passed with the same executable, host and configuration as the half hour except for duration and halfway backup time. All 115,200,000 positions at 32,000/s were dispatched within 3,600 seconds. Of 108,450,000 new durable observations, **108,449,036** qualified, or **30,124.73/s**. The final 964 late acknowledgements and 6,750,000 intentional duplicates contributed zero to the rate. No unresolved ingest failures, drain submissions, omitted slots, overflow, transport resets or ambiguous outcomes. Peak queue use reached 28 of 32 slots. All 10,125 historical requests succeeded. Each mode contributed 3,375 samples.

| Metric | p50 ms | p95 ms | p99 ms | Maximum ms |
|---|---:|---:|---:|---:|
| Dispatch to acknowledgement | 35.78 | 83.02 | 130.33 | 956.79 |
| Schedule to acknowledgement | 41.05 | 96.35 | 143.12 | 965.83 |
| Raw | 111.88 | 179.68 | 240.82 | 390.64 |
| Latest | 68.52 | 126.60 | 181.26 | 265.69 |
| Aggregate | 117.15 | 179.31 | 238.15 | 958.18 |

The tail and queue peak were higher than during the half hour. The percentile gates held. Live checks cover returned tag, range and ordering where applicable, plus aggregate bounds and finite results. Numerical correctness of every live aggregate was not independently recomputed. The offline checks below compare retained values, timestamps and quality.

- Service CPU 4,252.92 seconds, peak sampled RSS 99,852,288 bytes. There were 661 live compactions covering 2,238,814 observations, with zero archive or maintenance errors. Sampled peaks were 39,524 unarchived rows and 62,941 pending expiry. Changes in mean levels from first to last fifth were +180.40 unarchived rows, −2,301.57 pending expiry, −0.0643 queued batches and +15,628,468 RSS bytes. These pass the stated limits for this interval.
- Peak sampled logical lab size 27,865,869 bytes. Independent peaks in bytes were WAL 10,314,420, history 6,688,076, catalogue 2,466,208, backup 8,125,567, restore 8,124,936 and other artifacts 7,555,288. Do not sum these peaks or infer physical write amplification. Minimum free space 12,754,173,952 bytes. The 8 GiB reserve held.
- Midpoint online backup 883.97 ms, sample restore 865.59 ms, final reopen 147.66 ms. The [offline audit](evidence/windows-rc1-package-hour-audit-2026-12-29.json) at 10dfcb5 matched 54,233,192 identities and 470,124 visible observations at backup. On reopen it accounted for 108,458,192 identities including the 8,192 seed rows. Of those, 108,053,500 expired by policy and 404,692 remained visible. No acknowledged loss detected. Independent replay time is excluded from restart latency.
- The reopened copy occupied 4,060,078 logical bytes. After 44 expiry passes it used 3,728,156 bytes. Another 21 offline compactions rewrote 76,172 observations with a peak 32,588-byte candidate, 42,870 retired input bytes and 3,497,696 overlapping segment bytes. Settled size was 3,559,575 bytes including 3,301,375 Parquet, 258,048 catalogue, 48 WAL and 104 witness. This is **8.16 Parquet and 8.80 total logical bytes per retained observation** for this specific mixed signal profile and retention window.

Recheck the stored pair without starting a workload. Repeat the timed stage only if a relevant change invalidates this evidence.

```sh
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc1-package-hour-2026-12-29.json benchmarks/evidence/windows-rc1-package-hour-audit-2026-12-29.json 30000
```

## Branded Windows foreground qualification

The fresh run used build 2a6f1d8, SHA-256 `b5329782522db6d4a6c072f158df9f7ef875c650e2c900db7398d88b1922f1b2`, with the harness at fcd5ad0. The dates in the evidence names are the start dates. The hour crossed local midnight. The Windows 11 x64 foreground binary and the hosted installation builds have different digests. Both timed windows used the original reference host and the revised 32-slot profile above. Native WAL, synchronized witness, strict visibility, no warmup, no service profiler, open loop, seed 1701, 1,000 tags, 8,192 seed records, batches of 1,024 attempts, 2 ms group window, 500 ms archive interval, 15 s event-time retention and 3 s late arrivals. Loopback mTLS ran alongside rotating historical queries, archive, expiry, compaction, telemetry and an online midpoint backup.

The host remained shared. Light source checks, repository work and a small MSVC path probe overlapped the campaign. Full package builds ran on separate hosted machines. The local Rust workspace tests started after the measured hour. These results include client scheduling and are specific to this workload. No cold-history or physical durability claim follows.

The 90 s [10k](evidence/windows-rc1-branded-screen-10k-2026-12-29.json), [20k](evidence/windows-rc1-branded-screen-20k-2026-12-29.json) and [30k](evidence/windows-rc1-branded-screen-30k-2026-12-29.json) diagnostic screens passed delivery at 10,164.8, 20,146.1 and 30,119.6 new durable observations/s. The duration and query sample counts were insufficient for sustained qualification.

| Measured interval | Offered | Intentional repeats | New durable within window | Delivered after window | Successful queries | Scheduled ACK p50 / p95 / p99 ms |
|---|---:|---:|---:|---:|---:|---|
| [30 minutes](evidence/windows-rc1-branded-half-2026-12-29.json) | 57,600,000 | 3,375,000 | 54,225,000 | 0 | 5,067 | 28.78 / 55.09 / 86.72 |
| [60 minutes](evidence/windows-rc1-branded-hour-2026-12-29.json) | 115,200,000 | 6,750,000 | 108,450,000 | 0 | 10,133 | 28.24 / 49.18 / 78.71 |

Both windows achieved 30,125.00 new durable observations/s at 32,000 offered positions/s with no unsubmitted or drain-submitted rows, ambiguous identities, reported query or ingestion errors. Replaying a known observation contributed no new throughput.

| Interval | Durable ACK p50 / p95 / p99 ms | Raw p99 | Latest p99 | Aggregate p99 | Server CPU seconds | Peak sampled RSS bytes | Minimum free bytes |
|---|---|---:|---:|---:|---:|---:|---:|
| 30 min | 20.47 / 48.69 / 78.73 | 142.39 ms | 102.47 ms | 139.42 ms | 1,389.92 | 89,292,800 | 12,300,578,816 |
| 60 min | 20.35 / 41.03 / 70.82 | 131.18 ms | 95.45 ms | 134.41 ms | 2,606.50 | 89,305,088 | 12,278,521,856 |

Average queued batches changed by −0.080 and −0.011 from the first to last fifth. Corresponding changes in unarchived rows were +1,330 and +331 and pending expiry −240 and +113, within the defined limits. Backup times were 539.18 and 564.15 ms, sample restores 588.48 and 611.33 ms, native reopen 96.52 and 92.38 ms. The offline checks are separate from restart time.

The [30-minute audit](evidence/windows-rc1-branded-half-audit-2026-12-29.json) matched the 27,120,692-identity backup. Reopen accounted for 54,233,192 identities including the seed. Of these, 53,804,674 expired and 428,518 remained visible. Logical state went from 4,199,861 to 3,884,276 to 3,698,017 bytes after expiry and compaction. Parquet used 3,472,585 bytes, SQLite 225,280, WAL 48 and witness 104. This is 8.10 Parquet and 8.63 total logical bytes per retained observation. Peak candidate during offline compaction was 29,133 bytes.

The first independent **hourly audit stopped** at the space guard after the timed window. During overlapping local Rust verification the Windows page file grew and free space fell below 8 GiB. Keep builds and all other space-intensive work out of the entire audit interval. The timed client trace, original store and midpoint backup were preserved. Do not equate the completed timed window with a passed recovery audit.

With space restored, a new isolated [hourly audit](evidence/windows-rc1-branded-hour-audit-2026-12-29.json) used the original trace and executable. No second timed run was needed. It verified the 54,233,192-identity midpoint with 453,867 visible rows. Final recovery accounted for 108,458,192 identities including the seed. Of these, 108,037,390 had expired and 420,802 were retained. No acknowledged loss was detected. Logical state went from 3,958,780 bytes on reopen to 3,794,230 after draining and 3,631,678 after compaction. Parquet used 3,402,150 bytes, catalogue 229,376, WAL 48 and witness 104. This is **8.08 Parquet and 8.63 total logical bytes per retained observation**. Twenty offline compactions rewrote 77,537 rows with a peak 26,654-byte candidate and 3,586,497 overlapping segment bytes. The entire timed lab peaked at a sampled 28,793,157 logical bytes. These logical lengths exclude filesystem allocation slack.

Recheck the stored results without starting another workload.

```sh
node --test benchmarks/harness/branded.test.mjs
node benchmarks/harness/verify-trial.mjs benchmarks/evidence/windows-rc1-branded-hour-2026-12-29.json benchmarks/evidence/windows-rc1-branded-hour-audit-2026-12-29.json 30000
```
