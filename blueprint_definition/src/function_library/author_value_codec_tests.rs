#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use super::*;
use crate::{AuthorValue, BindingId, LibraryCallProperty, PinType};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodecValue {
    #[serde(with = "super::author_value_codec")]
    value: AuthorValue,
}

fn encode(value: &AuthorValue) -> String {
    serde_json::to_string(&author_value_codec::Borrowed(value)).unwrap()
}

fn decode(raw: &str) -> Result<AuthorValue, serde_json::Error> {
    serde_json::from_str::<CodecValue>(&format!(r#"{{"value":{raw}}}"#)).map(|v| v.value)
}

fn namespace() -> CellId {
    "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2".parse().unwrap()
}

fn field(owner: &str, key: &str) -> FieldId {
    derive_type_field_id(namespace(), owner, key).unwrap()
}

fn ty(key: &str) -> PinType {
    PinType::NamedType(derive_type_id(namespace(), key).unwrap())
}

fn compound() -> AuthorValue {
    AuthorValue::Struct {
        ty: ty("root"),
        fields: BTreeMap::from([
            (field("root", "minimum"), AuthorValue::Integer(i64::MIN)),
            (
                field("root", "rows"),
                AuthorValue::Array {
                    ty: ty("rows"),
                    items: vec![AuthorValue::Struct {
                        ty: ty("row"),
                        fields: BTreeMap::from([
                            (field("row", "maximum"), AuthorValue::Integer(i64::MAX)),
                            (
                                field("row", "large"),
                                AuthorValue::Array {
                                    ty: ty("integers"),
                                    items: vec![
                                        AuthorValue::Integer(9_007_199_254_740_993),
                                        AuthorValue::Integer(-9_007_199_254_740_993),
                                    ],
                                },
                            ),
                            (
                                field("row", "state"),
                                AuthorValue::Enum {
                                    ty: ty("state"),
                                    variant: derive_type_variant_id(namespace(), "state", "done")
                                        .unwrap(),
                                },
                            ),
                            (field("row", "text"), AuthorValue::Text("汉字🦀\n".into())),
                            (field("row", "name"), AuthorValue::Name("样本".into())),
                            (field("row", "number"), AuthorValue::Number(0.1)),
                            (
                                field("row", "color"),
                                AuthorValue::Color([0.1, 0.2, 0.3, 1.]),
                            ),
                            (field("row", "vector"), AuthorValue::Vector([0.1, -2., 3.])),
                        ]),
                    }],
                },
            ),
        ]),
    }
}

fn port(default: Option<AuthorValue>) -> CallablePortSpec {
    CallablePortSpec {
        key: "data".into(),
        name: "数据".into(),
        value_type: ScalarType::Named(derive_type_id(namespace(), "root").unwrap()),
        default,
        constraints: ScalarConstraints::None,
    }
}

fn rejects(raw: &str) {
    assert!(
        decode(raw).is_err(),
        "accepted invalid library value: {raw}"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_primitive_bytes_match_scalar_golden_values() {
    let mut cases = vec![
        (ScalarValue::Boolean(true), AuthorValue::Boolean(true)),
        (ScalarValue::Boolean(false), AuthorValue::Boolean(false)),
        (
            ScalarValue::String("汉字🦀\n\"\\".into()),
            AuthorValue::String("汉字🦀\n\"\\".into()),
        ),
    ];
    for value in [
        i64::MIN,
        i64::MAX,
        9_007_199_254_740_993,
        -9_007_199_254_740_993,
        0,
    ] {
        cases.push((ScalarValue::Integer(value), AuthorValue::Integer(value)));
    }
    for value in [0.1, -0.0, f64::MIN_POSITIVE, f64::MAX] {
        cases.push((ScalarValue::Number(value), AuthorValue::Number(value)));
    }
    for (old, current) in cases {
        let old_bytes = serde_json::to_vec(&old).unwrap();
        let current_bytes = serde_json::to_vec(&author_value_codec::Borrowed(&current)).unwrap();
        assert_eq!(current_bytes, old_bytes, "changed primitive wire: {old:?}");
        let decoded = decode(std::str::from_utf8(&current_bytes).unwrap()).unwrap();
        if let (AuthorValue::Number(a), AuthorValue::Number(b)) = (&current, &decoded) {
            assert_eq!(a.to_bits(), b.to_bits());
        } else {
            assert_eq!(decoded, current);
        }
    }
    assert_eq!(
        encode(&AuthorValue::Integer(i64::MIN)),
        r#"{"kind":"integer","value":"-9223372036854775808"}"#
    );
    assert_eq!(
        encode(&AuthorValue::Integer(i64::MAX)),
        r#"{"kind":"integer","value":"9223372036854775807"}"#
    );
    assert_eq!(
        encode(&AuthorValue::Number(-0.0)),
        r#"{"kind":"number","value":-0.0}"#
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_ordinary_author_integers_stay_json_numbers() {
    for integer in [i64::MIN, i64::MAX, 9_007_199_254_740_993] {
        let ordinary = AuthorValue::Integer(integer);
        let raw = serde_json::to_string(&ordinary).unwrap();
        assert_eq!(raw, format!(r#"{{"kind":"integer","value":{integer}}}"#));
        assert_eq!(serde_json::from_str::<AuthorValue>(&raw).unwrap(), ordinary);
        assert!(serde_json::from_str::<AuthorValue>(&encode(&ordinary)).is_err());
        rejects(&raw);
    }
    let root = compound();
    let ordinary = serde_json::to_string(&root).unwrap();
    assert_eq!(
        serde_json::from_str::<AuthorValue>(&ordinary).unwrap(),
        root
    );
    assert!(ordinary.contains(r#""value":9223372036854775807"#));
    assert!(ordinary.contains(r#""value":9007199254740993"#));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_nested_identity_and_decimal_leaves_round_trip() {
    let source = compound();
    let raw = encode(&source);
    assert_eq!(decode(&raw).unwrap(), source);
    assert_eq!(encode(&decode(&raw).unwrap()), raw);
    let wire: Json = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        wire["value"]["ty"],
        json!({"named_type": derive_type_id(namespace(), "root").unwrap()})
    );
    let fields = &wire["value"]["fields"];
    assert_eq!(
        fields[field("root", "minimum").to_string()]["value"],
        i64::MIN.to_string()
    );
    let rows = &fields[field("root", "rows").to_string()];
    assert_eq!(
        rows["value"]["ty"],
        json!({"named_type": derive_type_id(namespace(), "rows").unwrap()})
    );
    let row = &rows["value"]["items"][0];
    assert_eq!(
        row["value"]["ty"],
        json!({"named_type": derive_type_id(namespace(), "row").unwrap()})
    );
    let row_fields = &row["value"]["fields"];
    assert_eq!(
        row_fields[field("row", "maximum").to_string()]["value"],
        i64::MAX.to_string()
    );
    let large = &row_fields[field("row", "large").to_string()];
    assert_eq!(
        large["value"]["ty"],
        json!({"named_type": derive_type_id(namespace(), "integers").unwrap()})
    );
    assert_eq!(large["value"]["items"][0]["value"], "9007199254740993");
    assert_eq!(large["value"]["items"][1]["value"], "-9007199254740993");
    let state = &row_fields[field("row", "state").to_string()];
    assert_eq!(state["kind"], "enum");
    assert_eq!(
        state["value"]["ty"],
        json!({"named_type": derive_type_id(namespace(), "state").unwrap()})
    );
    assert_eq!(
        state["value"]["variant"],
        derive_type_variant_id(namespace(), "state", "done")
            .unwrap()
            .to_string()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_actual_defaults_and_override_maps_share_the_codec() {
    let value = compound();
    let input = port(Some(value.clone()));
    let parameter = CallableParameterSpec {
        key: input.key.clone(),
        name: input.name.clone(),
        value_type: input.value_type,
        default: input.default.clone(),
        constraints: input.constraints.clone(),
    };
    let raw = serde_json::to_string(&input).unwrap();
    assert_eq!(
        serde_json::from_str::<CallablePortSpec>(&raw).unwrap(),
        input
    );
    let raw = serde_json::to_string(&parameter).unwrap();
    assert_eq!(
        serde_json::from_str::<CallableParameterSpec>(&raw).unwrap(),
        parameter
    );
    let input_id =
        derive_port_id(namespace(), "transform", CallablePortRole::Input, "data").unwrap();
    let parameter_id = derive_parameter_id(namespace(), "transform", "data").unwrap();
    let property = LibraryCallProperty {
        input_overrides: BTreeMap::from([(input_id, value.clone())]),
        parameter_overrides: BTreeMap::from([(parameter_id, value)]),
        ..Default::default()
    };
    let raw = serde_json::to_string(&property).unwrap();
    assert_eq!(
        serde_json::from_str::<LibraryCallProperty>(&raw).unwrap(),
        property
    );
    assert!(raw.contains(r#""value":"9223372036854775807""#));
    let absent = serde_json::to_string(&port(None)).unwrap();
    assert!(!absent.contains("default"));
    assert_eq!(
        serde_json::from_str::<CallablePortSpec>(&absent)
            .unwrap()
            .default,
        None
    );
    // Insert at the root, independently of the constraints object's closing brace.
    let mut null: Json = serde_json::from_str(&absent).unwrap();
    null["default"] = Json::Null;
    let null = serde_json::to_string(&null).unwrap();
    assert!(serde_json::from_str::<CallablePortSpec>(&null).is_err());
    assert!(serde_json::from_str::<CallableParameterSpec>(&null).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_duplicate_override_and_nested_field_keys_are_rejected() {
    let input_id =
        derive_port_id(namespace(), "transform", CallablePortRole::Input, "data").unwrap();
    let parameter_id = derive_parameter_id(namespace(), "transform", "data").unwrap();
    let value = encode(&AuthorValue::Integer(i64::MAX));
    for (map, id) in [
        ("input_overrides", input_id.to_string()),
        ("parameter_overrides", parameter_id.to_string()),
    ] {
        let raw = format!(
            r#"{{"import":null,"function_id":"transform","{map}":{{"{id}":{value},"{id}":{value}}}}}"#
        );
        assert!(
            serde_json::from_str::<LibraryCallProperty>(&raw).is_err(),
            "duplicate key accepted: {raw}"
        );
    }
    let key = field("row", "maximum");
    rejects(&format!(
        r#"{{"kind":"struct","value":{{"ty":{},"fields":{{"{key}":{value},"{key}":{value}}}}}}}"#,
        serde_json::to_string(&ty("row")).unwrap()
    ));
    for raw in [
        r#"{"kind":"integer","kind":"integer","value":"1"}"#,
        r#"{"kind":"integer","value":"1","value":"2"}"#,
    ] {
        rejects(raw);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_invalid_decimal_is_rejected_at_every_integer_depth() {
    let baseline = encode(&compound());
    for valid in [
        i64::MIN.to_string(),
        i64::MAX.to_string(),
        "9007199254740993".into(),
    ] {
        for invalid in [
            "",
            "+1",
            "01",
            "-0",
            " 1",
            "1 ",
            "1.0",
            "1e3",
            "9223372036854775808",
            "-9223372036854775809",
            "１２",
        ] {
            let malformed = baseline.replace(
                &format!("\"{valid}\""),
                &serde_json::to_string(invalid).unwrap(),
            );
            assert_ne!(malformed, baseline);
            rejects(&malformed);
        }
        let number = baseline.replace(&format!("\"{valid}\""), &valid);
        assert_ne!(number, baseline);
        rejects(&number);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_unknown_and_sequence_shapes_are_rejected_recursively() {
    for raw in [
        r#"["integer","1"]"#,
        r#"null"#,
        r#"{"kind":"integer","value":"1","extra":0}"#,
        r#"{"kind":"bytes","value":[]}"#,
        r#"{"kind":"integer"}"#,
        r#"{"kind":"number","value":"1"}"#,
        r#"{"kind":"array","value":[]}"#,
        r#"{"kind":"struct","value":[]}"#,
        r#"{"kind":"enum","value":[]}"#,
    ] {
        rejects(raw);
    }
    let type_json = serde_json::to_string(&ty("rows")).unwrap();
    let item = r#"{"kind":"integer","value":"1"}"#;
    for inner in [
        format!(r#"{{"kind":"array","value":{{"ty":{type_json},"items":[],"extra":0}}}}"#),
        format!(r#"{{"kind":"array","value":{{"ty":{type_json},"items":[["integer","1"]]}}}}"#),
        format!(r#"{{"kind":"array","value":{{"ty":{type_json},"items":{{}}}}}}"#),
        format!(r#"{{"kind":"array","value":{{"ty":{type_json},"ty":{type_json},"items":[]}}}}"#),
        format!(r#"{{"kind":"struct","value":{{"ty":{type_json},"fields":[],"extra":0}}}}"#),
        format!(r#"{{"kind":"array","value":{{"ty":{type_json},"items":[{item}],"items":[]}}}}"#),
    ] {
        rejects(&inner);
        rejects(&format!(
            r#"{{"kind":"array","value":{{"ty":{type_json},"items":[{inner}]}}}}"#
        ));
    }
    let field = field("root", "rows");
    for raw in ["[]", "null", r#"{"kind":"future","value":1}"#] {
        rejects(&format!(
            r#"{{"kind":"struct","value":{{"ty":{type_json},"fields":{{"{field}":{raw}}}}}}}"#
        ));
    }
    let enumeration = AuthorValue::Enum {
        ty: ty("state"),
        variant: derive_type_variant_id(namespace(), "state", "done").unwrap(),
    };
    let structure = AuthorValue::Struct {
        ty: ty("row"),
        fields: BTreeMap::new(),
    };
    for valid in [compound(), enumeration, structure] {
        let baseline = encode(&valid);
        assert_eq!(decode(&baseline).unwrap(), valid);
        let mut invalid: Json = serde_json::from_str(&baseline).unwrap();
        invalid["value"]["extra"] = json!(0);
        rejects(&serde_json::to_string(&invalid).unwrap());
        let baseline_json: Json = serde_json::from_str(&baseline).unwrap();
        let payload = serde_json::to_string(&baseline_json["value"]).unwrap();
        // Both occurrences are individually valid objects; duplicate outer value
        // must still reject before a serde map can silently replace the first.
        let kind = invalid["kind"].as_str().unwrap();
        rejects(&format!(
            r#"{{"kind":"{kind}","value":{payload},"value":{payload}}}"#
        ));
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_binding_and_none_are_rejected_in_both_directions() {
    let binding: BindingId = "bpbinding:8e5b814c-0e90-47a2-ae2a-d0f4c40564c2"
        .parse()
        .unwrap();
    for forbidden in [AuthorValue::Binding(binding), AuthorValue::None] {
        assert!(serde_json::to_string(&author_value_codec::Borrowed(&forbidden)).is_err());
        let ordinary = serde_json::to_string(&forbidden).unwrap();
        rejects(&ordinary);
        let nested = AuthorValue::Array {
            ty: ty("rows"),
            items: vec![compound(), forbidden.clone()],
        };
        assert!(serde_json::to_string(&author_value_codec::Borrowed(&nested)).is_err());
        let type_json = serde_json::to_string(&ty("rows")).unwrap();
        rejects(&format!(
            r#"{{"kind":"array","value":{{"ty":{type_json},"items":[{ordinary}]}}}}"#
        ));
        let nested = AuthorValue::Struct {
            ty: ty("root"),
            fields: BTreeMap::from([(field("root", "rows"), forbidden)]),
        };
        assert!(serde_json::to_string(&author_value_codec::Borrowed(&nested)).is_err());
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_list_syntax_limit_accepts_4096_and_rejects_4097() {
    // This is codec syntax admission, without a TypeDeclaration capacity check.
    let mut list = AuthorValue::Array {
        ty: ty("flags"),
        items: vec![AuthorValue::Boolean(false); 4096],
    };
    let raw = encode(&list);
    assert_eq!(decode(&raw).unwrap(), list);
    let AuthorValue::Array { items, .. } = &mut list else {
        unreachable!()
    };
    items.push(AuthorValue::Boolean(false));
    let error = decode(&encode(&list)).unwrap_err().to_string();
    assert!(
        error.contains("array count budget"),
        "wrong refusal: {error}"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_string_byte_limit_accepts_64k_and_rejects_one_more() {
    // UTF-8 byte length is checked, not character count or escaped JSON length.
    let mut text = "🦀".repeat(16 * 1024);
    let legal = AuthorValue::String(text.clone());
    assert_eq!(decode(&encode(&legal)).unwrap(), legal);
    text.push('x');
    let error = decode(&encode(&AuthorValue::String(text)))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("string/key budget"),
        "wrong refusal: {error}"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_record_field_limit_accepts_256_and_rejects_257() {
    let mut fields = BTreeMap::new();
    for index in 0..256 {
        fields.insert(
            field("row", &format!("field_{index}")),
            AuthorValue::Integer(index),
        );
    }
    let legal = AuthorValue::Struct {
        ty: ty("row"),
        fields: fields.clone(),
    };
    assert_eq!(decode(&encode(&legal)).unwrap(), legal);
    fields.insert(field("row", "field_256"), AuthorValue::Integer(256));
    let illegal = AuthorValue::Struct {
        ty: ty("row"),
        fields,
    };
    let error = decode(&encode(&illegal)).unwrap_err().to_string();
    assert!(error.contains("map count budget"), "wrong refusal: {error}");
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_override_map_limit_accepts_256_and_rejects_257() {
    for parameters in [false, true] {
        let mut property = LibraryCallProperty::default();
        for index in 0..256 {
            let key = format!("field_{index}");
            if parameters {
                property.parameter_overrides.insert(
                    derive_parameter_id(namespace(), "transform", &key).unwrap(),
                    AuthorValue::Integer(index),
                );
            } else {
                property.input_overrides.insert(
                    derive_port_id(namespace(), "transform", CallablePortRole::Input, &key)
                        .unwrap(),
                    AuthorValue::Integer(index),
                );
            }
        }
        let raw = serde_json::to_string(&property).unwrap();
        assert_eq!(
            serde_json::from_str::<LibraryCallProperty>(&raw).unwrap(),
            property
        );
        if parameters {
            property.parameter_overrides.insert(
                derive_parameter_id(namespace(), "transform", "field_256").unwrap(),
                AuthorValue::Integer(256),
            );
        } else {
            property.input_overrides.insert(
                derive_port_id(
                    namespace(),
                    "transform",
                    CallablePortRole::Input,
                    "field_256",
                )
                .unwrap(),
                AuthorValue::Integer(256),
            );
        }
        let error =
            serde_json::from_str::<LibraryCallProperty>(&serde_json::to_string(&property).unwrap())
                .unwrap_err()
                .to_string();
        assert!(
            error.contains("override count budget"),
            "wrong refusal: {error}"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_many_empty_collections_are_bounded_before_kind() {
    let type_json = serde_json::to_string(&ty("rows")).unwrap();
    let empty = format!(r#"{{"value":{{"ty":{type_json},"items":[]}},"kind":"array"}}"#);
    let legal = format!(
        r#"{{"value":{{"ty":{type_json},"items":[{}]}},"kind":"array"}}"#,
        vec![empty.as_str(); 4].join(",")
    );
    assert_eq!(
        decode(&legal).unwrap(),
        AuthorValue::Array {
            ty: ty("rows"),
            items: vec![
                AuthorValue::Array {
                    ty: ty("rows"),
                    items: vec![]
                };
                4
            ]
        }
    );
    // Every collection is below list/map/string/depth limits, but the aggregate
    // bounded syntax reservation must refuse before serde's late kind buffering.
    let batch = format!(
        r#"{{"value":{{"ty":{type_json},"items":[{}]}},"kind":"array"}}"#,
        vec![empty.as_str(); 4096].join(",")
    );
    let error = decode(&batch).unwrap_err().to_string();
    assert!(
        error.contains("parse allocation budget"),
        "wrong refusal: {error}"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_depth_budget_is_owned_by_the_codec() {
    let mut nested = json!({"kind":"integer","value":"1"});
    for _ in 0..10 {
        nested = json!({"kind":"array","value":{"ty":ty("rows"),"items":[nested]}});
    }
    assert!(CodecValue::deserialize(json!({"value":nested.clone()})).is_ok());
    for _ in 0..40 {
        nested = json!({"value":{"ty":ty("rows"),"items":[nested]},"kind":"array"});
    }
    // Feed serde's owned Value deserializer to avoid JSON's separate recursion
    // cap; this tests the codec's 128 syntax-depth gate on an otherwise legal tree.
    let error = CodecValue::deserialize(json!({"value":nested}))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("parse depth/node budget"),
        "wrong refusal: {error}"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_nominal_addresses_require_exact_object_shapes() {
    let library: crate::LibraryImportId = "bplibraryimport:8e5b814c-0e90-47a2-ae2a-d0f4c40564c2"
        .parse()
        .unwrap();
    let import: crate::ImportId = "bpimport:8e5b814c-0e90-47a2-ae2a-d0f4c40564c2"
        .parse()
        .unwrap();
    let type_id = derive_type_id(namespace(), "row").unwrap();
    for address in [
        PinType::LibraryType {
            import: library,
            type_id,
        },
        PinType::ImportedLibraryType {
            import,
            library,
            type_id,
        },
    ] {
        let value = AuthorValue::Array {
            ty: address,
            items: vec![AuthorValue::Integer(i64::MAX)],
        };
        assert_eq!(decode(&encode(&value)).unwrap(), value);
        let address_json = serde_json::to_string(&address).unwrap();
        let wrap =
            |address: &str| format!(r#"{{"kind":"array","value":{{"ty":{address},"items":[]}}}}"#);
        let mut extra: Json = serde_json::from_str(&address_json).unwrap();
        extra["zzz"] = Json::Null;
        rejects(&wrap(&serde_json::to_string(&extra).unwrap()));
        let mut inner: Json = serde_json::from_str(&address_json).unwrap();
        let key = inner.as_object().unwrap().keys().next().unwrap().clone();
        inner[&key]["extra"] = Json::Null;
        rejects(&wrap(&serde_json::to_string(&inner).unwrap()));
        rejects(&wrap(&format!(r#"{{"{key}":[]}}"#)));
        let payload = &address_json[address_json.find(':').unwrap() + 1..address_json.len() - 1];
        rejects(&wrap(&format!(
            r#"{{"{key}":{payload},"{key}":{payload}}}"#
        )));
        let members: Json = serde_json::from_str(payload).unwrap();
        for (name, member) in members.as_object().unwrap() {
            let entry = format!("{}:{}", serde_json::to_string(name).unwrap(), member);
            let duplicate = payload.replacen(&entry, &format!("{entry},{entry}"), 1);
            assert_ne!(duplicate, payload);
            rejects(&wrap(&format!(r#"{{"{key}":{duplicate}}}"#)));
        }
        rejects(&wrap(&format!(r#"["{key}",{payload}]"#)));
    }
    rejects(&format!(
        r#"{{"kind":"array","value":{{"ty":{{"named_type":"{type_id}","zzz":null}},"items":[]}}}}"#
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn author_value_codec_color_vector_width_and_f32_range_are_checked() {
    let color = AuthorValue::Color([f32::MAX, -0.0, 0.1, 1.0]);
    let vector = AuthorValue::Vector([f64::MAX, -0.0, 0.1]);
    for legal in [&color, &vector] {
        let parsed = decode(&encode(legal)).unwrap();
        match (legal, parsed) {
            (AuthorValue::Color(a), AuthorValue::Color(b)) => {
                assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
            }
            (AuthorValue::Vector(a), AuthorValue::Vector(b)) => {
                assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
            }
            _ => panic!("changed value kind"),
        }
    }
    for raw in [
        r#"{"kind":"color","value":[0,0,0]}"#,
        r#"{"kind":"color","value":[0,0,0,1,0]}"#,
        r#"{"kind":"vector","value":[0,0]}"#,
        r#"{"kind":"vector","value":[0,0,0,1]}"#,
        // Finite binary64 syntax that overflows at the Color binary32 leaf.
        r#"{"kind":"color","value":[3.4028236e38,0,0,1]}"#,
        r#"{"kind":"color","value":[-3.4028236e38,0,0,1]}"#,
    ] {
        rejects(raw);
    }
    for forbidden in [
        AuthorValue::Number(f64::INFINITY),
        AuthorValue::Color([f32::INFINITY, 0., 0., 1.]),
        AuthorValue::Vector([f64::NAN, 0., 0.]),
    ] {
        assert!(serde_json::to_string(&author_value_codec::Borrowed(&forbidden)).is_err());
    }
}
