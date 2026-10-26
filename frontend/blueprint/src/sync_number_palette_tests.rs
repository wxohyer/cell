//! 对结构已验证只读目录的展示层回归。真实原始 WASM/包摘要接入由 Editor 的
//! sync_number_authoring Project 集成测试覆盖，本层不重复。
use super::*;
use blueprint_editor::{
    BlueprintProjectAdapter, GraphTarget, NodeProperty, PinDirection, PinType,
    author_commands::{BlueprintAuthorPlan, BlueprintEditKind},
    function_library_contract::*,
};
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use cell_project::ProjectDomainAdapter;
use cell_semantics::SemanticActionRequest;

fn descriptor() -> LibraryCatalogEntry {
    let library = Arc::new(LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "org.cell.sync-number-palette".into(),
        namespace: SystemIdGenerator.next_raw(),
        version: "1.0.0".into(),
        name: "同步 Number 目录".into(),
        description: "Readonly descriptor projection".into(),
        types: vec![],
        functions: vec![CallableSpec {
            id: "affine".into(),
            version: "1.0.0".into(),
            name: "同步数值变换".into(),
            category: "同步/数值".into(),
            description: "Number to Number Function".into(),
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Function,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![CallablePortSpec {
                key: "value".into(),
                name: "数值".into(),
                value_type: ScalarType::Number,
                default: Some(blueprint_editor::AuthorValue::Number(0.)),
                constraints: ScalarConstraints::None,
            }],
            outputs: vec![CallablePortSpec {
                key: "result".into(),
                name: "结果".into(),
                value_type: ScalarType::Number,
                default: None,
                constraints: ScalarConstraints::None,
            }],
            parameters: vec![],
            capabilities: vec![],
            errors: vec![],
        }],
    });
    // 这些不透明摘要值模拟组合根提供的已验证目录；节点库须原样保留，不能替换库。
    let entry = LibraryCatalogEntry {
        reference: ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "affine".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "a".repeat(64)),
            },
            implementation: ImplementationRef::Wasm {
                package_digest: format!("sha256:{}", "b".repeat(64)),
                module_digest: format!("sha256:{}", "c".repeat(64)),
                entry_key: 0,
                abi_version: 1,
                profile: "cell.sync-number.v1".into(),
            },
        },
        package_source: Some(blueprint_editor::LibraryPackageSource {
            project: SystemIdGenerator.next_raw(),
            asset: SystemIdGenerator.next_raw(),
            revision: SystemIdGenerator.next_raw(),
        }),
        library,
    };
    entry.validate().unwrap();
    entry
}

