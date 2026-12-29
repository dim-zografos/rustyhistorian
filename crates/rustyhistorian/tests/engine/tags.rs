// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use rustyhistorian::{
    Batch, Engine, Error, Limits, NewEvent, Quality, QualityClass, SourceId, SourceTime,
    TagDefinition, TagId, TagMetadata, TimeRange, Value, ValueKind,
};

const TAG: TagId = TagId(6);
const SOURCE: SourceId = SourceId(1);
const ALL: TimeRange = TimeRange {
    start_ns: 0,
    end_ns: None,
};

fn metadata(name: &str) -> TagMetadata {
    TagMetadata {
        name: name.into(),
        description: Some("Discharge pressure".into()),
        engineering_unit: Some("kPa".into()),
    }
}

fn definition(id: TagId) -> TagDefinition {
    TagDefinition {
        id,
        source: SOURCE,
        kind: ValueKind::Unsigned,
    }
}

fn input(id: &str, time: i64) -> Batch {
    Batch {
        source: SOURCE,
        epoch: 1,
        events: vec![NewEvent {
            tag: TAG,
            event_id: id.into(),
            event_time: SourceTime {
                unix_nanos: time,
                precision: 9,
                offset_minutes: None,
            },
            value: Some(Value::Unsigned(500)),
            quality: Quality {
                class: QualityClass::Good,
                original: None,
            },
        }],
    }
}

#[test]
fn rename_and_retirement_preserve_measurement_identity_and_revision_history() {
    let root = tempfile::tempdir().unwrap();
    let mut engine = Engine::initialize(root.path(), Limits::default()).unwrap();
    engine.register_source(SOURCE, 1).unwrap();
    let initial = engine
        .create_tag(definition(TAG), metadata("pump-1/pressure"))
        .unwrap();
    assert_eq!(initial.revision, 1);
    let receipt = engine.ingest(input("original", 1)).unwrap().remove(0);

    let renamed = engine
        .update_tag(TAG, 1, metadata("pump/pressure"))
        .unwrap();
    assert_eq!(renamed.revision, 2);
    assert_eq!(renamed.definition.id, TAG);
    assert!(matches!(
        engine.update_tag(TAG, 1, metadata("obsolete")),
        Err(Error::TagRevisionConflict { .. })
    ));
    assert!(matches!(
        engine.create_tag(definition(TagId(7)), metadata("pump/pressure")),
        Err(Error::TagNameConflict)
    ));
    let mut incompatible = metadata("pump/pressure");
    incompatible.engineering_unit = Some("bar".into());
    assert!(matches!(
        engine.update_tag(TAG, 2, incompatible),
        Err(Error::Invalid(_))
    ));
    engine.ingest(input("new-name", 2)).unwrap();

    let retired = engine.retire_tag(TAG, 2).unwrap();
    assert_eq!(retired.revision, 3);
    assert!(retired.retired);
    assert!(matches!(
        engine.ingest(input("blocked", 3)),
        Err(Error::TagRetired(TAG))
    ));
    let retry = engine.ingest(input("original", 1)).unwrap().remove(0);
    assert!(retry.replayed);
    assert_eq!(retry.position, receipt.position);
    engine
        .create_tag(definition(TagId(7)), metadata("pump/pressure"))
        .unwrap();
    engine.flush().unwrap();
    drop(engine);

    let engine = Engine::open(root.path(), Limits::default()).unwrap();
    assert_eq!(
        engine.tag(TAG, Some(1)).unwrap().metadata.name,
        "pump-1/pressure"
    );
    assert_eq!(
        engine.tag(TAG, Some(2)).unwrap().metadata.name,
        "pump/pressure"
    );
    assert!(engine.tag(TAG, None).unwrap().retired);
    assert_eq!(
        engine.find_tags("pump/", 10).unwrap()[0].definition.id,
        TagId(7)
    );
    let history = engine.raw(TAG, ALL, 10).unwrap();
    assert_eq!(
        history
            .iter()
            .map(|sample| (sample.event.tag, sample.metadata_revision))
            .collect::<Vec<_>>(),
        [(TAG, 1), (TAG, 2)]
    );
}
