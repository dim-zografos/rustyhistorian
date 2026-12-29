# ADR 0030 · Bound versioned queries by captured intervals

Engineering preview, 28 December 2026. Extends [ADR 0028](0028-native-only.md).

Two regression fixtures at 7d91fc7 reproduced rejection at 257 repeated corrections to one instant and 320 range starts split between the archive and the live journal. Increasing the old bound alone would grow a DataFusion predicate tree with one or more clauses per revision. Determining the winning starts also scanned all overlapping intervals per candidate.

Accept up to 4,096 intersecting masks per tag and captured LATEST query. Fetch at most one extra for overflow detection across both sources. Fail the complete request if over budget. ORIGINAL remains independently accessible. Resolving a very dense time point above this limit requires separate engineering. Narrowing a time range cannot always help.

Sort starts and the immediate successors of inclusive last timestamps. The maximum representable instant has no successor. Apply all edge changes at the same instant together and keep the greatest active commit position. Record only winner changes, including transitions to no active correction. Construction costs O(m log m) with at most 8,192 temporary edges per snapshot. Select by binary search per observation. Revision endpoints never synthesize raw values, even if an older interval again covers the time after a newer interval ends.

The recent time index and a private DataFusion scalar function use the same immutable selection. The function runs before sorting and limiting, with independent tag, timestamp, cursor and sequence predicates. With no masks, use the direct original-operation filter. This preserves the captured version through later commits, archiving and expiry. No persistence or authorization change. Verify against direct maximum selection, a full budget and one-over rejection, historical and live overlaps, i64::MAX, masked late data, pinned cuts and restart. Mixed revision density still needs profiling on both systems.