#[test]
fn sync_number_palette_uses_original_function_row_and_exact_library_call_command() {
    let asset = SystemIdGenerator.generate::<db::AssetId>();
    let adapter = BlueprintProjectAdapter::new();
    let bytes = adapter.create_document(asset).unwrap();
    let document = blueprint_editor::decode_program(&bytes).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    let context = BlueprintEditContext {
        project: SystemIdGenerator.generate(),
        asset,
        graph,
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    let geometry = CanvasGeometry {
        widget: WidgetId::new_v4(),
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.)),
        origin: Vec2::ZERO,
        scale: 1.,
        context,
        lease: 3,
    };
    let entry = descriptor();
    let palette = BlueprintPalette::new();
    palette.set_context(Some(context), Some(geometry), true);
    palette.set_library_catalog(vec![entry.clone()]);
    let mut widget = Palette::new(palette.state.clone());
    widget.filter("同步数值");
    let rows = widget
        .collapse()
        .item("library:同步/数值")
        .unwrap()
        .content()
        .as_any()
        .downcast_ref::<Rows>()
        .unwrap();
    assert_eq!(rows.rows.len(), 1);
    let row = &rows.rows[0];
    assert_eq!(row.title(), "同步数值变换");
    assert_eq!(row.visual_template(), NodeTemplate::LibraryCall);
    assert!(row.subtitle.as_ref().unwrap().contains("WASM"));
    assert!(row.subtitle.as_ref().unwrap().contains("函数"));
    assert!(!row.subtitle.as_ref().unwrap().contains("任务"));
    let drop = row.intent().unwrap();
    assert_eq!(drop.context, context);
    assert_eq!(drop.template, NodeTemplate::LibraryCall);
    assert_eq!(drop.library.as_ref(), Some(&entry));
    let projection = blueprint_editor::BlueprintEditor::from_graph_data(
        definition.graph(document.main_graph).unwrap(),
    )
    .unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        graph,
        &projection,
        BlueprintEditKind::CreateLibraryCall {
            entry: drop.library.unwrap(),
            position: Vec2::new(120., 80.),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(plan.operation, "blueprint.library_call_create");
    assert_eq!(
        plan.target,
        blueprint_editor::graph_semantic_ref(asset.into_raw(), graph)
    );
    let action = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(1),
        dry_run: false,
    };
    let text = |key: &str| match action.arguments.get(&key.parse().unwrap()) {
        Some(cell_semantics::SemanticValue::Text(value)) => value.as_str(),
        value => panic!("{key} must preserve the catalog JSON, got {value:?}"),
    };
    let planned_entry = LibraryCatalogEntry {
        library: Arc::new(serde_json::from_str(text("blueprint.library_spec")).unwrap()),
        reference: serde_json::from_str(text("blueprint.callable_ref")).unwrap(),
        package_source: blueprint_editor::function_library::request_package_source(&action)
            .unwrap(),
    };
    assert_eq!(planned_entry.library, entry.library);
    assert_eq!(planned_entry.reference, entry.reference);
    assert_eq!(planned_entry.package_source, entry.package_source);
    // 本层负责只读节点库/命令投影，不负责 Project 来源授权；Editor 集成测试通过 ProjectSession 接入真实包，不透明目录夹具不能替代该路径。
    let mut projected_definition = definition.clone();
    blueprint_editor::function_library::create_call(
        &mut projected_definition,
        document.main_graph,
        planned_entry,
        [120., 80.],
    )
    .unwrap();
    let definition = &projected_definition;
    let call = definition
        .graph(document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::LibraryCall)
        .unwrap();
    let NodeProperty::LibraryCall(property) = &call.property else {
        unreachable!()
    };
    assert!(property.context_target.is_none());
    assert_eq!(call.pins.len(), 2);
    assert!(
        call.dynamic_pins
            .iter()
            .all(|pin| pin.data_type == PinType::Number)
    );
    assert_eq!(
        call.dynamic_pins
            .iter()
            .filter(|pin| pin.direction == PinDirection::Input)
            .count(),
        1
    );
    assert_eq!(
        call.dynamic_pins
            .iter()
            .filter(|pin| pin.direction == PinDirection::Output)
            .count(),
        1
    );
    assert!(
        !call
            .dynamic_pins
            .iter()
            .any(|pin| pin.data_type == PinType::Flow)
    );
    assert_eq!(
        definition.library_imports[0].callables,
        vec![entry.reference.clone()]
    );
    assert_eq!(
        definition.library_imports[0].package_source,
        entry.package_source
    );
    // Host 经真实 ProjectSession 接纳所发命令前，保留目录与来源字节始终只读。
    assert_eq!(blueprint_editor::encode_program(&document).unwrap(), bytes);
    palette.set_context(Some(context), Some(geometry), false);
    assert!(row.intent().is_none());
}

#[test]
fn sync_number_catalog_refresh_retires_old_row_without_changing_the_exact_descriptor() {
    let palette = BlueprintPalette::new();
    let context = BlueprintEditContext {
        project: SystemIdGenerator.generate(),
        asset: SystemIdGenerator.generate(),
        graph: crate::test_support::current_graph(&blueprint_editor::BlueprintEditor::new()),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    let geometry = CanvasGeometry {
        widget: WidgetId::new_v4(),
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.)),
        origin: Vec2::ZERO,
        scale: 1.,
        context,
        lease: 3,
    };
    palette.set_context(Some(context), Some(geometry), true);
    let entry = descriptor();
    palette.set_library_catalog(vec![entry.clone()]);
    let mut row = Row::library(entry.clone(), palette.state.clone());
    row.begin(Vec2::ZERO);
    let replacement = descriptor();
    assert_ne!(replacement.reference, entry.reference);
    palette.set_library_catalog(vec![replacement]);
    row.finish(Vec2::new(300., 100.));
    assert!(row.intent().is_none());
    assert!(palette.take_drops().is_empty());
    assert_eq!(row.library, Some(entry));
}
