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

#[test]
fn complete_nine_key_definition_and_legacy_commands_preserve_all_new_blocks() {
    let a = asset();
    let mut before = material();
    let AssetData::Material(original) = &mut before.data else {
        panic!()
    };
    let MaterialModel::Pbr { extensions, .. } = &mut original.model else {
        panic!()
    };
    extensions.anisotropy = PbrAnisotropy {
        strength: 0.5,
        rotation: 0.123456789012345,
    };
    extensions.sheen = PbrSheen {
        weight: 0.6,
        roughness: 0.25,
        tint: [0.2, 0.4, 0.6],
    };
    extensions.subsurface = PbrSubsurface {
        weight: 0.7,
        radius: [0.1, 0.2, 0.3],
        scale: 0.75,
        anisotropy: -0.5,
    };
    let expected = *extensions;
    let edit = MaterialDefinitionEdit::from_material(original).unwrap();
    let complete = edit
        .semantic_request(a, 4, SequenceIdGenerator::new(193754).generate())
        .unwrap();
    assert_eq!(definition::parse(original, &complete).unwrap(), edit);
    for key in [
        "ior",
        "specular_weight",
        "specular_color",
        "transmission",
        "clearcoat",
        "volume",
        "anisotropy",
        "sheen",
        "subsurface",
    ] {
        let mut incomplete = complete.clone();
        let SemanticValue::Object(def) = incomplete
            .arguments
            .get_mut(&name(definition::ARGUMENT))
            .unwrap()
        else {
            panic!()
        };
        let SemanticValue::Object(ext) = def.get_mut(&name("extensions")).unwrap() else {
            panic!()
        };
        assert_eq!(ext.len(), 9);
        ext.remove(&name(key));
        assert!(
            definition::parse(original, &incomplete).is_err(),
            "missing {key}"
        );
    }
    let bytes = before.encode().unwrap();
    let mut texture = first_binding(&before);
    texture.transform.rotation = 0.875;
    for command in [
        request(a),
        extension_request(
            a,
            PbrExtensions {
                ior: 2.,
                ..Default::default()
            },
        ),
        texture_request(a, textures::SET, &texture),
    ] {
        let applied = reduce(a, &bytes, 4, &command, None, None).unwrap();
        let AssetData::Material(after) = AssetDocument::decode(&applied.bytes).unwrap().data else {
            panic!()
        };
        let MaterialModel::Pbr {
            extensions: actual, ..
        } = after.model
        else {
            panic!()
        };
        assert_eq!(actual.anisotropy, expected.anisotropy);
        assert_eq!(actual.sheen, expected.sheen);
        assert_eq!(actual.subsurface, expected.subsurface);
        assert_eq!(
            applied.diff,
            diff_complete_snapshots(
                &snapshot(a, &bytes, 4).unwrap(),
                &snapshot(a, &applied.bytes, 5).unwrap()
            )
            .unwrap()
        );
    }
    let applied = apply(
        a,
        &bytes,
        4,
        &anisotropy_request(
            a,
            PbrAnisotropy {
                strength: 0.,
                ..expected.anisotropy
            },
        ),
    )
    .unwrap();
    let AssetData::Material(after) = AssetDocument::decode(&applied.bytes).unwrap().data else {
        panic!()
    };
    let MaterialModel::Pbr {
        extensions: actual, ..
    } = after.model
    else {
        panic!()
    };
    assert_eq!(actual.sheen, expected.sheen);
    assert_eq!(actual.subsurface, expected.subsurface);
    assert_eq!(actual.anisotropy.rotation, expected.anisotropy.rotation);
}

