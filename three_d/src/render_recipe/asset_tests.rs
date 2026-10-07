use super::*;
#[test]
fn strict_envelope_unbound_and_shared_settings_roundtrip() {
    let mut a = RenderRecipeAsset::new();
    assert!(a.require_bound_source().is_err());
    a.settings.camera.origin = [f64::from_bits(0x43ab_cdef_1234_5678), 1e18, -0.];
    a.settings.stage = RecipeStage::Parts {
        recipe: StageRecipe::from_preset(StagePreset::HaloStage),
    };
    a.settings.lighting = RecipeLighting::Lights {
        recipe: StudioRecipe::from_preset(StudioPreset::Product),
    };
    let b = RenderRecipeAsset::decode(&a.encode().unwrap()).unwrap();
    assert_eq!(a, b);
    assert_eq!(
        a.settings.camera.origin.map(f64::to_bits),
        b.settings.camera.origin.map(f64::to_bits)
    );
    for field in [
        "format_generation",
        "schema_id",
        "schema_version",
        "source",
        "environment",
        "settings",
    ] {
        let mut value = serde_json::to_value(&a).unwrap();
        value.as_object_mut().unwrap().remove(field);
        assert!(
            RenderRecipeAsset::decode(&serde_json::to_vec(&value).unwrap()).is_err(),
            "{field}"
        );
    }
    for (field, value) in [
        ("format_generation", serde_json::json!("cell-baseline-0")),
        ("schema_id", serde_json::json!("cell.render_job_snapshot")),
        ("schema_version", serde_json::json!(2)),
    ] {
        let mut v = serde_json::to_value(&a).unwrap();
        v[field] = value;
        assert!(matches!(
            RenderRecipeAsset::decode(&serde_json::to_vec(&v).unwrap()),
            Err(AssetError::Unsupported)
        ));
    }
    let bytes = String::from_utf8(a.encode().unwrap()).unwrap();
    assert!(
        RenderRecipeAsset::decode(
            bytes
                .replacen(
                    "\"schema_version\": 1",
                    "\"schema_version\": 1, \"schema_version\": 1",
                    1
                )
                .as_bytes()
        )
        .is_err()
    );
    let mut value = serde_json::to_value(&a).unwrap();
    value["settings"]["material_overrides"] = serde_json::json!([]);
    assert!(RenderRecipeAsset::decode(&serde_json::to_vec(&value).unwrap()).is_err());
    assert!(RenderRecipeAsset::decode(&vec![b' '; MAX_RENDER_RECIPE_BYTES + 1]).is_err());
}
#[test]
fn references_require_explicit_pin_and_profiles_are_fixed() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let id = SequenceIdGenerator::new(741).generate::<db::AssetId>();
    let mut a = RenderRecipeAsset::new();
    a.source = RecipeSource::Model {
        model: AssetRef {
            asset: id,
            revision: None,
        },
    };
    a.environment = RecipeEnvironment::Texture {
        texture: AssetRef {
            asset: id,
            revision: None,
        },
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    assert_eq!(a.require_bound_source().unwrap().asset, id);
    assert_eq!(a.references().len(), 2);
    for path in ["model", "texture"] {
        let mut v = serde_json::to_value(&a).unwrap();
        let parent = if path == "model" {
            "source"
        } else {
            "environment"
        };
        v[parent][path].as_object_mut().unwrap().remove("revision");
        assert!(RenderRecipeAsset::decode(&serde_json::to_vec(&v).unwrap()).is_err());
    }
    let mut v = serde_json::to_value(&a).unwrap();
    v["environment"]["mapping"] = serde_json::json!("srgb");
    assert!(RenderRecipeAsset::decode(&serde_json::to_vec(&v).unwrap()).is_err());
    let mut v = serde_json::to_value(&a).unwrap();
    v["source"]["index"] = serde_json::json!(0);
    assert!(RenderRecipeAsset::decode(&serde_json::to_vec(&v).unwrap()).is_err());
    a.settings.trace.environment_intensity = f32::NAN;
    assert!(a.encode().is_err());
}
#[test]
fn admission_bounds_layout_and_default_profile_has_fixed_radiance() {
    assert_eq!(
        RecipeBuiltinEnvironment::NeutralStudio.constant_radiance(),
        [0.04; 3]
    );
    let nodes = format!(
        "[{}]",
        std::iter::repeat_n("null", 8193)
            .collect::<Vec<_>>()
            .join(",")
    );
    assert!(matches!(
        RenderRecipeAsset::decode(nodes.as_bytes()),
        Err(AssetError::Budget)
    ));
    let depth = format!("{}null{}", "[".repeat(18), "]".repeat(18));
    assert!(matches!(
        RenderRecipeAsset::decode(depth.as_bytes()),
        Err(AssetError::Budget)
    ));
    let mut a = RenderRecipeAsset::new();
    a.settings.output.samples_per_pixel = 0;
    assert!(a.encode().is_err());
    let mut a = RenderRecipeAsset::new();
    a.settings.camera.aspect_ratio = Some(f32::INFINITY);
    assert!(a.encode().is_err());
}
