# Local candidate status

30 December 2026. Development checkout based on the RC1 release. No new tag, remote change or distributed package. The server still has RC1 package metadata. The separate desktop workspace has a provisional RC2 version. Align versioned release inputs before packaging. Preserve the [RC1 qualification record](release/qualification.md) separately.

## Administration review

The owner selected a local native console without a browser or WebView, retained loopback HTTPS and requested a [workflow review before another interface change](design/desktop-administration.md). No charts, notification feed or permanent Disconnect action in the proposed design. The [first working Windows desktop](../desktop/README.md) still contains that action. The existing authenticated web assets remain available. No desktop credentials are provisioned automatically. Native Ubuntu execution and distribution of the client remain unverified.

## Windows engineering checks

- The catalogue growth regression passed with 1,000 additional tags and an independent 128 KiB WAL budget. The preflight reserve test refused a new write, preserved reads and replay, and allowed a fresh write on recovery. Physical device exhaustion is still open.
- 47 library and 8 binary tests ran at the capacity and retention stage. The subsequent engine integration suite passed 45 cases including a 513-day snapshot test, late publication, receipt replay, TLS, backup and recovery. A separate local HTTPS fixture read all 513 fragments across two pages. A two-tag HTTPS fixture verified ten years, one month, backup, restored cutoff and exact replay.
- Seven desktop unit tests passed. A Windows graphical capture and loopback mTLS probe used a synthetic operator identity. The probe rejected a remote host field, wrong CA, role denial and a mismatched key. This does not certify every UI operation. Both dependency graphs passed the local license policy. The local RustSec database reported existing chrono and chrono-tz maintenance warnings on the service.
- Recheck the full server workspace and all deployment targets for the final candidate. No installed-service changes, destructive host tests, new sustained throughput qualification or remote CI runs were performed.

## Sparse calendar fixture

Use Node 26 and `node benchmarks/calendar-history.mjs PATH_TO_NATIVE_DEBUG_BINARY RESULT_ROOT` with an existing private result directory and at least 1 GiB above the 8 GiB reserve. The temporary store is disposable. Save standard output outside it. See [the Windows debug observation](../benchmarks/evidence/windows-rc2-calendar-debug-2026-12-30.json) for the binary hash, host, sampled resources and timings. The server source matches the engine changes through 08b4f5a. The first verification compared JavaScript negative zero against signed integer zero. Correcting that synthetic expectation left the engine and serialized values unchanged.

A single probe over 2015–2024 monthly event dates returned 12, 60 and 120 float rows in 225, 823 and 1,622 ms respectively. It included all five types, 2,048 extra unsigned observations on one day and a late float, with expiry disabled. It restored and reconciled all 2,649 observations in 602 fragments. The late flush added 4,830 archive bytes. The closed store measured 3,166,610 logical bytes. Per-file overhead dominates this deliberately sparse workload. The initial monthly flush took 23.36 s. Sampling and local serialization were active. The timings are single debug observations. They provide no production throughput guarantee or daily-file rewrite measurement.

## Release blockers

The [capacity](adr/0038-capacity-retention.md) and [query windows](adr/0039-windowed-history.md) changes retain the fragment format. Consolidation into one indexed file per type and day, authenticated narrow row-group reads, a retained file over 1 GiB, durable recording policies, interval buckets, the unfiltered 30- and 60-minute mixed runs and the [production checklist](release/checklist.md) remain open. No implicit migration or production qualification.