#[test]
fn complete_definition_schema_preflight_is_bounded_before_source_requests() {
    let asset = asset();
    let document = material();
    let AssetData::Material(material) = &document.data else {
        panic!()
    };
    let edit = MaterialDefinitionEdit::from_material(material).unwrap();
    let request = edit
        .semantic_request(asset, 4, SequenceIdGenerator::new(182937).generate())
        .unwrap();
    let parsed = definition::parse(material, &request).unwrap();
    assert_eq!(parsed, edit);
    assert_eq!(
        apply(asset, &document.encode().unwrap(), 4, &request)
            .unwrap_err()
            .code,
        ProjectErrorCode::InvalidRequest
    );
    for case in 0..7 {
        let mut bad = request.clone();
        let SemanticValue::Object(fields) =
            bad.arguments.get_mut(&name(definition::ARGUMENT)).unwrap()
        else {
            panic!()
        };
        match case {
            0 => {
                fields.insert(name("extra"), SemanticValue::Null);
            }
            1 => {
                fields.insert(name("double_sided"), SemanticValue::Integer(1));
            }
            2 => {
                let SemanticValue::Object(alpha) = fields.get_mut(&name("alpha")).unwrap() else {
                    panic!()
                };
                alpha.insert(name("cutoff"), SemanticValue::Number(f64::NAN));
            }
            3 => {
                let SemanticValue::Object(ext) = fields.get_mut(&name("extensions")).unwrap()
                else {
                    panic!()
                };
                ext.insert(name("ior"), SemanticValue::Number(0.5));
            }
            4 => {
                let SemanticValue::List(textures) = fields.get_mut(&name("textures")).unwrap()
                else {
                    panic!()
                };
                let first = textures[0].clone();
                textures.extend(std::iter::repeat_n(
                    first,
                    cell_3d::asset::TextureUsage::MAX_PBR_BINDINGS,
                ));
            }
            5 => {
                fields.insert(
                    name("extra"),
                    SemanticValue::List(vec![SemanticValue::Null; 1025]),
                );
            }
            6 => {
                fields.insert(
                    name("extra"),
                    SemanticValue::List(vec![SemanticValue::Number(1.); 257]),
                );
            }
            _ => unreachable!(),
        }
        assert!(
            source_requirements(
                asset,
                &document.encode().unwrap(),
                &bad,
                &Default::default()
            )
            .is_err(),
            "case {case}"
        );
    }
}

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
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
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
                extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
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
    assert_eq!(new.model.base_parameters(), Some(parameters(&r).unwrap()));
    assert_eq!(old.alpha, new.alpha);
    assert_eq!(old.double_sided, new.double_sided);
    assert_eq!(old.textures, new.textures);
    assert_eq!(before.schema_id, after.schema_id);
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
    assert_eq!(
        view.nodes
            .iter()
            .find(|n| n.reference == root_ref(a))
            .unwrap()
            .affordances
            .len(),
        5
    );
    assert!(
        view.nodes
            .iter()
            .find(|n| n.reference == root_ref(a))
            .unwrap()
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
        7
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

fn texture_request(
    asset: AssetId,
    operation: &str,
    binding: &TextureBinding,
) -> SemanticActionRequest {
    let target = if operation == textures::ADD {
        root_ref(asset)
    } else {
        textures::binding_ref(asset, &binding.id)
    };
    let value = if operation == textures::ADD {
        super::super::ThreeDResourceAdapter::material_texture_binding_add_value(binding).unwrap()
    } else {
        super::super::ThreeDResourceAdapter::material_texture_binding_set_value(binding).unwrap()
    };
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(723123).generate(),
        target,
        operation: name(operation),
        arguments: if operation == textures::REMOVE {
            BTreeMap::new()
        } else {
            BTreeMap::from([(name(textures::ARGUMENT), value)])
        },
        expected_revision: Some(4),
        dry_run: false,
    }
}
fn first_binding(document: &AssetDocument) -> TextureBinding {
    let AssetData::Material(m) = &document.data else {
        panic!()
    };
    m.textures[0].clone()
}
fn binding_fields(
    request: &mut SemanticActionRequest,
) -> &mut BTreeMap<SemanticName, SemanticValue> {
    let SemanticValue::Object(v) = request
        .arguments
        .get_mut(&name(textures::ARGUMENT))
        .unwrap()
    else {
        panic!()
    };
    v
}
#[test]
fn texture_schema_keeps_complete_utf8_identity_order_and_actual_binding_values() {
    let asset = asset();
    let document = material();
    let binding = first_binding(&document);
    let view = snapshot(asset, &document.encode().unwrap(), 4).unwrap();
    let reference = textures::binding_ref(asset, &binding.id);
    let child = view
        .nodes
        .iter()
        .find(|node| node.reference == reference)
        .unwrap();
    assert_eq!(child.affordances.len(), 2);
    assert_eq!(
        child.properties[&name("id")].value,
        SemanticValue::Text(binding.id.as_str().into())
    );
    assert_eq!(child.relations.len(), 3); // containment, Texture identity, exact pin.
    let SemanticIdentity::DocumentPath { document: id, path } = reference.identity else {
        panic!()
    };
    assert_eq!(id, asset.into_raw());
    assert!(!path.as_str().contains("纹理"));
    assert!(path.as_str().starts_with("resource3d/textures/"));
    let root = view
        .nodes
        .iter()
        .find(|node| node.reference == root_ref(asset))
        .unwrap();
    assert_eq!(
        root.properties[&name("texture_order")].value,
        SemanticValue::List(vec![SemanticValue::Text(binding.id.as_str().into())])
    );
    assert!(root.properties.contains_key(&name("material.textures")));
    let schema = schema();
    assert_eq!(schema.operations.len(), 7);
    assert!(schema.operations.iter().all(
        |op| op.action.reversible && op.action.permission == Some(name("project.domain.edit"))
    ));
}
#[test]
fn texture_add_has_no_client_identity_and_requirements_preserve_all_pins() {
    let asset = asset();
    let document = material();
    let old = first_binding(&document);
    let mut new = old.clone();
    new.usage = TextureUsage::Normal;
    new.color_space = ColorSpace::Linear;
    new.channels = TextureChannels::NormalRgbPositiveY;
    new.texture.revision = Some(SequenceIdGenerator::new(921388).generate());
    let mut request = texture_request(asset, textures::ADD, &new);
    assert!(!binding_fields(&mut request).contains_key(&name("id")));
    let bytes = document.encode().unwrap();
    let check = source_requirements(asset, &bytes, &request, &Default::default()).unwrap();
    let cell_project::ProjectDomainRelationCheck::Require(requirements) = check else {
        panic!()
    };
    assert_eq!(requirements.len(), 2);
    assert_eq!(requirements[0].asset, requirements[1].asset);
    assert_ne!(
        requirements[0].pinned_revision,
        requirements[1].pinned_revision
    );
    assert!(
        requirements
            .iter()
            .all(|v| v.expected_kind == Some(db::AssetKind::Texture))
    );
    binding_fields(&mut request).insert(name("id"), SemanticValue::Text(old.id.as_str().into()));
    assert_eq!(
        source_requirements(asset, &bytes, &request, &Default::default())
            .unwrap_err()
            .code,
        ProjectErrorCode::InvalidRequest
    );
    // Even valid add cannot bypass the Project-owned allocation context.
    let request = texture_request(asset, textures::ADD, &new);
    assert!(reduce(asset, &bytes, 4, &request, None, None).is_err());
}
#[test]
fn texture_set_and_remove_preserve_identity_usage_position_and_complete_reverse_diff() {
    let asset = asset();
    let mut document = material();
    let old = first_binding(&document);
    let mut second = old.clone();
    second.id = LocalId::new("second/slotted").unwrap();
    second.usage = TextureUsage::Occlusion;
    second.color_space = ColorSpace::Linear;
    second.channels = TextureChannels::Red;
    let AssetData::Material(m) = &mut document.data else {
        panic!()
    };
    m.textures.push(second.clone());
    let bytes = document.encode().unwrap();
    let mut changed = old.clone();
    changed.texture.revision = None;
    changed.transform.offset = [-0.125, 0.987654321012345];
    changed.transform.scale = [0., -2.];
    changed.sampler.mip = None;
    let request = texture_request(asset, textures::SET, &changed);
    let applied = reduce(asset, &bytes, 4, &request, None, None).unwrap();
    let after = AssetDocument::decode(&applied.bytes).unwrap();
    let AssetData::Material(m) = &after.data else {
        panic!()
    };
    assert_eq!(m.textures, [changed.clone(), second.clone()]);
    assert_eq!(
        applied.reverse_diff,
        diff_complete_snapshots(
            &snapshot(asset, &applied.bytes, 5).unwrap(),
            &snapshot(asset, &bytes, 4).unwrap()
        )
        .unwrap()
    );
    assert!(applied.diff.changes.iter().any(|change|matches!(change,SemanticChange::PropertyChanged {target,..} if *target==textures::binding_ref(asset,&old.id))));
    let removed = reduce(
        asset,
        &bytes,
        4,
        &texture_request(asset, textures::REMOVE, &old),
        None,
        None,
    )
    .unwrap();
    let AssetData::Material(m) = AssetDocument::decode(&removed.bytes).unwrap().data else {
        panic!()
    };
    assert_eq!(m.textures, [second]);
    assert!(
        removed
            .diff
            .changes
            .iter()
            .any(|change| matches!(change, SemanticChange::NodeRemoved { .. }))
    );
    assert_eq!(
        reduce(
            asset,
            &bytes,
            4,
            &texture_request(asset, textures::SET, &old),
            None,
            None
        )
        .unwrap_err()
        .message,
        NO_CHANGE
    );
}
#[test]
fn texture_bad_nested_schema_role_target_and_budget_are_rejected() {
    let asset = asset();
    let document = material();
    let old = first_binding(&document);
    let bytes = document.encode().unwrap();
    for (key, value) in [
        ("uv_set", SemanticValue::Number(1.5)),
        ("uv_set", SemanticValue::Integer(4)),
        ("uv_set", SemanticValue::Integer(9_007_199_254_740_993)),
        ("color_space", SemanticValue::Text("linear".into())),
        ("channels", SemanticValue::Text("rgb".into())),
        ("usage", SemanticValue::Text("mat_cap".into())),
        ("id", SemanticValue::Text("other".into())),
        ("unknown", SemanticValue::Null),
    ] {
        let mut request = texture_request(asset, textures::SET, &old);
        binding_fields(&mut request).insert(name(key), value);
        assert!(
            parsed(asset, &bytes, Some(4), &request).is_err(),
            "accepted {key}"
        );
    }
    let mut request = texture_request(asset, textures::SET, &old);
    let SemanticValue::Object(transform) = binding_fields(&mut request)
        .get_mut(&name("transform"))
        .unwrap()
    else {
        panic!()
    };
    transform.insert(name("rotation"), SemanticValue::Number(f64::INFINITY));
    assert!(parsed(asset, &bytes, Some(4), &request).is_err());
    let mut request = texture_request(asset, textures::SET, &old);
    let SemanticValue::Object(sampler) = binding_fields(&mut request)
        .get_mut(&name("sampler"))
        .unwrap()
    else {
        panic!()
    };
    sampler.remove(&name("mip"));
    assert!(parsed(asset, &bytes, Some(4), &request).is_err());
    for target in [
        root_ref(asset),
        SemanticRef::persistent(name("material.texture_binding"), asset.into_raw()),
        textures::binding_ref(SequenceIdGenerator::new(888888).generate(), &old.id),
    ] {
        let mut request = texture_request(asset, textures::SET, &old);
        request.target = target;
        assert!(parsed(asset, &bytes, Some(4), &request).is_err());
    }
    let mut request = texture_request(asset, textures::SET, &old);
    request.arguments.insert(
        name(textures::ARGUMENT),
        SemanticValue::List(vec![SemanticValue::Null; 129]),
    );
    assert_eq!(
        parsed(asset, &bytes, Some(4), &request).err().unwrap().code,
        ProjectErrorCode::BudgetExceeded
    );
    let mut request = texture_request(asset, textures::REMOVE, &old);
    request
        .arguments
        .insert(name(textures::ARGUMENT), SemanticValue::Null);
    assert!(parsed(asset, &bytes, Some(4), &request).is_err());
}

