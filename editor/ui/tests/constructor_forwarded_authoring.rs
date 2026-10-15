//! Independent real-session regression for a forwarded library constructor root.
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
fn ns() -> cell_id::CellId {
    "a9acf32d-de66-4925-9aa2-fbd1d5c4f38a".parse().unwrap()
}
fn tid() -> TypeId {
    derive_type_id(ns(), "record").unwrap()
}
fn field(key: &str) -> FieldId {
    derive_type_field_id(ns(), "record", key).unwrap()
}
fn literal(ty: PinType, gain: f64) -> AuthorValue {
    AuthorValue::Struct {
        ty,
        fields: BTreeMap::from([
            (field("gain"), AuthorValue::Number(gain)),
            (field("vector"), AuthorValue::Vector([-0.0, 2.0, -3.0])),
        ]),
    }
}
fn public_property(
    ids: &mut SequenceIdGenerator,
    definition: &mut BlueprintDefinition,
    ty: PinType,
    value: AuthorValue,
) {
    let variable = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "value".into(),
        data_type: ty,
        default: value,
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: ids.generate(),
        name: "value".into(),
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
        graph: None,
        variable: Some(variable),
        event: None,
    });
}
fn origin_definition(ids: &mut SequenceIdGenerator) -> BlueprintDefinition {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.namespace = ns();
    library.name = "Ctor".into();
    library.description.clear();
    let callable = &mut library.functions[0];
    callable.name = "Types".into();
    callable.category = "Types".into();
    callable.description.clear();
    callable.inputs.clear();
    callable.parameters.clear();
    callable.outputs.clear();
    callable.errors.clear();
    library.types = vec![TypeDeclaration {
        id: tid(),
        name: "Record".into(),
        body: TypeDeclarationKind::Struct {
            fields: vec![
                StructFieldDeclaration {
                    id: field("gain"),
                    name: "gain".into(),
                    data_type: PinType::Number,
                    numeric: Some(NumericContract {
                        value_type: ScalarType::Number32,
                        constraints: ScalarConstraints::Number {
                            min: Some(0.0),
                            max: Some(2.0),
                        },
                    }),
                },
                StructFieldDeclaration {
                    id: field("vector"),
                    name: "vector".into(),
                    data_type: PinType::Vector,
                    numeric: None,
                },
            ],
        },
    }];
    library.validate(Default::default()).unwrap();
    // Actual declaration metadata in the UI source, exactly like the frozen
    // constructor suite. No guest/catalog installation or execution grant.
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "ui-forwarded-types".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let import = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    definition.library_imports.push(LibraryImport {
        id: import,
        reference_owner: None,
        library,
        callables: vec![reference],
        package_source: None,
    });
    let ty = PinType::LibraryType {
        import,
        type_id: tid(),
    };
    public_property(ids, &mut definition, ty, literal(ty, 0.0));
    definition.validate(Default::default()).unwrap();
    definition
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
fn reference(asset: AssetId) -> cell_project::ProjectDomainAssetReference {
    cell_project::ProjectDomainAssetReference {
        asset,
        expected_kind: Some(AssetKind::Custom("ui".into())),
        pinned_revision: None,
    }
}
fn projection(value: &SemanticValue) -> serde_json::Value {
    match value{
    SemanticValue::Null=>serde_json::Value::Null,SemanticValue::Bool(v)=>serde_json::json!(v),SemanticValue::Integer(v)=>serde_json::json!(v),SemanticValue::Number(v)=>if v.fract()==0.0&&v.abs()<9_007_199_254_740_992.0{serde_json::json!(*v as i64)}else{serde_json::json!(v)},SemanticValue::Text(v)=>serde_json::json!(v),SemanticValue::Reference(v)=>serde_json::to_value(v).unwrap(),
    SemanticValue::Object(v)=>v.iter().map(|(k,v)|(k.as_str().to_owned(),projection(v))).collect::<serde_json::Map<_,_>>().into(),
    SemanticValue::List(v)=>{if !v.is_empty()&&v.iter().all(|v|matches!(v,SemanticValue::List(p)if p.len()==2&&matches!(p[0],SemanticValue::Text(_)))){v.iter().map(|v|{let SemanticValue::List(p)=v else{unreachable!()};let SemanticValue::Text(k)=&p[0]else{unreachable!()};(k.clone(),projection(&p[1]))}).collect::<serde_json::Map<_,_>>().into()}else{v.iter().map(projection).collect::<Vec<_>>().into()}}
}
}
async fn signature(
    session: &Session,
    principal: &PrincipalContext,
    asset: AssetId,
) -> PublicInterfaceSignature {
    let view = session
        .query_domain(principal, &cell_project::ProjectDomainQuery::new(asset))
        .await
        .unwrap();
    let root = view
        .snapshot
        .nodes
        .iter()
        .find(|n| n.reference == widget(asset, UiProjectAdapter::initial_root(asset)))
        .unwrap();
    let value = &root.properties[&name("ui.constructor_exports")].value;
    assert!(
        serde_json::to_vec(value).unwrap().len() < 16 * 1024,
        "actual signature query must remain inside the published projection budget"
    );
    let json = projection(value);
    assert_eq!(json.as_array().unwrap().len(), 1);
    serde_json::from_value(json[0]["signature"].clone()).unwrap()
}
fn property(bytes: &[u8], anchor: ui_editor::UiNodeId, export: ExportId) -> UiConstructorProperty {
    UiProjectAdapter::new().decode_layout(bytes).unwrap().nodes[&anchor]
        .resource_instance
        .as_ref()
        .unwrap()
        .properties[&export]
        .clone()
}
fn assert_value(value: &AuthorValue, ty: PinType, gain: f64) {
    let AuthorValue::Struct { ty: actual, fields } = value else {
        panic!()
    };
    assert_eq!(*actual, ty);
    let AuthorValue::Number(actual) = fields[&field("gain")] else {
        panic!()
    };
    assert_eq!(actual.to_bits(), gain.to_bits());
    let AuthorValue::Vector(v) = fields[&field("vector")] else {
        panic!()
    };
    assert_eq!(v[0].to_bits(), 0.0f64.to_bits());
    assert_eq!(&v[1..], &[2.0, -3.0]);
}

async fn forwarded_library_constructor_case() {
    let mut f = Fixture::new().await;
    let [origin, forwarder, parent] = f.assets;
    let project = f.session.state().catalog.project_id;
    let origin_def = origin_definition(&mut f.ids);
    let inner = origin_def.library_imports[0].id;
    let origin_definition_id = origin_def.id;
    f.install(origin, origin_def, BTreeMap::new()).await;
    let origin_signature = signature(&f.session, &f.principal, origin).await;
    let origin_source = DeclarationSource {
        project: project.into_raw(),
        asset: origin.into_raw(),
        definition: origin_definition_id,
        pinned_revision: None,
    };
    assert_eq!(origin_signature.declaration_source, Some(origin_source));
    assert_eq!(
        origin_signature.required_library_types[0].reference_owner,
        Some(origin_source)
    );
    let mut def = BlueprintDefinition::new(f.ids.generate());
    let outer = f.ids.generate();
    let binding = f.ids.generate();
    def.bindings.push(BindingDeclaration {
        id: binding,
        name: "origin".into(),
        kind: BindingKind::Resource,
    });
    def.imports.push(InterfaceImport {
        id: outer,
        name: "origin".into(),
        binding,
        signature: origin_signature.clone(),
    });
    let ty = PinType::ImportedLibraryType {
        import: outer,
        library: inner,
        type_id: tid(),
    };
    public_property(&mut f.ids, &mut def, ty, literal(ty, 0.0));
    def.validate(Default::default()).unwrap();
    let forward_definition = def.id;
    f.install(
        forwarder,
        def,
        BTreeMap::from([(binding, reference(origin))]),
    )
    .await;
    let forward_signature = signature(&f.session, &f.principal, forwarder).await;
    assert_eq!(forward_signature.inputs[0].data_type, ty);
    assert_eq!(forward_signature.required_library_types.len(), 1);
    assert_eq!(forward_signature.required_library_types[0].id, inner);
    assert_eq!(
        forward_signature.required_library_types[0].reference_owner,
        Some(origin_source)
    );
    assert_eq!(
        forward_signature.declaration_source,
        Some(DeclarationSource {
            project: project.into_raw(),
            asset: forwarder.into_raw(),
            definition: forward_definition,
            pinned_revision: None
        })
    );
    assert_eq!(
        forward_signature.qualified.owner_asset,
        forwarder.into_raw()
    );
    let parent_definition = BlueprintDefinition::new(f.ids.generate());
    f.install(parent, parent_definition, BTreeMap::new()).await;
    let create = f.action(
        parent,
        UiProjectAdapter::initial_root(parent),
        "ui.resource_instance_create",
        BTreeMap::from([(
            name("ui.resource"),
            UiProjectAdapter::resource_reference_value(&reference(forwarder)).unwrap(),
        )]),
    );
    f.execute(create).await;
    let doc = UiProjectAdapter::new()
        .decode_layout(&f.session.state().working_copies[&parent].bytes)
        .unwrap();
    let anchor = doc.nodes[&doc.root].children[0].child;
    let origin_bytes = f.session.state().working_copies[&origin].bytes.to_vec();
    let forward_bytes = f.session.state().working_copies[&forwarder].bytes.to_vec();
    for gain in [-0.0, 0.1] {
        let command = f.setter(parent, anchor, &forward_signature, literal(ty, gain));
        f.execute(command).await;
        let stored = property(
            &f.session.state().working_copies[&parent].bytes,
            anchor,
            forward_signature.qualified.export,
        );
        assert_eq!(stored.signature, forward_signature);
        assert_value(
            &stored.value,
            ty,
            if gain == 0.0 { 0.0 } else { f64::from(0.1f32) },
        );
    }
    let before = f.session.state().working_copies[&parent].bytes.to_vec();
    let revision = f.session.state().working_copies[&parent].revision;
    let history = f.session.history_state().undo_len;
    let foreign_ty = PinType::ImportedLibraryType {
        import: f.ids.generate(),
        library: inner,
        type_id: tid(),
    };
    let command = f.setter(parent, anchor, &forward_signature, literal(foreign_ty, 0.1));
    let request = f.request(command);
    let result = f.session.execute(&request).await;
    assert_ne!(result.status, ProjectCommandStatus::Applied);
    assert!(!result.diagnostics.is_empty());
    assert_eq!(
        f.session.state().working_copies[&parent].bytes.as_slice(),
        before.as_slice()
    );
    assert_eq!(f.session.state().working_copies[&parent].revision, revision);
    assert_eq!(f.session.history_state().undo_len, history);
    assert_eq!(
        f.session.state().working_copies[&origin].bytes.as_slice(),
        origin_bytes.as_slice()
    );
    assert_eq!(
        f.session.state().working_copies[&forwarder]
            .bytes
            .as_slice(),
        forward_bytes.as_slice()
    );
    f.execute(ProjectCommand::SaveAll).await;
    let saved = f.session.state().working_copies[&parent].bytes.to_vec();
    let principal = f.principal.clone();
    let mut cold = ProjectResourceSession::open(
        f.session.into_storage(),
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(8_690_000),
        Default::default(),
    )
    .await
    .unwrap();
    cold.register_domain_adapter(Arc::new(UiProjectAdapter::new()))
        .unwrap();
    assert_eq!(
        cold.state().working_copies[&parent].bytes.as_slice(),
        saved.as_slice()
    );
    assert!(!cold.state().working_copies[&parent].dirty);
    let reopened = signature(&cold, &principal, forwarder).await;
    assert_eq!(reopened, forward_signature);
    cold.query_domain(&principal, &cell_project::ProjectDomainQuery::new(parent))
        .await
        .unwrap();
    let stored = property(
        &cold.state().working_copies[&parent].bytes,
        anchor,
        forward_signature.qualified.export,
    );
    assert_eq!(stored.signature, forward_signature);
    assert_value(&stored.value, ty, f64::from(0.1f32));
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn forwarded_library_constructor_uses_origin_owner_and_persists_actual_outer_address() {
    pollster::block_on(forwarded_library_constructor_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn forwarded_library_constructor_uses_origin_owner_and_persists_actual_outer_address() {
    forwarded_library_constructor_case().await;
}
