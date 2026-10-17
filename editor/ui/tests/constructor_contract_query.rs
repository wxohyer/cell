//! Complete operational constructor queries must not become presentation summaries.
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use blueprint_definition::{function_library::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectDomainAdapter, ProjectResourceSession, ProjectResourceState,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
};
use cell_storage::MemoryStorage;
use db::{AssetId, AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use ui_editor::{UiProjectAdapter, resource_instance::UiConstructorProperty};
type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
fn name(s: &str) -> SemanticName {
    SemanticName::new(s).unwrap()
}
fn widget(asset: AssetId, id: ui_editor::UiNodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{id}")).unwrap(),
    )
}
// Frozen 9155 typed library's declaration contract, without guest bytes or execution grant.
// The actual authority used by queries is the saved child UI in the real ProjectSession.
const LIBRARY: &str = r###"{"description":"","functions":[{"call_kind":"task","capabilities":[],"category":"函数库","description":"","determinism":"input_deterministic","effect":"compute","errors":[{"code":"test.typed.range","description":"Result exceeds the allowed gain range","name":"Range","retryable":false}],"id":"author_demo","inputs":[{"constraints":{"kind":"none"},"default":{"kind":"array","value":{"items":[{"kind":"struct","value":{"fields":{"bpfield:2f2d610c-6cdc-5474-b8ef-eff5a3633e95":{"kind":"integer","value":"2"},"bpfield:66367c35-4895-5500-8084-6842c68348b4":{"kind":"vector","value":[0,1.25,-2]},"bpfield:d95f3b7f-47ad-5652-92a2-f29f70905285":{"kind":"color","value":[0.20000000298023224,0,1.5,1]},"bpfield:ede057f0-0dd8-51dd-85f3-a0c3c9facf93":{"kind":"number","value":0.10000000149011612}},"ty":{"named_type":"bptype:dc6563ad-7b45-5e79-bf52-42c3ebec89c8"}}}],"ty":{"named_type":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}}},"key":"samples","name":"samples","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}}],"name":"Compound author values","outputs":[{"constraints":{"kind":"none"},"key":"result","name":"result","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}},{"constraints":{"kind":"none"},"key":"state","name":"state","value_type":{"kind":"named","type_id":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"}},{"constraints":{"kind":"none"},"key":"maximum","name":"maximum","value_type":"integer"},{"constraints":{"kind":"none"},"key":"caption","name":"caption","value_type":"string"}],"parameters":[{"constraints":{"kind":"none"},"default":{"kind":"struct","value":{"fields":{"bpfield:145f7f48-2528-5991-b45d-8d7b8ed87266":{"kind":"number","value":1},"bpfield:183095bd-f27b-5d08-8f07-a704625e8e52":{"kind":"color","value":[0.25,0,1.5,1]},"bpfield:23e7f43e-d515-5aa3-a021-5c971e850e00":{"kind":"enum","value":{"ty":{"named_type":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"},"variant":"bpvariant:04b7b3b6-e77b-5cd9-a034-91ab9257884f"}},"bpfield:4a6c65fe-ac81-5787-9edf-a094e41bfeff":{"kind":"string","value":"复合默认值"},"bpfield:5fccccfa-1f21-5e38-b48a-4edc8f4f3817":{"kind":"vector","value":[0,0.5,0]}},"ty":{"named_type":"bptype:f771ac94-f2b5-5bde-b5fa-5cdebfcc9e17"}}},"key":"settings","name":"settings","value_type":{"kind":"named","type_id":"bptype:f771ac94-f2b5-5bde-b5fa-5cdebfcc9e17"}}],"query_epoch":"none","state_model":"invocation","version":"1.0.0"},{"call_kind":"task","capabilities":[],"category":"函数库","description":"","determinism":"input_deterministic","effect":"compute","errors":[{"code":"test.typed.range","description":"Result exceeds the allowed gain range","name":"Range","retryable":false}],"id":"transform","inputs":[{"constraints":{"kind":"none"},"key":"samples","name":"samples","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}}],"name":"Transform samples","outputs":[{"constraints":{"kind":"none"},"key":"result","name":"result","value_type":{"kind":"named","type_id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8"}},{"constraints":{"kind":"none"},"key":"state","name":"state","value_type":{"kind":"named","type_id":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"}},{"constraints":{"kind":"none"},"key":"maximum","name":"maximum","value_type":"integer"}],"parameters":[{"constraints":{"kind":"number","max":2,"min":0},"default":{"kind":"number","value":1},"key":"scale","name":"scale","value_type":"number32"}],"query_epoch":"none","state_model":"invocation","version":"1.0.0"}],"id":"test.typed","name":"Typed data conformance","namespace":"51419c36-9808-45d2-a76d-83bfda45b3d5","schema_id":"cell.blueprint_function_library","schema_version":1,"types":[{"body":{"fields":[{"data_type":"integer","id":"bpfield:2f2d610c-6cdc-5474-b8ef-eff5a3633e95","name":"count","numeric":{"constraints":{"kind":"integer","max":"255","min":"1"},"value_type":"integer"}},{"data_type":"number","id":"bpfield:ede057f0-0dd8-51dd-85f3-a0c3c9facf93","name":"gain","numeric":{"constraints":{"kind":"number","max":2,"min":0},"value_type":"number32"}},{"data_type":"color","id":"bpfield:d95f3b7f-47ad-5652-92a2-f29f70905285","name":"color"},{"data_type":"vector","id":"bpfield:66367c35-4895-5500-8084-6842c68348b4","name":"position"}],"kind":"struct"},"id":"bptype:dc6563ad-7b45-5e79-bf52-42c3ebec89c8","name":"Sample"},{"body":{"element":{"named_type":"bptype:dc6563ad-7b45-5e79-bf52-42c3ebec89c8"},"kind":"array","max_items":16},"id":"bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8","name":"Samples"},{"body":{"kind":"enum","variants":[{"id":"bpvariant:04b7b3b6-e77b-5cd9-a034-91ab9257884f","name":"Ready"},{"id":"bpvariant:f07abead-fce3-564c-a72a-c616905e7174","name":"Done"}]},"id":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719","name":"State"},{"body":{"fields":[{"data_type":"number","id":"bpfield:145f7f48-2528-5991-b45d-8d7b8ed87266","name":"scale","numeric":{"constraints":{"kind":"number","max":2,"min":0},"value_type":"number32"}},{"data_type":"string","id":"bpfield:4a6c65fe-ac81-5787-9edf-a094e41bfeff","name":"caption"},{"data_type":"vector","id":"bpfield:5fccccfa-1f21-5e38-b48a-4edc8f4f3817","name":"offset"},{"data_type":"color","id":"bpfield:183095bd-f27b-5d08-8f07-a704625e8e52","name":"accent"},{"data_type":{"named_type":"bptype:17498b8c-ce0f-50d4-97e3-f813fec06719"},"id":"bpfield:23e7f43e-d515-5aa3-a021-5c971e850e00","name":"mode"}],"kind":"struct"},"id":"bptype:f771ac94-f2b5-5bde-b5fa-5cdebfcc9e17","name":"Settings"}],"version":"1.0.0"}"###;
fn definition(ids: &mut SequenceIdGenerator) -> BlueprintDefinition {
    let library: LibrarySpec = serde_json::from_str(LIBRARY).unwrap();
    let function = library
        .functions
        .iter()
        .find(|f| f.id == "author_demo")
        .unwrap();
    let ports = [
        (
            &function.parameters[0].value_type,
            &function.parameters[0].default,
            "Settings",
        ),
        (
            &function.inputs[0].value_type,
            &function.inputs[0].default,
            "Samples",
        ),
    ];
    let import = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    for (value_type, default, name) in ports {
        let ScalarType::Named(type_id) = *value_type else {
            panic!()
        };
        let ty = PinType::LibraryType { import, type_id };
        let mut value = default.clone().unwrap();
        qualify(&mut value, import);
        let variable = ids.generate();
        definition.variables.push(VariableDeclaration {
            id: variable,
            name: name.into(),
            data_type: ty,
            default: value,
        });
        definition.interfaces.push(InterfaceDeclaration {
            id: ids.generate(),
            name: name.into(),
            kind: InterfaceKind::Property,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Public,
            inputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: ty,
            }],
            outputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: ty,
            }],
            variable: Some(variable),
            graph: None,
            event: None,
        });
    }
    let reference: ExactCallableRef = serde_json::from_str(r#"{"identity":{"library":{"id":"test.typed","namespace":"51419c36-9808-45d2-a76d-83bfda45b3d5","version":"1.0.0"},"function_id":"author_demo","contract_version":"1.0.0","contract_digest":"sha256:155592de12a281c74c43f03e4d8878aca7ad00b978405d33e99ef5cbd35bfabb"},"implementation":{"kind":"wasm","package_digest":"sha256:9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f","module_digest":"sha256:5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22","entry_key":1,"abi_version":1,"profile":"cell.typed.v1"}}"#).unwrap();
    // This saved declaration is unresolved for execution (no package_source).
    // It does not fabricate a provider, trusted Source, or runtime implementation.
    definition.library_imports.push(LibraryImport {
        id: import,
        reference_owner: None,
        library,
        callables: vec![reference],
        package_source: None,
    });
    definition.validate(Default::default()).unwrap();
    definition
}
fn qualify(value: &mut AuthorValue, import: LibraryImportId) {
    let convert = |ty: &mut PinType| {
        let PinType::NamedType(type_id) = *ty else {
            panic!()
        };
        *ty = PinType::LibraryType { import, type_id };
    };
    match value {
        AuthorValue::Struct { ty, fields } => {
            convert(ty);
            for value in fields.values_mut() {
                qualify(value, import);
            }
        }
        AuthorValue::Array { ty, items } => {
            convert(ty);
            for value in items {
                qualify(value, import);
            }
        }
        AuthorValue::Enum { ty, .. } => convert(ty),
        _ => {}
    }
}
struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    assets: [AssetId; 3],
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(8_610_000);
        let project = ids.generate::<ProjectId>();
        let assets = std::array::from_fn(|_| ids.generate());
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Forwarded constructors");
        let now = chrono::Utc::now();
        for (asset, label) in assets.iter().zip(["Origin", "Forwarder", "Parent"]) {
            catalog.assets.insert(
                *asset,
                AssetRecord {
                    id: *asset,
                    kind: AssetKind::Custom("ui".into()),
                    path: AssetPath::new(format!("UI/{label}.eui")).unwrap(),
                    display_name: label.into(),
                    tags: BTreeSet::new(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.checkpoint",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate::<PolicyId>(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(8_620_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        Self {
            session,
            principal,
            ids: SequenceIdGenerator::new(8_630_000),
            assets,
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate::<ProjectCommandId>(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "forwarded constructor".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn execute(&mut self, command: ProjectCommand) {
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}: {:?}",
            request.command,
            result.diagnostics
        );
    }
    async fn install(
        &mut self,
        asset: AssetId,
        definition: BlueprintDefinition,
        resources: BTreeMap<BindingId, cell_project::ProjectDomainAssetReference>,
    ) {
        let adapter = UiProjectAdapter::new();
        let mut doc = adapter
            .decode_layout(&adapter.create_document(asset).unwrap())
            .unwrap();
        doc.attachment = Some(BehaviorAttachment::from_inline(
            self.ids.generate(),
            EmbeddedBehavior {
                definition,
                slot: BehaviorSlot {
                    resources,
                    ..Default::default()
                },
            },
        ));
        self.execute(ProjectCommand::ReplaceAssetContent {
            asset,
            role: "content".into(),
            bytes: adapter.encode_layout(&doc).unwrap(),
        })
        .await;
        if self.session.state().working_copies[&asset].dirty {
            self.execute(ProjectCommand::CommitWorkingCopy {
                asset,
                message: "actual UI source".into(),
            })
            .await;
        }
    }
    fn action(
        &mut self,
        asset: AssetId,
        node: ui_editor::UiNodeId,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate(),
                target: widget(asset, node),
                operation: name(operation),
                arguments,
                expected_revision: Some(self.session.state().working_copies[&asset].revision),
                dry_run: false,
            },
        }
    }
    fn setter(
        &mut self,
        parent: AssetId,
        anchor: ui_editor::UiNodeId,
        signature: &PublicInterfaceSignature,
        value: AuthorValue,
    ) -> ProjectCommand {
        self.action(
            parent,
            anchor,
            "ui.constructor_property_set",
            BTreeMap::from([
                (
                    name("ui.export"),
                    SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                        signature.qualified.owner_asset,
                        signature.qualified.definition,
                        "interfaces",
                        signature.qualified.export,
                    ))),
                ),
                (
                    name("ui.value"),
                    UiProjectAdapter::constructor_property_value(&UiConstructorProperty {
                        signature: signature.clone(),
                        value,
                    })
                    .unwrap(),
                ),
            ]),
        )
    }
}
fn projection(value: &SemanticValue) -> serde_json::Value {
    match value{
    SemanticValue::Null=>serde_json::Value::Null,SemanticValue::Bool(v)=>serde_json::json!(v),SemanticValue::Integer(v)=>serde_json::json!(v),SemanticValue::Number(v)=>if v.fract()==0.0&&v.abs()<9_007_199_254_740_992.0{serde_json::json!(*v as i64)}else{serde_json::json!(v)},SemanticValue::Text(v)=>serde_json::json!(v),SemanticValue::Reference(v)=>serde_json::to_value(v).unwrap(),
    SemanticValue::Object(v)=>v.iter().map(|(k,v)|(k.as_str().to_owned(),projection(v))).collect::<serde_json::Map<_,_>>().into(),
    SemanticValue::List(v)=>{if !v.is_empty()&&v.iter().all(|v|matches!(v,SemanticValue::List(p)if p.len()==2&&matches!(p[0],SemanticValue::Text(_)))){v.iter().map(|v|{let SemanticValue::List(p)=v else{unreachable!()};let SemanticValue::Text(k)=&p[0]else{unreachable!()};(k.clone(),projection(&p[1]))}).collect::<serde_json::Map<_,_>>().into()}else{v.iter().map(projection).collect::<Vec<_>>().into()}}
}
}