#[test]
fn nonneutral_extensions_survive_six_field_reducer_and_noop() {
    let a = asset();
    let mut before = material();
    let AssetData::Material(m) = &mut before.data else {
        panic!()
    };
    let MaterialModel::Pbr { extensions, .. } = &mut m.model else {
        panic!()
    };
    *extensions = PbrExtensions {
        sheen: Default::default(),
        ior: 0.,
        specular_weight: 0.4,
        specular_color: [2., 0.3, 1.],
        transmission: PbrTransmission {
            factor: 0.375,
            ..Default::default()
        },
        clearcoat: Default::default(),
        volume: Default::default(),
        anisotropy: PbrAnisotropy {
            strength: 0.6,
            rotation: -0.75,
        },
        subsurface: Default::default(),
    };
    let extension = *extensions;
    let bytes = before.encode().unwrap();
    let r = request(a);
    let applied = apply(a, &bytes, 4, &r).unwrap();
    let after = AssetDocument::decode(&applied.bytes).unwrap();
    let AssetData::Material(m) = after.data else {
        panic!()
    };
    assert!(matches!(m.model,MaterialModel::Pbr {extensions,..} if extensions==extension));
    assert_eq!(applied.diff.changes.len(), 6);
    let view = snapshot(a, &applied.bytes, 5).unwrap();
    let prop = &view
        .nodes
        .iter()
        .find(|n| n.reference == root_ref(a))
        .unwrap()
        .properties[&name("material.pbr.extensions")];
    assert!(prop.mutable);
    let mut noop = r;
    noop.expected_revision = Some(5);
    assert!(
        apply(a, &applied.bytes, 5, &noop)
            .unwrap_err()
            .message
            .contains(NO_CHANGE)
    );
    assert_eq!(
        applied.reverse_diff,
        diff_complete_snapshots(&view, &snapshot(a, &bytes, 4).unwrap()).unwrap()
    );
}

