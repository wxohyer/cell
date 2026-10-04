#[path = "support/current.rs"]
mod current;
use blueprint_editor::{
    BlueprintEditor, BlueprintProjectAdapter, NodeTemplate, decode_program, encode_program,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use current::*;
use math::Vec2;
use serde_json::Value;

fn assert_readable(bytes: &[u8]) {
    let text = std::str::from_utf8(bytes).unwrap();
    assert!(text.starts_with("{\n  \"format_generation\": "));
    assert!(!text.ends_with('\n'));
    assert!(text.lines().nth(1).unwrap().starts_with("  \""));
    serde_json::from_slice::<Value>(bytes).unwrap();
}

#[test]
fn current_blueprint_compact_input_writes_readable_json_without_changing_identity() {
    let adapter = BlueprintProjectAdapter::new();
    let mut editor = BlueprintEditor::new();
    let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::new(10., 20.));
    let print = editor.add_node(NodeTemplate::PrintString, Vec2::new(300., 20.));
    editor.connect(begin, 0, print, 0).unwrap();
    let original = adapter.encode(&editor).unwrap();
    let value: Value = serde_json::from_slice(&original).unwrap();
    let compact = serde_json::to_vec(&value).unwrap();
    let reopened = adapter.decode(&compact).unwrap();
    let formatted = adapter.encode(&reopened).unwrap();
    assert_readable(&formatted);
    assert_eq!(serde_json::from_slice::<Value>(&formatted).unwrap(), value);
    assert_eq!(
        adapter
            .encode(&adapter.decode(&formatted).unwrap())
            .unwrap(),
        formatted
    );
    assert_eq!(
        reopened.node(begin).unwrap().pin_id(0),
        editor.node(begin).unwrap().pin_id(0)
    );
    assert_eq!(
        reopened.node(print).unwrap().pin_id(0),
        editor.node(print).unwrap().pin_id(0)
    );
}

#[test]
fn definition_and_program_compact_inputs_keep_schema_and_all_author_fields() {
    let mut ids = SequenceIdGenerator::new(500);
    let asset = ids.generate();
    let old_adapter = BlueprintProjectAdapter::new();
    let original = old_adapter.create_document(asset).unwrap();
    let value: Value = serde_json::from_slice(&original).unwrap();
    let compact = serde_json::to_vec(&value).unwrap();
    let definition = fixture_decode(&compact).unwrap();
    let formatted = fixture_encode(&definition).unwrap();
    assert_readable(&formatted);
    assert_eq!(serde_json::from_slice::<Value>(&formatted).unwrap(), value);
    assert_eq!(fixture_decode(&formatted).unwrap(), definition);
    assert_eq!(
        fixture_encode(&fixture_decode(&formatted).unwrap()).unwrap(),
        formatted
    );

    let adapter = BlueprintProjectAdapter::new();
    let original = adapter.create_document(asset).unwrap();
    let value: Value = serde_json::from_slice(&original).unwrap();
    let compact = serde_json::to_vec(&value).unwrap();
    let program = decode_program(&compact).unwrap();
    let formatted = encode_program(&program).unwrap();
    assert_readable(&formatted);
    assert_eq!(serde_json::from_slice::<Value>(&formatted).unwrap(), value);
    assert_eq!(decode_program(&formatted).unwrap(), program);
    assert_eq!(
        encode_program(&decode_program(&formatted).unwrap()).unwrap(),
        formatted
    );
}

#[test]
fn library_compact_input_keeps_its_existing_readable_writer_contract() {
    use blueprint_editor::{
        BlueprintLibraryProjectAdapter,
        library_document::{decode_library, encode_library},
    };
    let mut ids = SequenceIdGenerator::new(800);
    let asset = ids.generate();
    let adapter = BlueprintLibraryProjectAdapter::new();
    let original = adapter.create_document(asset).unwrap();
    let value: Value = serde_json::from_slice(&original).unwrap();
    let compact = serde_json::to_vec(&value).unwrap();
    let document = decode_library(&compact).unwrap();
    let formatted = encode_library(&document).unwrap();
    assert_readable(&formatted);
    assert_eq!(serde_json::from_slice::<Value>(&formatted).unwrap(), value);
    assert_eq!(decode_library(&formatted).unwrap(), document);
    assert_eq!(
        encode_library(&decode_library(&formatted).unwrap()).unwrap(),
        formatted
    );
}
