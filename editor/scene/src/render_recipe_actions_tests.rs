use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn id() -> AssetId {
    SequenceIdGenerator::new(751).generate()
}
fn request(field: &str, value: serde_json::Value) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(752).generate(),
        target: root_ref(id()),
        operation: n(&format!("render_recipe.{field}_set")),
        expected_revision: Some(4),
        dry_run: false,
        arguments: BTreeMap::from([(
            n(&format!("render_recipe.{field}")),
            semantic(value).unwrap(),
        )]),
    }
}

#[test]
fn complete_definition_confirm_updates_all_groups_in_one_full_diff_and_noop() {
    let before = RenderRecipeAsset::new();
    let bytes = before.encode().unwrap();
    let mut definition = before.definition();
    definition.source = RecipeSource::Model {
        model: cell_3d::asset::AssetRef {
            asset: id(),
            revision: None,
        },
    };
    definition.environment = RecipeEnvironment::Builtin {
        profile: RecipeBuiltinEnvironment::NeutralStudio,
    };
    definition.settings.trace.environment_intensity = 3.;
    definition.settings.output.exposure_ev = 2.;
    let action = request("definition", serde_json::to_value(&definition).unwrap());
    let result = apply(id(), &bytes, 4, &action).unwrap();
    let after = RenderRecipeAsset::decode(&result.bytes).unwrap();
    assert_eq!(after.definition(), definition);
    assert_eq!(
        result.diff,
        diff_complete_snapshots(
            &snapshot(id(), &bytes, 4).unwrap(),
            &snapshot(id(), &result.bytes, 5).unwrap()
        )
        .unwrap()
    );
    assert_eq!(
        result.reverse_diff,
        diff_complete_snapshots(
            &snapshot(id(), &result.bytes, 5).unwrap(),
            &snapshot(id(), &bytes, 4).unwrap()
        )
        .unwrap()
    );
    let mut same = action;
    same.expected_revision = Some(5);
    assert_eq!(
        apply(id(), &result.bytes, 5, &same).unwrap_err().message,
        NO_CHANGE
    );
    let mut value = serde_json::to_value(&definition).unwrap();
    value.as_object_mut().unwrap().remove("environment");
    assert!(apply(id(), &bytes, 4, &request("definition", value)).is_err());
    let mut invalid = definition;
    invalid.settings.output.size[0] = 0;
    assert!(
        apply(
            id(),
            &bytes,
            4,
            &request("definition", serde_json::to_value(invalid).unwrap())
        )
        .is_err()
    );
    assert_eq!(RenderRecipeAsset::decode(&bytes).unwrap(), before);
}
#[test]
fn complete_settings_source_environment_and_camera_preserve_all_other_fields() {
    let a = RenderRecipeAsset::new();
    let bytes = a.encode().unwrap();
    let mut settings = a.settings.clone();
    settings.trace.environment_intensity = 4.;
    settings.output.exposure_ev = 1.;
    settings.stage = RecipeStage::Parts {
        recipe: StageRecipe::from_preset(StagePreset::HaloStage),
    };
    settings.lighting = RecipeLighting::Lights {
        recipe: StudioRecipe::from_preset(StudioPreset::Product),
    };
    let result = apply(
        id(),
        &bytes,
        4,
        &request("settings", serde_json::to_value(&settings).unwrap()),
    )
    .unwrap();
    let got = RenderRecipeAsset::decode(&result.bytes).unwrap();
    assert_eq!(got.settings, settings);
    assert_eq!(got.source, a.source);
    assert_eq!(got.environment, a.environment);
    assert!(!result.diff.changes.is_empty());
    assert!(!result.reverse_diff.changes.is_empty());
    let after = snapshot(id(), &result.bytes, 5).unwrap();
    assert_eq!(
        result.diff,
        diff_complete_snapshots(&snapshot(id(), &bytes, 4).unwrap(), &after).unwrap()
    );
    let mut camera = a.settings.camera.clone();
    camera.origin[0] = f64::from_bits(0x43ab_cdef_1234_5678);
    let got = apply(
        id(),
        &bytes,
        4,
        &request("camera", serde_json::to_value(camera.clone()).unwrap()),
    )
    .unwrap();
    assert_eq!(
        RenderRecipeAsset::decode(&got.bytes)
            .unwrap()
            .settings
            .camera
            .origin[0]
            .to_bits(),
        camera.origin[0].to_bits()
    );
    for (field, value) in [
        (
            "source",
            serde_json::json!({"kind":"model","model":{"asset":id(),"revision":null}}),
        ),
        (
            "environment",
            serde_json::json!({"kind":"builtin","profile":"cell.neutral-studio-v1"}),
        ),
    ] {
        assert!(apply(id(), &bytes, 4, &request(field, value)).is_ok());
    }
}
#[test]
fn strict_types_ranges_identity_revision_budget_and_noop() {
    let a = RenderRecipeAsset::new();
    let bytes = a.encode().unwrap();
    let same = request("settings", serde_json::to_value(&a.settings).unwrap());
    assert_eq!(
        apply(id(), &bytes, 4, &same).unwrap_err().message,
        NO_CHANGE
    );
    let mut r = same.clone();
    r.expected_revision = None;
    assert!(apply(id(), &bytes, 4, &r).is_err());
    let mut r = same.clone();
    r.expected_revision = Some(3);
    assert_eq!(
        apply(id(), &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::RevisionConflict
    );
    let mut r = same.clone();
    r.target = root_ref(SequenceIdGenerator::new(754).generate());
    assert_eq!(
        apply(id(), &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::InvalidTarget
    );
    for value in [
        serde_json::json!({"kind":"model","model":{"asset":id()}}),
        serde_json::json!({"kind":"none","index":0}),
        serde_json::json!({"kind":false}),
    ] {
        assert!(apply(id(), &bytes, 4, &request("source", value)).is_err());
    }
    let mut s = serde_json::to_value(&a.settings).unwrap();
    s["trace"]["environment_intensity"] = serde_json::json!(-1);
    assert!(apply(id(), &bytes, 4, &request("settings", s)).is_err());
    let mut s = serde_json::to_value(&a.settings).unwrap();
    s["material_overrides"] = serde_json::json!([]);
    assert!(apply(id(), &bytes, 4, &request("settings", s)).is_err());
    let mut r = same.clone();
    r.arguments
        .insert(n("render_recipe.extra"), SemanticValue::Null);
    assert!(apply(id(), &bytes, 4, &r).is_err());
    let mut r = same.clone();
    r.arguments.insert(
        n("render_recipe.settings"),
        SemanticValue::Text("x".repeat(MAX_RENDER_RECIPE_BYTES)),
    );
    assert_eq!(
        apply(id(), &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::BudgetExceeded
    );
    let mut r = same;
    r.arguments.insert(
        n("render_recipe.settings"),
        SemanticValue::Number(f64::INFINITY),
    );
    assert!(apply(id(), &bytes, 4, &r).is_err());
}
#[test]
fn exact_copy_and_package_mapping_never_falls_back_from_pin() {
    use cell_3d::asset::AssetRef;
    use cell_project::ProjectDomainAdapter;
    let mut ids = SequenceIdGenerator::new(761);
    let source = ids.generate();
    let dest = ids.generate();
    let old_revision = ids.generate();
    let new_revision = ids.generate();
    let mut doc = RenderRecipeAsset::new();
    doc.source = RecipeSource::Model {
        model: AssetRef {
            asset: source,
            revision: Some(old_revision),
        },
    };
    let bytes = doc.encode().unwrap();
    let adapter = super::super::RenderRecipeProjectAdapter::new();
    let mut map = ProjectDocumentIdentityMap::default();
    map.assets.insert(source, dest);
    assert!(
        adapter
            .duplicate_document_with_identities(id(), dest, &bytes, &map)
            .is_err()
    );
    let kind = super::super::render_recipe_asset_kind();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: ImportAssetIdentity {
            asset: dest,
            revision: None,
        },
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context, &map)
            .is_err()
    );
    map.revisions.insert((source, old_revision), new_revision);
    let kind = super::super::render_recipe_asset_kind();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: ImportAssetIdentity {
            asset: dest,
            revision: None,
        },
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };
    let result = RenderRecipeAsset::decode(
        &adapter
            .prepare_package_document_with_identities(id(), &bytes, &context, &map)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        result.source,
        RecipeSource::Model {
            model: AssetRef {
                asset: dest,
                revision: Some(new_revision)
            }
        }
    );
    let result = RenderRecipeAsset::decode(
        &adapter
            .duplicate_document_with_identities(
                id(),
                dest,
                &bytes,
                &ProjectDocumentIdentityMap::default(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(result, doc);
}
#[test]
fn full_target_and_layout_admission_reject_before_conversion() {
    let a = RenderRecipeAsset::new();
    let bytes = a.encode().unwrap();
    for (kind, path) in [
        ("render_recipe.document", "render_recipe/other"),
        ("resource3d.document", "render_recipe/root"),
    ] {
        let mut r = request("settings", serde_json::to_value(&a.settings).unwrap());
        r.target =
            SemanticRef::document_path(n(kind), id().into_raw(), SemanticPath::new(path).unwrap());
        assert_eq!(
            apply(id(), &bytes, 4, &r).unwrap_err().code,
            ProjectErrorCode::InvalidTarget
        );
    }
    let mut r = request("settings", serde_json::to_value(&a.settings).unwrap());
    r.arguments.insert(
        n("render_recipe.settings"),
        SemanticValue::List(vec![SemanticValue::Null; 8193]),
    );
    assert_eq!(
        apply(id(), &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::BudgetExceeded
    );
    let mut v = SemanticValue::Null;
    for _ in 0..18 {
        v = SemanticValue::List(vec![v]);
    }
    r.arguments.insert(n("render_recipe.settings"), v);
    assert_eq!(
        apply(id(), &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::BudgetExceeded
    );
    r.arguments.insert(
        n("render_recipe.settings"),
        SemanticValue::Integer(i64::MAX),
    );
    assert_eq!(
        apply(id(), &bytes, 4, &r).unwrap_err().code,
        ProjectErrorCode::InvalidRequest
    );
    let mut camera = a.settings.camera.clone();
    camera.origin[2] = -0.;
    assert!(
        !apply(
            id(),
            &bytes,
            4,
            &request("camera", serde_json::to_value(camera).unwrap())
        )
        .unwrap()
        .diff
        .changes
        .is_empty()
    );
}

#[test]
fn two_reference_mapping_is_atomic_mixed_floating_exact_and_preserves_external_pins() {
    use cell_3d::asset::AssetRef;
    use cell_project::ProjectDomainAdapter;
    let mut ids = SequenceIdGenerator::new(791);
    let model = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let texture = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let model_copy = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let texture_copy = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let mut original = RenderRecipeAsset::new();
    original.source = RecipeSource::Model { model };
    original.environment = RecipeEnvironment::Texture {
        texture,
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    let bytes = original.encode().unwrap();
    let adapter = super::super::RenderRecipeProjectAdapter::new();
    let mut map = ProjectDocumentIdentityMap::default();
    map.assets.insert(model.asset, model_copy.asset);
    map.assets.insert(texture.asset, texture_copy.asset);
    map.revisions.insert(
        (model.asset, model.revision.unwrap()),
        model_copy.revision.unwrap(),
    );
    let kind = super::super::render_recipe_asset_kind();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: ImportAssetIdentity {
            asset: id(),
            revision: None,
        },
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };
    let mut attempted = original.clone();
    assert!(crate::package_remap::render_recipe_exact_resources(&mut attempted, &map).is_err());
    assert_eq!(attempted, original);
    assert_eq!(attempted.encode().unwrap(), bytes);
    assert!(
        adapter
            .duplicate_document_with_identities(id(), id(), &bytes, &map)
            .is_err()
    );
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context, &map)
            .is_err()
    );
    assert_eq!(original.encode().unwrap(), bytes);
    map.revisions.insert(
        (texture.asset, texture.revision.unwrap()),
        texture_copy.revision.unwrap(),
    );
    let copied = RenderRecipeAsset::decode(
        &adapter
            .prepare_package_document_with_identities(id(), &bytes, &context, &map)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(copied.source, RecipeSource::Model { model: model_copy });
    assert_eq!(
        copied.environment,
        RecipeEnvironment::Texture {
            texture: texture_copy,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance
        }
    );
    let external_both = RenderRecipeAsset::decode(
        &adapter
            .duplicate_document_with_identities(
                id(),
                id(),
                &bytes,
                &ProjectDocumentIdentityMap::default(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(external_both, original); // both exact external pins keep their original owners
    original.environment = RecipeEnvironment::Texture {
        texture: AssetRef {
            revision: None,
            ..texture
        },
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    let reverse_mixed = RenderRecipeAsset::decode(
        &adapter
            .duplicate_document_with_identities(id(), id(), &original.encode().unwrap(), &map)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        reverse_mixed.source,
        RecipeSource::Model { model: model_copy }
    );
    assert_eq!(
        reverse_mixed.environment,
        RecipeEnvironment::Texture {
            texture: AssetRef {
                asset: texture_copy.asset,
                revision: None
            },
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance
        }
    );
    original.environment = RecipeEnvironment::Texture {
        texture,
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    let floating = AssetRef {
        revision: None,
        ..model
    };
    original.source = RecipeSource::Model { model: floating };
    let copied = RenderRecipeAsset::decode(
        &adapter
            .duplicate_document_with_identities(id(), id(), &original.encode().unwrap(), &map)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        copied.source,
        RecipeSource::Model {
            model: AssetRef {
                asset: model_copy.asset,
                revision: None
            }
        }
    );
    assert_eq!(
        copied.environment,
        RecipeEnvironment::Texture {
            texture: texture_copy,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance
        }
    );
    let external = ProjectDocumentIdentityMap {
        assets: BTreeMap::from([(model.asset, model_copy.asset)]),
        ..Default::default()
    };
    let copied = RenderRecipeAsset::decode(
        &adapter
            .duplicate_document_with_identities(id(), id(), &original.encode().unwrap(), &external)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(copied.environment, original.environment); // external exact owner/revision remains intact
    assert_eq!(
        copied.source,
        RecipeSource::Model {
            model: AssetRef {
                asset: model_copy.asset,
                revision: None
            }
        }
    );
    // Packages demand their entire dependency closure instead of preserving an external pin.
    assert!(
        adapter
            .prepare_package_document_with_identities(
                id(),
                &original.encode().unwrap(),
                &context,
                &external
            )
            .is_err()
    );
}

#[test]
fn package_binding_hints_match_typed_mapped_references_and_ordinary_import_rejects_aliases() {
    use cell_3d::asset::AssetRef;
    use cell_project::ProjectDomainAdapter;
    let mut ids = SequenceIdGenerator::new(821);
    let model = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let texture = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let target_model = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let target_texture = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let mut doc = RenderRecipeAsset::new();
    doc.source = RecipeSource::Model { model };
    doc.environment = RecipeEnvironment::Texture {
        texture,
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    let bytes = doc.encode().unwrap();
    let adapter = super::super::RenderRecipeProjectAdapter::new();
    let kind = super::super::render_recipe_asset_kind();
    let map = ProjectDocumentIdentityMap {
        assets: BTreeMap::from([
            (model.asset, target_model.asset),
            (texture.asset, target_texture.asset),
        ]),
        revisions: BTreeMap::from([
            (
                (model.asset, model.revision.unwrap()),
                target_model.revision.unwrap(),
            ),
            (
                (texture.asset, texture.revision.unwrap()),
                target_texture.revision.unwrap(),
            ),
        ]),
        ..Default::default()
    };
    let good = BTreeMap::from([
        (format!("{}:true", model.asset), target_model),
        (format!("{}:true", texture.asset), target_texture),
    ]);
    let context = |bindings| ImportDocumentContext {
        destination_project: None,
        identity: ImportAssetIdentity {
            asset: id(),
            revision: None,
        },
        kind: &kind,
        blobs: &[],
        bindings,
    };
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context(&good), &map)
            .is_ok()
    );
    let historical = BTreeMap::from([
        ("source.0".into(), target_model),
        ("source.1".into(), target_texture),
    ]);
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context(&historical), &map)
            .is_ok()
    );
    assert!(
        adapter
            .prepare_import_document(&bytes, &context(&good))
            .is_err()
    );
    let mut wrong_alias = good.clone();
    let value = wrong_alias
        .remove(&format!("{}:true", model.asset))
        .unwrap();
    wrong_alias.insert("hidden.extra".into(), value);
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context(&wrong_alias), &map)
            .is_err()
    );
    let mut wrong_pin = good.clone();
    wrong_pin
        .get_mut(&format!("{}:true", texture.asset))
        .unwrap()
        .revision = Some(ids.generate());
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context(&wrong_pin), &map)
            .is_err()
    );
    let mut wrong_id = good.clone();
    wrong_id
        .get_mut(&format!("{}:true", model.asset))
        .unwrap()
        .asset = target_texture.asset;
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context(&wrong_id), &map)
            .is_err()
    );
    let mut extra = good.clone();
    extra.insert("source.2".into(), target_texture);
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context(&extra), &map)
            .is_err()
    );
    let swapped = BTreeMap::from([
        ("source.0".into(), target_texture),
        ("source.1".into(), target_model),
    ]);
    assert!(
        adapter
            .prepare_package_document_with_identities(id(), &bytes, &context(&swapped), &map)
            .is_err()
    );
    let duplicated_model = BTreeMap::from([
        (format!("{}:true", model.asset), target_model),
        ("source.0".into(), target_model),
    ]);
    assert!(
        adapter
            .prepare_package_document_with_identities(
                id(),
                &bytes,
                &context(&duplicated_model),
                &map
            )
            .is_err()
    );
    assert_eq!(doc.encode().unwrap(), bytes);
}