fn extension_request(asset: AssetId, value: PbrExtensions) -> SemanticActionRequest {
    let mut request = request(asset);
    request.operation = name(EXTENSIONS_OPERATION);
    request.arguments = BTreeMap::from([(
        name(EXTENSIONS_PARAMETER),
        SemanticValue::Object(BTreeMap::from([
            (name("ior"), SemanticValue::Number(value.ior)),
            (
                name("specular_weight"),
                SemanticValue::Number(value.specular_weight),
            ),
            (
                name("specular_color"),
                SemanticValue::List(value.specular_color.map(SemanticValue::Number).to_vec()),
            ),
        ])),
    )]);
    request
}

#[test]
fn definition_transmission_complete_diff_legacy_and_binding_preservation_and_nochange() {
    let a = asset();
    let before = material();
    let AssetData::Material(original) = &before.data else {
        panic!()
    };
    let mut edit = MaterialDefinitionEdit::from_material(original).unwrap();
    edit.extensions.transmission.factor = 0.123456789012345;
    let request = edit
        .semantic_request(a, 4, SequenceIdGenerator::new(67123).generate())
        .unwrap();
    let applied = reduce(a, &before.encode().unwrap(), 4, &request, None, None).unwrap();
    assert_eq!(applied.diff.changes.len(), 1);
    let after = AssetDocument::decode(&applied.bytes).unwrap();
    assert_eq!(after.references(), before.references());
    let before_snapshot = snapshot(a, &before.encode().unwrap(), 4).unwrap();
    let after_snapshot = snapshot(a, &applied.bytes, 5).unwrap();
    assert_eq!(
        applied.reverse_diff,
        diff_complete_snapshots(&after_snapshot, &before_snapshot).unwrap()
    );
    let SemanticChange::PropertyChanged {
        property,
        before: Some(old),
        after: Some(new),
        ..
    } = &applied.diff.changes[0]
    else {
        panic!()
    };
    assert_eq!(property.as_str(), "material.pbr.extensions");
    assert_eq!(old, &extension_value(&PbrExtensions::NEUTRAL));
    assert_eq!(new, &extension_value(&edit.extensions));
    let mut noop = request.clone();
    noop.expected_revision = Some(5);
    assert_eq!(
        reduce(a, &applied.bytes, 5, &noop, None, None)
            .unwrap_err()
            .message,
        NO_CHANGE
    );

    let mut legacy = extension_request(a, edit.extensions);
    legacy.expected_revision = Some(5);
    assert_eq!(
        apply(a, &applied.bytes, 5, &legacy).unwrap_err().message,
        NO_CHANGE
    );
    let mut old_three = edit.extensions;
    old_three.specular_weight = 0.4;
    legacy = extension_request(a, old_three);
    legacy.expected_revision = Some(5);
    let old_edit = apply(a, &applied.bytes, 5, &legacy).unwrap();
    let decoded = AssetDocument::decode(&old_edit.bytes).unwrap();
    let AssetData::Material(actual) = &decoded.data else {
        panic!()
    };
    assert_eq!(
        MaterialDefinitionEdit::from_material(actual)
            .unwrap()
            .extensions,
        old_three
    );
    assert_eq!(actual.textures, original.textures);

    let mut remove = texture_request(a, textures::REMOVE, &first_binding(&decoded));
    remove.expected_revision = Some(6);
    let removed = reduce(a, &old_edit.bytes, 6, &remove, None, None).unwrap();
    let AssetData::Material(removed_material) = AssetDocument::decode(&removed.bytes).unwrap().data
    else {
        panic!()
    };
    assert_eq!(
        MaterialDefinitionEdit::from_material(&removed_material)
            .unwrap()
            .extensions,
        old_three
    );
    let SemanticValue::Object(fields) = legacy
        .arguments
        .get_mut(&name(EXTENSIONS_PARAMETER))
        .unwrap()
    else {
        panic!()
    };
    fields.insert(name("transmission"), SemanticValue::Null);
    assert!(apply(a, &old_edit.bytes, 6, &legacy).is_err()); // exact three remains strict.
}

