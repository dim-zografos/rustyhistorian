# ADR 0029 · Bounded versioned numeric calculations

Engineering preview, 28 December 2026. Extends [sample aggregates](../design/api-v2.md#comparing-and-calculating) and [versioned history](0028-native-only.md).

## Decision

Use one captured, bounded effective raw sequence per numeric calculation. Resolve version and revision visibility before selecting anchors. When multiple original occurrences have the same timestamp use the greatest commit position for a calculation, including when it is Bad. Raw and arithmetic aggregates still include all selected occurrences. An explicit maximum gap or hold age in positive nanoseconds bounds context. Charge the complete contextual scan against max_samples, including invalid observations. Return a query error on exhaustion. Never replace unavailable data with a calculated value.

- Interpolated returns one requested instant. Consult immediate anchors within one maximum gap in each direction, clipped at retention. Return the effective observation on exact match, preserving all provenance. Interpolate only between present Good numeric neighbors separated by at most max_gap_ns. Missing or excessively separated bounds yield Missing. Present but unusable anchors yield Invalid. No extrapolation or skipping invalid neighbors.
- Time weighted returns one bucket over a finite [start, end). Include possible prior support up to max_hold_ns, clipped at retention. Each selected anchor governs a step until the next event or maximum age, whichever comes first. The same clipping applies to invalid anchors. Return Good covered, invalid and uncovered nanoseconds separately. Divide only by covered duration, with Partial for incomplete positive coverage. With no Good coverage return Invalid if unusable observations occupy time, otherwise Missing.
- Revision endpoints mask stored samples. They do not create an observation that restores an earlier value when a replacement ends. These explicit calculation modes operate on the selected anchor sequence. Changing one anchor can change adjacent derived values. Request ORIGINAL to calculate the unchanged source sequence. No other mode gains implicit hold or interpolation.
- Multiply exact integer or binary64 units by integer nanosecond weights, sum without intermediate float rounding and round once to binary64, nearest with ties to even. Differences fit u64 across the full signed timestamp range. No normalized timestamps, synthetic observations or derived writes enter the WAL. Only the exact observed row preserves a signed zero or a full-width integer payload.

## Consequences

Tags of Boolean or text type are rejected. Requests before retention fail. A context extending past the available retained history can leave uncovered duration. No second query or implicit fetch from a different frontier is allowed. A single calculation does not provide a regular grid, incremental streaming aggregate, integral or vendor parity. Advertise the limits to clients. Verify a pinned snapshot while revisions publish, invalid anchors and gaps, ties, extreme timestamps, opposite binary64 extremes and the worked industrial example in [retrieval](../design/api-v2.md#reading-a-version).
