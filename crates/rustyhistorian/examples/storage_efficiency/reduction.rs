// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Offline source-side model only. The measured native store receives every row.
use super::{Json, NewEvent, QualityClass, ROWS, TAGS, Value, event, json};

const THRESHOLD: f64 = 0.125;
const HEARTBEAT: usize = 32;

fn value(sample: &NewEvent) -> f64 {
    match sample.value.as_ref() {
        Some(Value::Float(x)) if x.is_finite() => *x,
        _ => unreachable!("only the ordered finite numeric fixture is supported"),
    }
}

fn should_emit(last: &NewEvent, next: &NewEvent, elapsed: usize) -> bool {
    last.quality != next.quality
        || next.quality.class != QualityClass::Good
        || elapsed >= HEARTBEAT
        || (value(next) - value(last)).abs() >= THRESHOLD
}

pub(super) fn compare(signal: &str) -> Json {
    let ticks = ROWS / TAGS;
    let mut quality = 0;
    let mut changes = 0;
    let mut forced = 0;
    let mut gap = 0;
    let mut error = 0.0_f64;
    let mut emitted = TAGS;
    for tag in 0..TAGS {
        let mut last = event(signal, tag);
        let mut at = 0;
        for tick in 1..ticks {
            let next = event(signal, tick * TAGS + tag);
            let elapsed = tick - at;
            let difference = (value(&next) - value(&last)).abs();
            if tick + 1 == ticks || should_emit(&last, &next, elapsed) {
                if next.quality != last.quality {
                    quality += 1;
                } else if difference >= THRESHOLD {
                    changes += 1;
                } else {
                    forced += 1;
                }
                emitted += 1;
                gap = gap.max(elapsed);
                last = next;
                at = tick;
            } else {
                assert_eq!(next.quality, last.quality);
                error = error.max(difference);
            }
        }
    }
    assert!(error < THRESHOLD && gap <= HEARTBEAT);
    assert_eq!(emitted, TAGS + quality + changes + forced);
    json!({ "threshold": THRESHOLD, "heartbeatTicks": HEARTBEAT, "emitted": emitted,
        "omitted": ROWS - emitted, "firstReports": TAGS, "qualityTransitions": quality,
        "valueReports": changes, "forcedReports": forced,
        "maximumGapTicks": gap, "maximumHeldError": error })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_values_still_preserve_quality_changes_and_bounded_gaps() {
        let report = compare("constant");
        assert_eq!(report["qualityTransitions"], 17 * 32);
        assert_eq!(report["valueReports"], 0);
        assert_eq!(report["maximumGapTicks"], 32);
        assert_eq!(report["maximumHeldError"], 0.0);
    }

    #[test]
    fn threshold_uses_last_report_and_keeps_source_status_changes() {
        let a = event("constant", 32);
        let mut b = a.clone();
        assert_eq!(a.quality.class, QualityClass::Good);
        b.quality.original.as_mut().unwrap().code = 9;
        assert!(should_emit(&a, &b, 1));
        assert!(should_emit(&a, &a, 32));
        assert!(!should_emit(&a, &event("slow", 32 * 32), 1));
        assert!(should_emit(&a, &event("slow", 64 * 32), 2));
    }
}