#[test]
fn full_transmission_schema_range_and_budget_fail_before_source_requirements() {
    let a = asset();
    let before = material();
    let AssetData::Material(original) = &before.data else {
        panic!()
    };
    let edit = MaterialDefinitionEdit::from_material(original).unwrap();
    let valid = edit
        .semantic_request(a, 4, SequenceIdGenerator::new(81712).generate())
        .unwrap();
    request_budget(&valid).unwrap();
    for case in 0..10 {
        let mut invalid_request = valid.clone();
        let SemanticValue::Object(definition) = invalid_request
            .arguments
            .get_mut(&name(definition::ARGUMENT))
            .unwrap()
        else {
            panic!()
        };
        let SemanticValue::Object(extensions) = definition.get_mut(&name("extensions")).unwrap()
        else {
            panic!()
        };
        if case == 0 {
            extensions.insert(name("transmission"), SemanticValue::Null);
        } else {
            let SemanticValue::Object(block) = extensions.get_mut(&name("transmission")).unwrap()
            else {
                panic!()
            };
            match case {
                1 => {
                    block.insert(name("profile"), SemanticValue::Text("volume".into()));
                }
                2 => {
                    block.insert(name("profile"), SemanticValue::Null);
                }
                3 => {
                    block.insert(name("factor"), SemanticValue::Text("0.5".into()));
                }
                4 => {
                    block.insert(name("factor"), SemanticValue::Number(-f64::MIN_POSITIVE));
                }
                5 => {
                    block.insert(name("factor"), SemanticValue::Number(1f64.next_up()));
                }
                6 => {
                    block.insert(name("factor"), SemanticValue::Number(f64::NAN));
                }
                7 => {
                    block.insert(name("extra"), SemanticValue::Null);
                }
                8 => {
                    block.remove(&name("factor"));
                }
                9 => {
                    block.insert(
                        name("profile"),
                        SemanticValue::Text("x".repeat(16 * 1024 + 1)),
                    );
                }
                _ => unreachable!(),
            }
        }
        assert!(
            source_requirements(
                a,
                &before.encode().unwrap(),
                &invalid_request,
                &Default::default()
            )
            .is_err(),
            "case {case}"
        );
    }
}
#[test]
fn extension_operation_preserves_base_fields_references_and_complete_reversible_diff() {
    let a = asset();
    let before = material();
    let bytes = before.encode().unwrap();
    assert_eq!(
        apply(a, &bytes, 4, &extension_request(a, PbrExtensions::NEUTRAL))
            .unwrap_err()
            .message,
        NO_CHANGE
    );
    let value = PbrExtensions {
        sheen: Default::default(),
        ior: 0.,
        specular_weight: 0.123456789012345,
        specular_color: [3., 0.2, f64::MAX],
        transmission: Default::default(),
        clearcoat: Default::default(),
        volume: Default::default(),
        anisotropy: Default::default(),
        subsurface: Default::default(),
    };
    let request = extension_request(a, value);
    let applied = apply(a, &bytes, 4, &request).unwrap();
    let after = AssetDocument::decode(&applied.bytes).unwrap();
    assert_eq!(after.references(), before.references());
    let (AssetData::Material(old), AssetData::Material(new)) = (&before.data, &after.data) else {
        panic!()
    };
    assert_eq!(new.model.base_parameters(), old.model.base_parameters());
    assert_eq!(
        (&new.alpha, new.double_sided, &new.textures),
        (&old.alpha, old.double_sided, &old.textures)
    );
    assert!(matches!(new.model,MaterialModel::Pbr {extensions,..} if extensions==value));
    assert_eq!(applied.diff.changes.len(), 1);
    assert!(
        matches!(&applied.diff.changes[0],SemanticChange::PropertyChanged {property,before:Some(_),after:Some(_),..} if property.as_str()=="material.pbr.extensions")
    );
    let snapshot_after = snapshot(a, &applied.bytes, 5).unwrap();
    assert_eq!(
        applied.reverse_diff,
        diff_complete_snapshots(&snapshot_after, &snapshot(a, &bytes, 4).unwrap()).unwrap()
    );
    let root = snapshot_after
        .nodes
        .iter()
        .find(|n| n.reference == root_ref(a))
        .unwrap();
    assert!(root.properties[&name("material.pbr.extensions")].mutable);
    assert!(
        root.affordances
            .iter()
            .any(|action| action.operation.as_str() == EXTENSIONS_OPERATION)
    );
    let mut noop = request;
    noop.expected_revision = Some(5);
    assert_eq!(
        reduce(a, &applied.bytes, 5, &noop, None, None)
            .unwrap_err()
            .message,
        NO_CHANGE
    );
    let mut reset = extension_request(a, PbrExtensions::NEUTRAL);
    reset.expected_revision = Some(5);
    let restored = apply(a, &applied.bytes, 5, &reset).unwrap();
    assert_eq!(restored.bytes, bytes);
}
#[test]
fn extension_operation_requires_exact_fields_legal_numbers_and_valid_owner() {
    let a = asset();
    let bytes = material().encode().unwrap();
    let valid = extension_request(
        a,
        PbrExtensions {
            sheen: Default::default(),
            ior: 1.123456789012345,
            specular_weight: 0.8,
            specular_color: [2., 3., 4.],
            transmission: Default::default(),
            clearcoat: Default::default(),
            volume: Default::default(),
            anisotropy: Default::default(),
            subsurface: Default::default(),
        },
    );
    for value in [
        PbrExtensions {
            ior: 0.5,
            ..Default::default()
        },
        PbrExtensions {
            ior: f64::INFINITY,
            ..Default::default()
        },
        PbrExtensions {
            specular_weight: 1.1,
            ..Default::default()
        },
        PbrExtensions {
            specular_color: [-1., 0., 0.],
            ..Default::default()
        },
        PbrExtensions {
            specular_color: [0., f64::NAN, 0.],
            ..Default::default()
        },
    ] {
        assert!(apply(a, &bytes, 4, &extension_request(a, value)).is_err());
    }
    for field in ["ior", "specular_weight", "specular_color"] {
        let mut r = valid.clone();
        let SemanticValue::Object(fields) =
            r.arguments.get_mut(&name(EXTENSIONS_PARAMETER)).unwrap()
        else {
            panic!()
        };
        fields.remove(&name(field));
        assert!(apply(a, &bytes, 4, &r).is_err());
        let mut r = valid.clone();
        let SemanticValue::Object(fields) =
            r.arguments.get_mut(&name(EXTENSIONS_PARAMETER)).unwrap()
        else {
            panic!()
        };
        fields.insert(name(field), SemanticValue::Null);
        assert!(apply(a, &bytes, 4, &r).is_err());
    }
    let mut extra = valid.clone();
    let SemanticValue::Object(fields) = extra
        .arguments
        .get_mut(&name(EXTENSIONS_PARAMETER))
        .unwrap()
    else {
        panic!()
    };
    fields.insert(name("unknown"), SemanticValue::Number(1.));
    assert!(apply(a, &bytes, 4, &extra).is_err());
    let mut wrong = valid.clone();
    wrong.target = root_ref(SequenceIdGenerator::new(91234).generate());
    assert!(apply(a, &bytes, 4, &wrong).is_err());
    let mut stale = valid.clone();
    stale.expected_revision = Some(3);
    assert!(apply(a, &bytes, 4, &stale).is_err());
    let mut unlit = material();
    let AssetData::Material(m) = &mut unlit.data else {
        panic!()
    };
    m.model = MaterialModel::Unlit { color: [1.; 4] };
    assert!(apply(a, &unlit.encode().unwrap(), 4, &valid).is_err());
}

