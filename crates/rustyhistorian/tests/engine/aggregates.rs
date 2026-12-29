// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use rustyhistorian::{
    AggregateStatus, Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, SourceId,
    SourceTime, TagDefinition, TagId, TimeRange, Value, ValueKind,
};

const SOURCE: SourceId = SourceId(1);
const TAG: TagId = TagId(2);
const RANGE: TimeRange = TimeRange {
    start_ns: 0,
    end_ns: Some(10),
};

fn setup(path: &std::path::Path, kind: ValueKind) -> Engine {
    let mut engine = Engine::initialize(path, Limits::default()).unwrap();
    engine.register_source(SOURCE, 1).unwrap();
    engine
        .register_tag(TagDefinition {
            id: TAG,
            source: SOURCE,
            kind,
        })
        .unwrap();
    engine
}

fn sample(id: &str, time: i64, value: Option<Value>, class: QualityClass) -> NewEvent {
    NewEvent {
        tag: TAG,
        event_id: id.into(),
        event_time: SourceTime {
            unix_nanos: time,
            precision: 9,
            offset_minutes: None,
        },
        value,
        quality: Quality {
            class,
            original: None,
        },
    }
}

fn write(engine: &mut Engine, events: Vec<NewEvent>) {
    engine
        .import_original(Batch {
            source: SOURCE,
            epoch: 1,
            events,
        })
        .unwrap();
}

#[test]
fn numeric_stats_count_quality_and_keep_exact_extrema_with_original_times() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path(), ValueKind::Unsigned);
    let maximum = sample(
        "first-maximum",
        3,
        Some(Value::Unsigned(u64::MAX)),
        QualityClass::Good,
    );
    write(
        &mut engine,
        vec![
            maximum.clone(),
            sample("invalid", 4, None, QualityClass::Bad),
            sample(
                "right-boundary",
                10,
                Some(Value::Unsigned(0)),
                QualityClass::Good,
            ),
        ],
    );
    engine.flush().unwrap();
    let minimum = sample(
        "late-minimum",
        0,
        Some(Value::Unsigned(u64::MAX - 1)),
        QualityClass::Good,
    );
    write(
        &mut engine,
        vec![
            sample(
                "equal-maximum",
                3,
                Some(Value::Unsigned(u64::MAX)),
                QualityClass::Good,
            ),
            minimum.clone(),
            sample(
                "uncertain",
                5,
                Some(Value::Unsigned(0)),
                QualityClass::Uncertain,
            ),
            sample(
                "unknown",
                6,
                Some(Value::Unsigned(1)),
                QualityClass::Unknown,
            ),
        ],
    );

    let stats = engine.aggregate(TAG, RANGE, 10).unwrap();
    assert_eq!(stats.range, RANGE);
    assert_eq!(stats.status, AggregateStatus::Partial);
    assert_eq!((stats.eligible, stats.excluded), (3, 3));
    assert_eq!(stats.minimum.as_ref().unwrap().event, minimum);
    assert_eq!(stats.maximum.as_ref().unwrap().event, maximum);
    assert_eq!(stats.average, Some(2.0_f64.powi(64)));
    assert!(matches!(
        engine.aggregate(TAG, RANGE, 5),
        Err(Error::Capacity(_))
    ));
    let bad_only = TimeRange {
        start_ns: 4,
        end_ns: Some(7),
    };
    let no_rows = TimeRange {
        start_ns: 7,
        end_ns: Some(8),
    };
    for (range, status, excluded) in [
        (bad_only, AggregateStatus::Invalid, 3),
        (no_rows, AggregateStatus::Missing, 0),
    ] {
        let empty = engine.aggregate(TAG, range, 5).unwrap();
        assert_eq!(
            (empty.status, empty.eligible, empty.excluded),
            (status, 0, excluded)
        );
        assert!(empty.minimum.is_none() && empty.maximum.is_none() && empty.average.is_none());
    }
    engine.flush().unwrap();
    drop(engine);
    let reopened = Engine::open(directory.path(), Limits::default()).unwrap();
    assert_eq!(
        serde_json::to_value(reopened.aggregate(TAG, RANGE, 10).unwrap()).unwrap(),
        serde_json::to_value(stats).unwrap(),
    );
}

#[test]
fn averages_round_once_despite_wide_integers_and_analog_cancellation() {
    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path(), ValueKind::Signed);
    write(
        &mut engine,
        vec![
            sample(
                "largest",
                1,
                Some(Value::Signed(i64::MAX)),
                QualityClass::Good,
            ),
            sample(
                "smallest",
                2,
                Some(Value::Signed(i64::MIN)),
                QualityClass::Good,
            ),
        ],
    );
    let signed = engine.aggregate(TAG, RANGE, 5).unwrap();
    assert_eq!(signed.status, AggregateStatus::Valid);
    assert_eq!(signed.average, Some(-0.5));

    let directory = tempfile::tempdir().unwrap();
    let mut engine = setup(directory.path(), ValueKind::Float);
    let tiny = f64::from_bits(1);
    let next_to_one = 1.0_f64.next_up();
    let next_even = next_to_one.next_up();
    let values = [
        vec![f64::MAX, f64::MAX],
        vec![f64::MAX, 3.0, -f64::MAX],
        vec![1.0, next_to_one],
        vec![next_to_one, next_even],
        vec![-tiny, 0.0],
        vec![f64::from_bits(3), 0.0],
        vec![-0.0, 0.0],
    ];
    let expected = [f64::MAX, 1.0, 1.0, next_even, -0.0, f64::from_bits(2), 0.0];
    for (bucket, inputs) in values.iter().enumerate() {
        write(
            &mut engine,
            inputs
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    sample(
                        &format!("analog-{bucket}-{index}"),
                        bucket as i64,
                        Some(Value::Float(*value)),
                        QualityClass::Good,
                    )
                })
                .collect(),
        );
        if bucket == 0 {
            engine.flush().unwrap();
        }
    }
    for (bucket, expected) in expected.into_iter().enumerate() {
        let range = TimeRange {
            start_ns: bucket as i64,
            end_ns: Some(bucket as i64 + 1),
        };
        let stats = engine.aggregate(TAG, range, 5).unwrap();
        assert_eq!(
            stats.average.unwrap().to_bits(),
            expected.to_bits(),
            "bucket {bucket}"
        );
        if bucket == 6 {
            assert_eq!(stats.minimum.unwrap().event.value, Some(Value::Float(-0.0)));
            assert_eq!(stats.maximum.unwrap().event.value, Some(Value::Float(-0.0)));
        }
    }
}

#[test]
fn numeric_stats_reject_discrete_tags() {
    let directory = tempfile::tempdir().unwrap();
    let engine = setup(directory.path(), ValueKind::Boolean);
    assert!(matches!(
        engine.aggregate(TAG, RANGE, 5),
        Err(Error::Invalid(_))
    ));
}
