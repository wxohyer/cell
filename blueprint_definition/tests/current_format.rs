use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use serde::{Serialize, de::DeserializeOwned};

fn requires_fields<T: Serialize + DeserializeOwned>(value: T, fields: &[&str]) {
    let wire = serde_json::to_value(value).unwrap();
    serde_json::from_value::<T>(wire.clone()).unwrap();
    for field in fields {
        let mut incomplete = wire.clone();
        incomplete.as_object_mut().unwrap().remove(*field).unwrap();
        assert!(
            serde_json::from_value::<T>(incomplete).is_err(),
            "{} accepted missing {field}",
            std::any::type_name::<T>()
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn empty_collections_and_new_node_defaults_are_explicit_in_author_data() {
    let mut ids = SequenceIdGenerator::new(91_225_000);
    requires_fields(
        BlueprintDefinition::new(ids.generate()),
        &["variables", "events", "interfaces", "handlers", "bindings"],
    );
    requires_fields(GraphData::default(), &["presentation"]);
    requires_fields(
        GraphPresentation::default(),
        &["nodes", "comments", "groups", "group_pins", "routes"],
    );
    requires_fields(
        BehaviorSlot::<String, String>::default(),
        &["initial_values"],
    );
    requires_fields(
        InterfaceDeclaration {
            id: ids.generate(),
            name: "test".into(),
            kind: InterfaceKind::Function,
            purity: Default::default(),
            visibility: Default::default(),
            inputs: vec![],
            outputs: vec![],
            graph: None,
            variable: None,
            event: None,
        },
        &["purity", "visibility"],
    );
    requires_fields(
        FlowOutputLayout::for_template(NodeTemplate::SwitchOnString),
        &["case_sensitive"],
    );
    requires_fields(
        LibraryCallProperty::default(),
        &["input_overrides", "parameter_overrides"],
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn timeline_json_requires_flags_channels_and_interpolation_parameters() {
    requires_fields(
        TimelineDefinition::default(),
        &[
            "use_last_keyframe",
            "auto_play",
            "looping",
            "ignore_time_dilation",
            "tracks",
        ],
    );
    requires_fields(
        TimelineFloatKey::linear(0., 1.),
        &[
            "interp",
            "easing",
            "handle_left_type",
            "handle_right_type",
            "back",
            "amplitude",
            "period",
        ],
    );
    requires_fields(TimelineTrackKind::Float { keys: vec![] }, &["keys"]);
    requires_fields(TimelineTrackKind::Event { keys: vec![] }, &["keys"]);
    requires_fields(
        TimelineTrackKind::Vector {
            x: vec![],
            y: vec![],
            z: vec![],
        },
        &["x", "y", "z"],
    );
    requires_fields(
        TimelineTrackKind::Color {
            r: vec![],
            g: vec![],
            b: vec![],
            a: vec![],
        },
        &["r", "g", "b", "a"],
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn flattened_track_accepts_only_fields_of_the_selected_kind() {
    let track = TimelineTrack::new_float("value", "Value", 1.);
    let mut wire = serde_json::to_value(&track).unwrap();
    assert_eq!(
        serde_json::from_value::<TimelineTrack>(wire.clone()).unwrap(),
        track
    );
    wire["x"] = serde_json::json!([]);
    assert!(serde_json::from_value::<TimelineTrack>(wire).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn timeline_text_distinguishes_empty_channels_from_missing_or_extra_data() {
    let encoded = "fcurve;5;1,0,1,0|V:vec:Offset://|C:col:Tint:///|E:evt:Start:";
    let timeline = TimelineDefinition::parse(encoded).unwrap();
    assert_eq!(timeline.encode(), encoded);
    assert!(timeline.use_last_keyframe && timeline.looping);
    assert!(!timeline.auto_play && !timeline.ignore_time_dilation);
    for malformed in [
        "fcurve;5;0,0,0,0,0",
        "fcurve;5;0,0,0,0;extra",
        "fcurve;5;0,0,0,0|",
        "fcurve;5;0,0,0,0|V:vec:Offset:/",
        "fcurve;5;0,0,0,0|V:vec:Offset:///",
        "fcurve;5;0,0,0,0|C:col:Tint://",
        "fcurve;5;0,0,0,0|C:col:Tint:////",
        "fcurve;5;0,0,0,0|E:evt:Start",
        "fcurve;5;0,0,0,0|E:evt:Start:1;;2",
    ] {
        assert!(TimelineDefinition::parse(malformed).is_err(), "{malformed}");
    }
}
