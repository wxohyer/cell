use super::*;

#[test]
fn integer_parameters_do_not_silently_round_into_different_author_values() {
    for value in [9_007_199_254_740_993, i64::MAX, -9_007_199_254_740_993] {
        assert!(number(&SemanticValue::Integer(value)).is_err());
    }
    for value in [0, 1, 9_007_199_254_740_992, i64::MIN] {
        assert_eq!(
            number(&SemanticValue::Integer(value)).unwrap() as i128,
            value as i128
        );
    }
}
use cell_3d::asset::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use std::collections::BTreeMap;

fn material() -> AssetDocument {
    let mut ids = SequenceIdGenerator::new(80214);
    AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.1, 0.2, 0.3, 0.4],
            metallic: 0.2,
            roughness: 0.6,
            emissive: [2., 1., 0.],
            normal_scale: 3.,
            occlusion_strength: 0.7,
        },
        alpha: AlphaMode::Mask { cutoff: 0.23 },
        double_sided: true,
        textures: vec![TextureBinding {
            id: LocalId::new("pin/纹理").unwrap(),
            texture: AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            },
            usage: TextureUsage::BaseColor,
            color_space: ColorSpace::Srgb,
            channels: TextureChannels::Rgba,
            uv_set: 3,
            transform: TextureTransform {
                offset: [0.123456789012345, 0.2],
                scale: [-2., 3.],
                rotation: 0.19,
            },
            sampler: Sampler {
                wrap_u: WrapMode::MirroredRepeat,
                wrap_v: WrapMode::ClampToEdge,
                min: FilterMode::Nearest,
                mag: FilterMode::Linear,
                mip: Some(FilterMode::Nearest),
            },
        }],
    }))
}
fn values(model: &MaterialModel) -> SemanticValue {
    semantic_json(serde_json::to_value(model).unwrap()["value"].clone()).unwrap()
}
fn request(asset: AssetId) -> SemanticActionRequest {
    let mut ids = SequenceIdGenerator::new(80091);
    SemanticActionRequest {
        request_id: ids.generate(),
        target: root_ref(asset),
        operation: name(OPERATION),
        arguments: BTreeMap::from([(
            name(PARAMETER),
            values(&MaterialModel::Pbr {
                base_color: [0.987654321012345, 0.31, 0.5, 0.8],
                metallic: 0.8,
                roughness: 0.,
                emissive: [20., 4., 0.123456789012345],
                normal_scale: 0.,
                occlusion_strength: 0.3,
            }),
        )]),
        expected_revision: Some(4),
        dry_run: false,
    }
}
fn asset() -> AssetId {
    SequenceIdGenerator::new(81191).generate()
}
fn params(r: &mut SemanticActionRequest) -> &mut BTreeMap<SemanticName, SemanticValue> {
    let SemanticValue::Object(p) = r.arguments.get_mut(&name(PARAMETER)).unwrap() else {
        panic!()
    };
    p
}
#[test]
fn six_parameters_preserve_complete_bindings_and_generate_reversible_complete_diff() {
    let a = asset();
    let before = material();
    let bytes = before.encode().unwrap();
    let r = request(a);
    let applied = apply(a, &bytes, 4, &r).unwrap();
    let after = AssetDocument::decode(&applied.bytes).unwrap();
    let (AssetData::Material(old), AssetData::Material(new)) = (&before.data, &after.data) else {
        panic!()
    };
    assert_eq!(new.model, parameters(&r).unwrap());
    assert_eq!(old.alpha, new.alpha);
    assert_eq!(old.double_sided, new.double_sided);
    assert_eq!(old.textures, new.textures);
    assert_eq!(before.schema_id, after.schema_id);
    assert_eq!(before.format_generation, after.format_generation);
    assert_eq!(applied.diff.changes.len(), 6);
    for change in &applied.diff.changes {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before,
            after,
        } = change
        else {
            panic!("unexpected change {change:?}")
        };
        assert_eq!(target, &root_ref(a));
        assert!(property.as_str().starts_with("material.pbr."));
        assert!(before.is_some() && after.is_some());
    }
    assert_eq!(
        applied.reverse_diff,
        diff_complete_snapshots(
            &snapshot(a, &applied.bytes, 5).unwrap(),
            &snapshot(a, &bytes, 4).unwrap()
        )
        .unwrap()
    );
    let view = snapshot(a, &applied.bytes, 5).unwrap();
    assert_eq!(view.revision, 5);
    assert_eq!(view.nodes[0].affordances.len(), 1);
    assert!(
        view.nodes[0]
            .properties
            .contains_key(&name("material.textures"))
    );
}
#[test]
fn nested_types_unknown_keys_ranges_and_nonfinite_colors_are_rejected() {
    let a = asset();
    let bytes = material().encode().unwrap();
    let bad = [
        SemanticValue::Text("0.5".into()),
        SemanticValue::Number(-0.1),
        SemanticValue::Number(1.1),
        SemanticValue::Number(f64::NAN),
        SemanticValue::Number(f64::INFINITY),
    ];
    for value in bad {
        let mut r = request(a);
        params(&mut r).insert(name("metallic"), value);
        assert_eq!(
            apply(a, &bytes, 4, &r).unwrap_err().code,
            ProjectErrorCode::InvalidRequest
        );
    }
    for field in ["base_color", "emissive"] {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.] {
            let mut r = request(a);
            let SemanticValue::List(values) = params(&mut r).get_mut(&name(field)).unwrap() else {
                panic!()
            };
            values[0] = SemanticValue::Number(bad);
            assert_eq!(
                apply(a, &bytes, 4, &r).unwrap_err().code,
                ProjectErrorCode::InvalidRequest
            );
        }
    }
    for field in ["base_color", "emissive"] {
        let mut r = request(a);
        params(&mut r).insert(
            name(field),
            SemanticValue::List(vec![SemanticValue::Number(0.)]),
        );
        assert!(apply(a, &bytes, 4, &r).is_err());
    }
    let mut r = request(a);
    params(&mut r).remove(&name("metallic"));
    params(&mut r).insert(name("unknown"), SemanticValue::Number(0.));
    assert!(apply(a, &bytes, 4, &r).is_err());
    let mut r = request(a);
    r.arguments.insert(name("unknown"), SemanticValue::Null);
    assert!(apply(a, &bytes, 4, &r).is_err());
    let mut r = request(a);
    params(&mut r).insert(name("normal_scale"), SemanticValue::Number(-0.1));
    assert!(apply(a, &bytes, 4, &r).is_err());
}
#[test]
fn full_identity_author_revision_model_budget_and_noop_are_enforced() {
    let a = asset();
    let before = material();
    let bytes = before.encode().unwrap();
    for target in [
        SemanticRef::persistent(name("resource3d.document"), a.into_raw()),
        SemanticRef::document_path(
            name("material.document"),
            a.into_raw(),
            SemanticPath::new("resource3d/root").unwrap(),
        ),
        SemanticRef::document_path(
            name("resource3d.document"),
            SequenceIdGenerator::new(84929)
                .generate::<AssetId>()
                .into_raw(),
            SemanticPath::new("resource3d/root").unwrap(),
        ),
        SemanticRef::document_path(
            name("resource3d.document"),
            a.into_raw(),
            SemanticPath::new("resource3d/other").unwrap(),
        ),
    ] {
        let mut r = request(a);
        r.target = target;
        assert_eq!(
            apply(a, &bytes, 4, &r).unwrap_err().code,
            ProjectErrorCode::InvalidTarget
        );
    }
    let mut r = request(a);
    r.expected_revision = Some(3);
    assert_eq!(
        apply(a, &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::RevisionConflict
    );
    r.expected_revision = None;
    assert_eq!(
        apply(a, &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::InvalidRequest
    );
    let mut unlit = before.clone();
    let AssetData::Material(m) = &mut unlit.data else {
        panic!()
    };
    m.model = MaterialModel::Unlit { color: [1.; 4] };
    assert_eq!(
        apply(a, &unlit.encode().unwrap(), 4, &request(a))
            .unwrap_err()
            .code,
        ProjectErrorCode::InvalidTarget
    );
    let AssetData::Material(m) = before.data else {
        panic!()
    };
    let mut r = request(a);
    r.arguments.insert(name(PARAMETER), values(&m.model));
    assert_eq!(apply(a, &bytes, 4, &r).unwrap_err().message, NO_CHANGE);
    let mut r = request(a);
    r.arguments.insert(
        name(PARAMETER),
        SemanticValue::List(vec![SemanticValue::Null; 129]),
    );
    assert_eq!(
        apply(a, &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(
        super::super::ThreeDResourceAdapter::new()
            .operation_schema()
            .unwrap()
            .operations
            .len(),
        1
    );
}

#[test]
fn total_string_and_actual_escaped_request_budgets_are_checked_without_encoding_a_vec() {
    let a = asset();
    let bytes = material().encode().unwrap();
    let mut r = request(a);
    params(&mut r).insert(
        name("emissive"),
        SemanticValue::List(vec![SemanticValue::Text("x".repeat(4_000)); 5]),
    );
    assert_eq!(
        apply(a, &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::BudgetExceeded
    );
    let mut r = request(a);
    params(&mut r).insert(name("emissive"), SemanticValue::Text("\0".repeat(3_000)));
    // The decoded string is <16KiB, while its JSON escapes exceed 16KiB.
    assert_eq!(
        apply(a, &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::BudgetExceeded
    );
    let mut sink = RequestBytes(0);
    std::io::Write::write_all(&mut sink, &[b'x'; MAX_ACTION_BYTES]).unwrap();
    assert!(std::io::Write::write_all(&mut sink, b"x").is_err());
    assert_eq!(sink.0, MAX_ACTION_BYTES);
}