#[test]
fn clearcoat_full_definition_diff_and_legacy_fields_preserve_disabled_author_values() {
    let a = asset();
    let before = material();
    let bytes = before.encode().unwrap();
    let AssetData::Material(original) = &before.data else {
        panic!()
    };
    let mut edit = MaterialDefinitionEdit::from_material(original).unwrap();
    edit.extensions.clearcoat = PbrClearcoat {
        weight: 0.,
        roughness: 0.123456789012345,
        ior: 0.,
        tint: [0.25, 0.5, 0.75],
    };
    let request = edit
        .semantic_request(a, 4, SequenceIdGenerator::new(837521).generate())
        .unwrap();
    let parsed = definition::parse(original, &request).unwrap();
    assert_eq!(parsed, edit);
    let applied = reduce(a, &bytes, 4, &request, None, None).unwrap();
    assert_eq!(applied.diff.changes.len(), 1);
    let with_coat = AssetDocument::decode(&applied.bytes).unwrap();
    // The old exact-three-key reducer edits only IOR/specular, including when a
    // disabled new extension has non-default author parameters.
    let mut legacy = extension_request(
        a,
        PbrExtensions {
            ior: 2.,
            ..Default::default()
        },
    );
    legacy.expected_revision = Some(4);
    let result = apply(a, &with_coat.encode().unwrap(), 4, &legacy).unwrap();
    let AssetData::Material(after) = AssetDocument::decode(&result.bytes).unwrap().data else {
        panic!()
    };
    let MaterialModel::Pbr {
        extensions: actual, ..
    } = after.model
    else {
        panic!()
    };
    assert_eq!(actual.clearcoat, edit.extensions.clearcoat);
    assert_eq!(actual.transmission, edit.extensions.transmission);
    assert_eq!(actual.ior, 2.);
    let snapshot_before = snapshot(a, &bytes, 4).unwrap();
    let snapshot_after = snapshot(a, &with_coat.encode().unwrap(), 5).unwrap();
    let changes = diff_complete_snapshots(&snapshot_before, &snapshot_after).unwrap();
    let value = changes
        .changes
        .iter()
        .find_map(|change| match change {
            SemanticChange::PropertyChanged {
                property,
                after: Some(value),
                ..
            } if property.as_str() == "material.pbr.extensions" => Some(value),
            _ => None,
        })
        .unwrap();
    assert_eq!(value, &extension_value(&edit.extensions));
}
#[test]
fn clearcoat_definition_requires_complete_block_and_reuses_existing_budget() {
    let a = asset();
    let doc = material();
    let AssetData::Material(material) = &doc.data else {
        panic!()
    };
    let request = MaterialDefinitionEdit::from_material(material)
        .unwrap()
        .semantic_request(a, 4, SequenceIdGenerator::new(837522).generate())
        .unwrap();
    for field in ["weight", "roughness", "ior", "tint"] {
        let mut bad = request.clone();
        let SemanticValue::Object(def) =
            bad.arguments.get_mut(&name(definition::ARGUMENT)).unwrap()
        else {
            panic!()
        };
        let SemanticValue::Object(ext) = def.get_mut(&name("extensions")).unwrap() else {
            panic!()
        };
        let SemanticValue::Object(coat) = ext.get_mut(&name("clearcoat")).unwrap() else {
            panic!()
        };
        coat.remove(&name(field));
        assert!(definition::parse(material, &bad).is_err());
    }
    let mut bad = request;
    let SemanticValue::Object(def) = bad.arguments.get_mut(&name(definition::ARGUMENT)).unwrap()
    else {
        panic!()
    };
    let SemanticValue::Object(ext) = def.get_mut(&name("extensions")).unwrap() else {
        panic!()
    };
    let SemanticValue::Object(coat) = ext.get_mut(&name("clearcoat")).unwrap() else {
        panic!()
    };
    coat.insert(name("ior"), SemanticValue::Integer(9_007_199_254_740_993));
    assert!(definition::parse(material, &bad).is_err());
}

#[test]
fn solid_definition_profile_volume_diff_and_legacy_extension_preservation() {
    let a = asset();
    let before = material();
    let bytes = before.encode().unwrap();
    let AssetData::Material(original) = &before.data else {
        panic!()
    };
    let mut edit = MaterialDefinitionEdit::from_material(original).unwrap();
    edit.extensions.transmission = PbrTransmission {
        profile: PbrTransmissionProfile::Solid,
        factor: 1.,
    };
    edit.extensions.volume = PbrVolume {
        attenuation_color: [0.125, 0.5, 0.75],
        attenuation_distance: 0.123456789012345,
    };
    let request = edit
        .semantic_request(a, 4, SequenceIdGenerator::new(837523).generate())
        .unwrap();
    assert_eq!(definition::parse(original, &request).unwrap(), edit);
    let applied = reduce(a, &bytes, 4, &request, None, None).unwrap();
    assert_eq!(applied.diff.changes.len(), 1);
    let snapshot_after = snapshot(a, &applied.bytes, 5).unwrap();
    let complete =
        diff_complete_snapshots(&snapshot(a, &bytes, 4).unwrap(), &snapshot_after).unwrap();
    assert_eq!(complete.changes, applied.diff.changes);
    let legacy = extension_request(
        a,
        PbrExtensions {
            ior: 2.,
            ..Default::default()
        },
    );
    let preserved = apply(a, &applied.bytes, 4, &legacy).unwrap();
    let AssetData::Material(after) = AssetDocument::decode(&preserved.bytes).unwrap().data else {
        panic!()
    };
    let MaterialModel::Pbr { extensions, .. } = after.model else {
        panic!()
    };
    assert_eq!(extensions.transmission, edit.extensions.transmission);
    assert_eq!(extensions.volume, edit.extensions.volume);
    assert_eq!(extensions.ior, 2.);
    let SemanticValue::Object(fields) = extension_value(&extensions) else {
        panic!()
    };
    let SemanticValue::Object(transmission) = &fields[&name("transmission")] else {
        panic!()
    };
    assert_eq!(
        transmission[&name("profile")],
        SemanticValue::Text("solid".into())
    );
}

