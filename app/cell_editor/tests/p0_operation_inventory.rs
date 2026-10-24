use cell_project::ProjectDomainAdapter;
use std::collections::BTreeMap;

#[test]
fn registered_adapter_operation_inventory_matches_formal_schemas() {
    let adapters: Vec<(&str, Box<dyn ProjectDomainAdapter>)> = vec![
        (
            "BlueprintProjectAdapter",
            Box::new(blueprint_editor::BlueprintProjectAdapter::new()),
        ),
        (
            "BlueprintLibraryProjectAdapter",
            Box::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
        ),
        (
            "FunctionPackageProjectAdapter",
            Box::new(blueprint_editor::FunctionPackageProjectAdapter),
        ),
        (
            "UiProjectAdapter",
            Box::new(ui_editor::UiProjectAdapter::new()),
        ),
        (
            "SceneProjectAdapter",
            Box::new(scene_editor::SceneProjectAdapter::new()),
        ),
        (
            "PrefabProjectAdapter",
            Box::new(scene_editor::PrefabProjectAdapter::new()),
        ),
        (
            "ThreeDResourceAdapter",
            Box::new(scene_editor::ThreeDResourceAdapter::new()),
        ),
        (
            "ImportRecordAdapter",
            Box::new(scene_editor::ImportRecordAdapter::new()),
        ),
        (
            "RenderRecipeProjectAdapter",
            Box::new(scene_editor::RenderRecipeProjectAdapter::new()),
        ),
        (
            "EffectAdapter",
            Box::new(scene_editor::EffectAdapter::new()),
        ),
    ];
    let mut actual = BTreeMap::new();
    for (name, adapter) in adapters {
        let mut operations = match adapter.operation_schema() {
            Ok(schema) => schema
                .operations
                .into_iter()
                .map(|op| op.action.operation.to_string())
                .collect::<Vec<_>>(),
            Err(error)
                if error.code == cell_project::ProjectErrorCode::Unsupported
                    && name == "ImportRecordAdapter" =>
            {
                Vec::new()
            }
            Err(error) => panic!("{name}: {error:?}"),
        };
        operations.sort();
        operations.dedup();
        actual.insert(name.to_string(), operations);
    }
    if let Some(artifact) = std::env::var_os("CELL_P0_OPERATION_SCHEMA_OUTPUT") {
        std::fs::write(artifact, serde_json::to_string_pretty(&actual).unwrap()).unwrap();
    }
    let inventory: serde_json::Value = serde_json::from_slice(
        &std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/evidence/large-document-p0/operations.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let expected: BTreeMap<String, Vec<String>> =
        serde_json::from_value(inventory["adapter_operations"].clone()).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn formal_author_registry_property_fields_are_discoverable() {
    let registry = cell_ui_eui::author_registry();
    let fields: BTreeMap<_, _> = registry
        .descriptors()
        .into_iter()
        .map(|descriptor| {
            let fields =
                ui_editor::property_discovery::allowed_properties(&registry, &descriptor.tag);
            (descriptor.tag.clone(), fields)
        })
        .collect();
    assert!(!fields.is_empty());
    if let Some(path) = std::env::var_os("CELL_P0_UI_PROPERTIES_OUTPUT") {
        std::fs::write(path, serde_json::to_string_pretty(&fields).unwrap()).unwrap();
    }
}
