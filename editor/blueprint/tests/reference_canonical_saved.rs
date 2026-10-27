//! Independent literal fixtures for the reference-format Saved-content tests.
#![cfg(feature = "memory-first-authoring")]

use blueprint_editor::{NodeProperty, decode_program, encode_program};

const A_CANONICAL: &[u8] = include_bytes!("fixtures/reference-canonical-saved/A.canonical.bp");
const A_PRETTY: &[u8] = include_bytes!("fixtures/reference-canonical-saved/A.source-pretty.bp");
const A_REVERSED: &[u8] = include_bytes!("fixtures/reference-canonical-saved/A.source-reversed.bp");
const B_CANONICAL: &[u8] = include_bytes!("fixtures/reference-canonical-saved/B.canonical.bp");
const B_PRETTY: &[u8] = include_bytes!("fixtures/reference-canonical-saved/B.source-pretty.bp");
const B_REVERSED: &[u8] = include_bytes!("fixtures/reference-canonical-saved/B.source-reversed.bp");
const KNOWN_TEXT: &str = "保留  e\u{0301} / é\nA\tB \"引号\" \\ 😀";

fn check_fixture(golden: &[u8], inputs: [&[u8]; 2], node_ids: [&str; 3], pin_ids: [&str; 3]) {
    // All six concrete inputs must first pass the actual domain decoder and
    // validator; a syntactically valid JSON file is not a Blueprint fixture.
    let expected = decode_program(golden).expect("literal golden must be a valid Blueprint");
    let definition = expected.attachment.inline_definition().unwrap();
    assert_eq!(definition.graphs.len(), 1);
    assert_eq!(expected.main_graph, definition.graphs[0].id);
    assert_eq!(definition.main_event_graph, Some(expected.main_graph));
    let data = &definition.graphs[0].data;
    assert_eq!(data.nodes.len(), 3);
    assert_eq!(
        data.nodes
            .iter()
            .map(|n| n.title.as_str())
            .collect::<Vec<_>>(),
        ["相邻 f64", "保留原文本", "负零"]
    );
    for (index, node) in data.nodes.iter().enumerate() {
        assert_eq!(node.id.to_string(), node_ids[index]);
        assert_eq!(node.pins.len(), 1);
        assert_eq!(node.pins[0].to_string(), pin_ids[index]);
    }
    let NodeProperty::Float(positive) = &data.nodes[0].property else {
        panic!("positive float")
    };
    let NodeProperty::Text(text) = &data.nodes[1].property else {
        panic!("text")
    };
    let NodeProperty::Float(negative) = &data.nodes[2].property else {
        panic!("negative zero")
    };
    assert_eq!(positive.to_bits(), 0x3ff0_0000_0000_0001);
    assert_eq!(negative.to_bits(), 0x8000_0000_0000_0000);
    assert_eq!(text, KNOWN_TEXT);
    assert!(!data.nodes[2].enabled);
    assert!(data.connections.is_empty());
    assert!(definition.variables.is_empty() && definition.events.is_empty());
    assert!(definition.interfaces.is_empty() && definition.handlers.is_empty());
    assert!(definition.bindings.is_empty() && definition.imports.is_empty());
    assert!(expected.attachment.slot.resources.is_empty());
    for input in inputs {
        let decoded = decode_program(input).expect("source must pass Blueprint validation");
        assert_eq!(
            decoded, expected,
            "all domain fields and identities must match"
        );
        let nodes = &decoded.attachment.inline_definition().unwrap().graphs[0]
            .data
            .nodes;
        let NodeProperty::Float(p) = &nodes[0].property else {
            panic!("positive float")
        };
        let NodeProperty::Float(n) = &nodes[2].property else {
            panic!("negative zero")
        };
        assert_eq!(p.to_bits(), positive.to_bits());
        assert_eq!(n.to_bits(), negative.to_bits());
        assert_ne!(input, golden);
        // This is an additional codec check. The expectation is the reviewed
        // literal fixture, not bytes constructed by the encoder under test.
        assert_eq!(encode_program(&decoded).unwrap(), golden);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn fixture_first_decode_validate_and_literal() {
    check_fixture(
        A_CANONICAL,
        [A_PRETTY, A_REVERSED],
        [
            "bpnode:4b3a3824-05f4-51f4-ba44-9e502670bc95",
            "bpnode:3a91673d-e965-5141-b7b8-2504c96f1645",
            "bpnode:8ca27a59-fa06-5260-a05e-98771d1e087c",
        ],
        [
            "bppin:0acff1ad-a79b-53b0-8ec0-3579813148f6",
            "bppin:3ad078cc-6dd1-5846-8fd9-fbfc320e38cf",
            "bppin:4efa68e8-77a7-50e9-9bb9-523496e44499",
        ],
    );
    check_fixture(
        B_CANONICAL,
        [B_PRETTY, B_REVERSED],
        [
            "bpnode:9a216dbb-f370-5096-aa22-315e2ea3aacc",
            "bpnode:15ed8810-c0a5-513b-8c1d-acee70954b15",
            "bpnode:c6506a03-459a-5544-bd13-865f2f275ee0",
        ],
        [
            "bppin:bf117551-9415-5ef1-8752-e11b8fe4d8d3",
            "bppin:a85e2acb-9d9e-5a15-b561-a11734cc4bd3",
            "bppin:54144bcf-cead-56fa-b555-1924f42de239",
        ],
    );
}

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

mod reference_canonical_saved_support;