async fn complete_compound_constructor_query_case() {
    let mut f = Fixture::new().await;
    let [child, _, parent] = f.assets;
    let definition = definition(&mut f.ids);
    f.install(child, definition.clone(), BTreeMap::new()).await;
    // Initialize the parent through the registered adapter and real content command.
    let parent_definition = BlueprintDefinition::new(f.ids.generate());
    f.install(parent, parent_definition, BTreeMap::new()).await;
    let adapter = UiProjectAdapter::new();
    let parent_root = UiProjectAdapter::initial_root(parent);
    let command = f.action(
        parent,
        parent_root,
        "ui.resource_instance_create",
        BTreeMap::from([
            (
                name("ui.resource"),
                UiProjectAdapter::resource_reference_value(
                    &cell_project::ProjectDomainAssetReference {
                        asset: child,
                        expected_kind: Some(AssetKind::Custom("ui".into())),
                        pinned_revision: None,
                    },
                )
                .unwrap(),
            ),
            (
                name("ui.name"),
                SemanticValue::Text("PublicCtorInstance".into()),
            ),
        ]),
    );
    f.execute(command).await;
    let parent_document = adapter
        .decode_layout(&f.session.state().working_copies[&parent].bytes)
        .unwrap();
    let anchor = parent_document
        .nodes
        .values()
        .find(|n| n.resource_instance.is_some())
        .unwrap()
        .id;
    let mut query = cell_project::ProjectDomainQuery::new(parent);
    query.query.scope = Some(widget(parent, anchor));
    query.query.limit = Some(1);
    let view = f.session.query_domain(&f.principal, &query).await.unwrap();
    assert!(view.snapshot.next_cursor.is_none());
    assert_eq!(view.snapshot.nodes.len(), 1);
    let contract = &view.snapshot.nodes[0].properties[&name("ui.resource_contract")].value;
    let bytes = serde_json::to_vec(contract).unwrap().len();
    assert!(
        bytes > 16 * 1024,
        "fixture must reproduce the old omitted contract: {bytes}"
    );
    assert!(bytes < cell_project::DOMAIN_QUERY_MAX_BYTES);
    let SemanticValue::Object(fields) = contract else {
        panic!("actual contract must be an object")
    };
    assert!(!fields.contains_key(&name("ui.omitted")));
    let exports = projection(&fields[&name("ui.constructor_exports")]);
    assert_eq!(exports.as_array().unwrap().len(), 2);
    let signatures = exports
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            serde_json::from_value::<PublicInterfaceSignature>(row["signature"].clone()).unwrap()
        })
        .collect::<Vec<_>>();
    for signature in &signatures {
        assert_eq!(signature.qualified.owner_asset, child.into_raw());
        assert_eq!(
            signature.declaration_source.as_ref().unwrap().asset,
            child.into_raw()
        );
        assert!(!signature.required_library_types.is_empty());
    }
    let child_view = f
        .session
        .query_domain(&f.principal, &cell_project::ProjectDomainQuery::new(child))
        .await
        .unwrap();
    let root = child_view
        .snapshot
        .nodes
        .iter()
        .find(|n| n.reference == widget(child, UiProjectAdapter::initial_root(child)))
        .unwrap();
    let child_exports = &root.properties[&name("ui.constructor_exports")].value;
    assert!(serde_json::to_vec(child_exports).unwrap().len() > 16 * 1024);
    assert_eq!(projection(child_exports), exports);
    // Consume the very signature delivered by the formal query through the
    // existing constructor command. A query never creates a history entry.
    let before_history = f.session.history_state().undo_len;
    let source_before = f.session.state().working_copies[&child].bytes.clone();
    let signature = signatures
        .iter()
        .find(|s| s.inputs[0].data_type == definition.variables[0].data_type)
        .unwrap();
    let mut value = definition.variables[0].default.clone();
    let AuthorValue::Struct { fields, .. } = &mut value else {
        panic!()
    };
    let scale = fields
        .values_mut()
        .find(|v| matches!(v, AuthorValue::Number(_)))
        .unwrap();
    *scale = AuthorValue::Number(0.1);
    let command = f.setter(parent, anchor, signature, value);
    f.execute(command).await;
    assert_eq!(f.session.history_state().undo_len, before_history + 1);
    assert_eq!(
        f.session.state().working_copies[&child].bytes,
        source_before
    );
    let after = adapter
        .decode_layout(&f.session.state().working_copies[&parent].bytes)
        .unwrap();
    let property = &after.nodes[&anchor]
        .resource_instance
        .as_ref()
        .unwrap()
        .properties[&signature.qualified.export];
    let AuthorValue::Struct { fields, .. } = &property.value else {
        panic!()
    };
    assert!(fields.values().any(
        |v| matches!(v, AuthorValue::Number(n) if n.to_bits() == f64::from(0.1f32).to_bits())
    ));
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn complete_compound_constructor_query_reaches_the_form_and_one_command() {
    pollster::block_on(complete_compound_constructor_query_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn complete_compound_constructor_query_reaches_the_form_and_one_command() {
    complete_compound_constructor_query_case().await;
}