#[test]
fn solid_definition_strict_volume_shape_and_range_fail_before_sources() {
    let a = asset();
    let doc = material();
    let AssetData::Material(material) = &doc.data else {
        panic!()
    };
    let mut edit = MaterialDefinitionEdit::from_material(material).unwrap();
    edit.extensions.transmission.profile = PbrTransmissionProfile::Solid;
    let request = edit
        .semantic_request(a, 4, SequenceIdGenerator::new(837524).generate())
        .unwrap();
    for case in 0..8 {
        let mut bad = request.clone();
        let SemanticValue::Object(def) =
            bad.arguments.get_mut(&name(definition::ARGUMENT)).unwrap()
        else {
            panic!()
        };
        let SemanticValue::Object(ext) = def.get_mut(&name("extensions")).unwrap() else {
            panic!()
        };
        if case == 0 {
            ext.remove(&name("volume"));
        } else if case == 1 {
            let SemanticValue::Object(transmission) = ext.get_mut(&name("transmission")).unwrap()
            else {
                panic!()
            };
            transmission.insert(name("profile"), SemanticValue::Text("thick".into()));
        } else {
            let SemanticValue::Object(volume) = ext.get_mut(&name("volume")).unwrap() else {
                panic!()
            };
            match case {
                2 => {
                    volume.remove(&name("attenuation_color"));
                }
                3 => {
                    volume.insert(name("extra"), SemanticValue::Null);
                }
                4 => {
                    volume.insert(name("attenuation_distance"), SemanticValue::Number(0.));
                }
                5 => {
                    volume.insert(name("attenuation_distance"), SemanticValue::Number(-1.));
                }
                6 => {
                    volume.insert(
                        name("attenuation_color"),
                        SemanticValue::List(vec![SemanticValue::Number(1.01); 3]),
                    );
                }
                7 => {
                    volume.insert(
                        name("attenuation_distance"),
                        SemanticValue::Integer(9_007_199_254_740_993),
                    );
                }
                _ => unreachable!(),
            }
        }
        assert!(definition::parse(material, &bad).is_err(), "case {case}");
    }
}

fn anisotropy_request(asset: AssetId, value: PbrAnisotropy) -> SemanticActionRequest {
    let mut request = request(asset);
    request.operation = name(ANISOTROPY_OPERATION);
    request.arguments = BTreeMap::from([(name(ANISOTROPY_PARAMETER), anisotropy_value(&value))]);
    request
}
#[test]
fn anisotropy_operation_full_definition_diff_noop_and_other_operations_preserve_values() {
    let a = asset();
    let before = material();
    let bytes = before.encode().unwrap();
    let value = PbrAnisotropy {
        strength: 0.7,
        rotation: 0.123456789012345,
    };
    let rotation_only = anisotropy_request(
        a,
        PbrAnisotropy {
            strength: 0.,
            ..value
        },
    );
    let rotated = apply(a, &bytes, 4, &rotation_only).unwrap();
    assert_eq!(
        rotated.diff.changes.len(),
        1,
        "disabled direction changes are still author changes"
    );
    let request = anisotropy_request(a, value);
    let applied = apply(a, &bytes, 4, &request).unwrap();
    assert_eq!(applied.diff.changes.len(), 1);
    assert_eq!(
        applied.diff,
        diff_complete_snapshots(
            &snapshot(a, &bytes, 4).unwrap(),
            &snapshot(a, &applied.bytes, 5).unwrap()
        )
        .unwrap()
    );
    assert_eq!(
        applied.reverse_diff,
        diff_complete_snapshots(
            &snapshot(a, &applied.bytes, 5).unwrap(),
            &snapshot(a, &bytes, 4).unwrap()
        )
        .unwrap()
    );
    let AssetData::Material(original) = before.data else {
        panic!()
    };
    let mut definition = MaterialDefinitionEdit::from_material(&original).unwrap();
    definition.extensions.anisotropy = value;
    let full = definition
        .semantic_request(a, 4, SequenceIdGenerator::new(827529).generate())
        .unwrap();
    assert_eq!(definition::parse(&original, &full).unwrap(), definition);
    assert_eq!(
        reduce(a, &bytes, 4, &full, None, None).unwrap().bytes,
        applied.bytes
    );
    let mut noop = request.clone();
    noop.expected_revision = Some(5);
    assert_eq!(
        apply(a, &applied.bytes, 5, &noop).unwrap_err().message,
        NO_CHANGE
    );
    let mut disabled = anisotropy_request(
        a,
        PbrAnisotropy {
            strength: 0.,
            ..value
        },
    );
    disabled.expected_revision = Some(5);
    let disabled = apply(a, &applied.bytes, 5, &disabled).unwrap();
    let mut legacy = extension_request(
        a,
        PbrExtensions {
            ior: 2.,
            ..Default::default()
        },
    );
    legacy.expected_revision = Some(6);
    let legacy = apply(a, &disabled.bytes, 6, &legacy).unwrap();
    let AssetData::Material(after) = AssetDocument::decode(&legacy.bytes).unwrap().data else {
        panic!()
    };
    let MaterialModel::Pbr { extensions, .. } = after.model else {
        panic!()
    };
    assert_eq!(
        extensions.anisotropy,
        PbrAnisotropy {
            strength: 0.,
            ..value
        }
    );
    assert_eq!(
        after.model.base_parameters(),
        original.model.base_parameters()
    );
    assert_eq!(after.textures, original.textures);
    assert_eq!(after.alpha, original.alpha);
    let mut binding = first_binding(&AssetDocument::decode(&applied.bytes).unwrap());
    binding.transform.rotation = 0.875;
    let mut texture = texture_request(a, textures::SET, &binding);
    texture.expected_revision = Some(5);
    let changed_texture = reduce(a, &applied.bytes, 5, &texture, None, None).unwrap();
    let AssetData::Material(changed) = AssetDocument::decode(&changed_texture.bytes).unwrap().data
    else {
        panic!()
    };
    assert!(
        matches!(changed.model, MaterialModel::Pbr { extensions, .. } if extensions.anisotropy == value)
    );
}
#[test]
fn anisotropy_action_rejects_incomplete_unknown_invalid_and_stale_inputs_before_sources() {
    let a = asset();
    let doc = material();
    let bytes = doc.encode().unwrap();
    let valid = anisotropy_request(
        a,
        PbrAnisotropy {
            strength: 0.7,
            rotation: 1.25,
        },
    );
    for field in ["strength", "rotation"] {
        for replacement in [
            None,
            Some(SemanticValue::Null),
            Some(SemanticValue::Text("0.5".into())),
            Some(SemanticValue::Number(f64::NAN)),
            Some(SemanticValue::Integer(9_007_199_254_740_993)),
        ] {
            let mut bad = valid.clone();
            let SemanticValue::Object(fields) =
                bad.arguments.get_mut(&name(ANISOTROPY_PARAMETER)).unwrap()
            else {
                panic!()
            };
            if let Some(value) = replacement {
                fields.insert(name(field), value);
            } else {
                fields.remove(&name(field));
            }
            assert!(source_requirements(a, &bytes, &bad, &Default::default()).is_err());
        }
    }
    for value in [
        PbrAnisotropy {
            strength: -0.1,
            rotation: 0.,
        },
        PbrAnisotropy {
            strength: 1.01,
            rotation: 0.,
        },
        PbrAnisotropy {
            strength: 0.,
            rotation: 4.,
        },
        PbrAnisotropy {
            strength: 0.,
            rotation: -4.,
        },
    ] {
        assert!(apply(a, &bytes, 4, &anisotropy_request(a, value)).is_err());
    }
    let mut bad = valid.clone();
    let SemanticValue::Object(fields) = bad.arguments.get_mut(&name(ANISOTROPY_PARAMETER)).unwrap()
    else {
        panic!()
    };
    fields.insert(name("extra"), SemanticValue::Null);
    assert!(apply(a, &bytes, 4, &bad).is_err());
    let mut stale = valid.clone();
    stale.expected_revision = Some(3);
    assert_eq!(
        apply(a, &bytes, 4, &stale).unwrap_err().code,
        ProjectErrorCode::RevisionConflict
    );
    let mut wrong = valid;
    wrong.target = root_ref(SequenceIdGenerator::new(873921).generate());
    assert_eq!(
        apply(a, &bytes, 4, &wrong).unwrap_err().code,
        ProjectErrorCode::InvalidTarget
    );
    let AssetData::Material(material) = doc.data else {
        panic!()
    };
    let full = MaterialDefinitionEdit::from_material(&material)
        .unwrap()
        .semantic_request(a, 4, SequenceIdGenerator::new(827530).generate())
        .unwrap();
    for field in [None, Some("strength"), Some("rotation")] {
        let mut bad = full.clone();
        let SemanticValue::Object(def) =
            bad.arguments.get_mut(&name(definition::ARGUMENT)).unwrap()
        else {
            panic!()
        };
        let SemanticValue::Object(ext) = def.get_mut(&name("extensions")).unwrap() else {
            panic!()
        };
        if let Some(field) = field {
            let SemanticValue::Object(anisotropy) = ext.get_mut(&name("anisotropy")).unwrap()
            else {
                panic!()
            };
            anisotropy.remove(&name(field));
        } else {
            ext.remove(&name("anisotropy"));
        }
        assert!(source_requirements(a, &bytes, &bad, &Default::default()).is_err());
    }
}

#[test]
fn sheen_full_definition_diff_and_legacy_fields_preserve_disabled_author_values() {
    let a = asset();
    let before = material();
    let bytes = before.encode().unwrap();
    let AssetData::Material(original) = &before.data else {
        panic!()
    };
    let mut edit = MaterialDefinitionEdit::from_material(original).unwrap();
    edit.extensions.sheen = cell_3d::asset::PbrSheen {
        weight: 0.,
        roughness: 0.123456789012345,
        tint: [0.25, 0.5, 0.75],
    };
    let request = edit
        .semantic_request(a, 4, SequenceIdGenerator::new(837531).generate())
        .unwrap();
    let parsed = definition::parse(original, &request).unwrap();
    assert_eq!(parsed, edit);
    let applied = reduce(a, &bytes, 4, &request, None, None).unwrap();
    assert_eq!(applied.diff.changes.len(), 1);
    let with_coat = AssetDocument::decode(&applied.bytes).unwrap();
    // The old exact-three-key reducer edits only IOR/specular, including when a
    // disabled new extension has non-default author parameters.
    let mut legacy = extension_request(
        a,
        PbrExtensions {
            ior: 2.,
            ..Default::default()
        },
    );
    legacy.expected_revision = Some(4);
    let result = apply(a, &with_coat.encode().unwrap(), 4, &legacy).unwrap();
    let AssetData::Material(after) = AssetDocument::decode(&result.bytes).unwrap().data else {
        panic!()
    };
    let MaterialModel::Pbr {
        extensions: actual, ..
    } = after.model
    else {
        panic!()
    };
    assert_eq!(actual.sheen, edit.extensions.sheen);
    assert_eq!(actual.transmission, edit.extensions.transmission);
    assert_eq!(actual.ior, 2.);
    let snapshot_before = snapshot(a, &bytes, 4).unwrap();
    let snapshot_after = snapshot(a, &with_coat.encode().unwrap(), 5).unwrap();
    let changes = diff_complete_snapshots(&snapshot_before, &snapshot_after).unwrap();
    let value = changes
        .changes
        .iter()
        .find_map(|change| match change {
            SemanticChange::PropertyChanged {
                property,
                after: Some(value),
                ..
            } if property.as_str() == "material.pbr.extensions" => Some(value),
            _ => None,
        })
        .unwrap();
    assert_eq!(value, &extension_value(&edit.extensions));
}
