#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
    ProjectCommandStatus, ProjectResourceSession, ProjectResourceState,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticRequestId,
    SemanticValue,
};
use cell_storage::MemoryStorage;
use db::{AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
use ui_editor::UiProjectAdapter;

struct Fixture {
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: db::AssetId,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_adapter(UiProjectAdapter::new()).await
    }
    async fn with_adapter(adapter: UiProjectAdapter) -> Self {
        let mut ids = SequenceIdGenerator::new(1_000);
        let project = ids.generate::<ProjectId>();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "UI Domain");
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Custom("ui".into()),
                path: AssetPath::new("UI/Main.eui").unwrap(),
                display_name: "Main".into(),
                tags: BTreeSet::new(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.checkpoint",
            "project.resource.create",
            "project.resource.duplicate",
            "project.resource.delete",
            "project.resource.restore",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.rename",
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
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(10_000),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(Arc::new(adapter)).unwrap();
        session
            .register_domain_adapter(Arc::new(
                blueprint_editor::BlueprintLibraryProjectAdapter::new(),
            ))
            .unwrap();
        Self {
            principal,
            ids: SequenceIdGenerator::new(20_000),
            asset,
            session,
        }
    }

    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate::<ProjectCommandId>(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: format!("{command:?}"),
            merge_key: None,
            dry_run: false,
            command,
        }
    }

    async fn execute(&mut self, command: ProjectCommand) -> cell_project::ProjectCommandResult {
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "command {:?}: {:?}",
            request.command,
            result.diagnostics
        );
        result
    }

    fn action(
        &mut self,
        target: ui_editor::NodeId,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
        revision: u64,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate::<SemanticRequestId>(),
                target: widget_ref(self.asset, target),
                operation: name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }
}

fn widget_ref(asset: db::AssetId, node: ui_editor::NodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
    )
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).unwrap()
}

use blueprint_definition::{function_library::*, *};
use cell_project::ProjectDomainAdapter;
use ui_editor::resource_instance::UiConstructorProperty;
fn ns() -> cell_id::CellId {
    "8e5b814c-0e90-47a2-ae2a-d0f4c40564c2".parse().unwrap()
}
fn tid(key: &str) -> TypeId {
    derive_type_id(ns(), key).unwrap()
}
fn fid(key: &str) -> FieldId {
    derive_type_field_id(ns(), "point", key).unwrap()
}
fn tag(key: &str) -> VariantId {
    derive_type_variant_id(ns(), "state", key).unwrap()
}
fn owned(import: LibraryImportId, key: &str) -> PinType {
    PinType::LibraryType {
        import,
        type_id: tid(key),
    }
}
fn point(import: LibraryImportId, gain: f64) -> AuthorValue {
    AuthorValue::Struct {
        ty: owned(import, "point"),
        fields: BTreeMap::from([
            (fid("gain"), AuthorValue::Number(gain)),
            (fid("count"), AuthorValue::Integer(255)),
            (fid("large"), AuthorValue::Integer(i64::MAX)),
            (fid("color"), AuthorValue::Color([-0., 2.5, -3.25, 1.])),
            (fid("vector"), AuthorValue::Vector([-0., 4.25, -6.5])),
            (
                fid("state"),
                AuthorValue::Enum {
                    ty: owned(import, "state"),
                    variant: tag("done"),
                },
            ),
        ]),
    }
}
fn list(import: LibraryImportId) -> AuthorValue {
    AuthorValue::Array {
        ty: owned(import, "points"),
        items: vec![point(import, 0.1), point(import, -0.)],
    }
}
fn state(import: LibraryImportId) -> AuthorValue {
    AuthorValue::Enum {
        ty: owned(import, "state"),
        variant: tag("done"),
    }
}
fn declared(ids: &mut SequenceIdGenerator, selected: &str) -> BlueprintDefinition {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    // Keep each real query projection below the published 16 KiB field budget.
    // The tested type closure stays complete; unrelated scalar ports are absent.
    library.name = "Ctor".into();
    library.description.clear();
    let function = &mut library.functions[0];
    function.name = "Types".into();
    function.description.clear();
    function.category = "Types".into();
    function.inputs.clear();
    function.outputs.clear();
    function.parameters.clear();
    function.errors.clear();
    let member = |key: &str, data_type, numeric| StructFieldDeclaration {
        id: fid(key),
        name: key.into(),
        data_type,
        numeric,
    };
    library.types = vec![
        TypeDeclaration {
            id: tid("point"),
            name: "Point".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    member(
                        "gain",
                        PinType::Number,
                        Some(NumericContract {
                            value_type: ScalarType::Number32,
                            constraints: ScalarConstraints::Number {
                                min: Some(0.),
                                max: Some(2.),
                            },
                        }),
                    ),
                    member(
                        "count",
                        PinType::Integer,
                        Some(NumericContract {
                            value_type: ScalarType::Integer,
                            constraints: ScalarConstraints::Integer {
                                min: Some(1),
                                max: Some(255),
                            },
                        }),
                    ),
                    member("color", PinType::Color, None),
                    member("large", PinType::Integer, None),
                    member("vector", PinType::Vector, None),
                    member("state", PinType::NamedType(tid("state")), None),
                ],
            },
        },
        TypeDeclaration {
            id: tid("points"),
            name: "Points".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::NamedType(tid("point")),
                element_numeric: None,
                max_items: 4,
            },
        },
        TypeDeclaration {
            id: tid("state"),
            name: "State".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![
                    EnumVariantDeclaration {
                        id: tag("ready"),
                        name: "Ready".into(),
                    },
                    EnumVariantDeclaration {
                        id: tag("done"),
                        name: "Done".into(),
                    },
                ],
            },
        },
    ];
    library.validate(Default::default()).unwrap();
    let import = ids.generate();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "ui-constructor-type-descriptor".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    // This import is declaration data in the actual UI saved image. No algorithm,
    // package digest or runtime execution authority is supplied by this fixture.
    let mut def = BlueprintDefinition::new(ids.generate());
    def.library_imports.push(LibraryImport {
        id: import,
        reference_owner: None,
        library,
        callables: vec![reference],
        package_source: None,
    });
    for (key, type_key, value) in [
        ("record", "point", point(import, 0.)),
        ("list", "points", list(import)),
        ("enum", "state", state(import)),
    ] {
        if key != selected {
            continue;
        }
        let variable = ids.generate();
        def.variables.push(VariableDeclaration {
            id: variable,
            name: key.into(),
            data_type: owned(import, type_key),
            default: value,
        });
        def.interfaces.push(InterfaceDeclaration {
            id: ids.generate(),
            name: key.into(),
            kind: InterfaceKind::Property,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Public,
            inputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: owned(import, type_key),
            }],
            outputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: owned(import, type_key),
            }],
            graph: None,
            variable: Some(variable),
            event: None,
        });
    }
    def.validate(Default::default()).unwrap();
    def
}
fn projection(value: &SemanticValue) -> serde_json::Value {
    match value {
        SemanticValue::Null => serde_json::Value::Null,
        SemanticValue::Bool(v) => serde_json::json!(v),
        SemanticValue::Integer(v) => serde_json::json!(v),
        SemanticValue::Number(v) => {
            if v.fract() == 0. && v.abs() < 9_007_199_254_740_992. {
                serde_json::json!(*v as i64)
            } else {
                serde_json::json!(v)
            }
        }
        SemanticValue::Text(v) => serde_json::json!(v),
        SemanticValue::List(items) => {
            let pairs=!items.is_empty()&&items.iter().all(|v|matches!(v,SemanticValue::List(p) if p.len()==2&&matches!(p[0],SemanticValue::Text(_))));
            if pairs {
                let mut object = serde_json::Map::new();
                for v in items {
                    let SemanticValue::List(p) = v else {
                        unreachable!()
                    };
                    let SemanticValue::Text(k) = &p[0] else {
                        unreachable!()
                    };
                    assert!(object.insert(k.clone(), projection(&p[1])).is_none());
                }
                object.into()
            } else {
                items.iter().map(projection).collect::<Vec<_>>().into()
            }
        }
        SemanticValue::Object(items) => items
            .iter()
            .map(|(k, v)| (k.as_str().to_owned(), projection(v)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        SemanticValue::Reference(v) => serde_json::to_value(v).unwrap(),
    }
}
fn signatures(value: &SemanticValue) -> Vec<PublicInterfaceSignature> {
    let json = projection(value);
    json.as_array()
        .expect("actual constructor exports projection")
        .iter()
        .map(|row| serde_json::from_value(row["signature"].clone()).unwrap())
        .collect()
}
struct Setup {
    f: Fixture,
    parent: db::AssetId,
    child: db::AssetId,
    anchor: ui_editor::UiNodeId,
    definition: BlueprintDefinition,
    source: DeclarationSource,
}
impl Setup {
    async fn new(shared: bool) -> Self {
        Self::for_export(shared, "record").await
    }
    async fn for_export(shared: bool, selected: &str) -> Self {
        let adapter = UiProjectAdapter::new();
        let mut f = Fixture::new().await;
        let parent = f.asset;
        let project = f.session.state().catalog.project_id;
        f.execute(ProjectCommand::CreateAsset {
            parent: cell_project::ProjectEntryRef::Project { id: project },
            name: "ConstructorChild.eui".into(),
            kind: AssetKind::Custom("ui".into()),
        })
        .await;
        let child = *f
            .session
            .state()
            .catalog
            .assets
            .keys()
            .find(|id| **id != parent)
            .unwrap();
        let definition = declared(&mut f.ids, selected);
        let mut doc = adapter
            .decode_layout(&adapter.create_document(child).unwrap())
            .unwrap();
        doc.attachment = Some(BehaviorAttachment::from_inline(
            f.ids.generate(),
            EmbeddedBehavior {
                definition: definition.clone(),
                slot: Default::default(),
            },
        ));
        // Fixture authoring is still a real validated/published Project Command.
        f.execute(ProjectCommand::ReplaceAssetContent {
            asset: child,
            role: "content".into(),
            bytes: adapter.encode_layout(&doc).unwrap(),
        })
        .await;
        let source = if shared {
            let attachment = doc.attachment.as_ref().unwrap();
            let revision = f.session.state().working_copies[&child].revision;
            let action = SemanticActionRequest {
                request_id: f.ids.generate(),
                target: blueprint_editor::attachment_authoring::attachment_ref(
                    child.into_raw(),
                    attachment.slot_id,
                ),
                operation: name("behavior.extract_shared"),
                arguments: BTreeMap::new(),
                expected_revision: Some(revision),
                dry_run: false,
            };
            f.execute(ProjectCommand::ExtractDomainArtifact {
                asset: child,
                request: action,
                destination: cell_project::ProjectEntryRef::Project { id: project },
                name: "ConstructorTypes.bplib".into(),
                pin_new_reference: true,
            })
            .await;
            let current = adapter
                .decode_layout(&f.session.state().working_copies[&child].bytes)
                .unwrap();
            let BehaviorSource::Shared {
                resource,
                definition: actual,
            } = &current.attachment.as_ref().unwrap().source
            else {
                panic!()
            };
            assert_eq!(*actual, definition.id);
            assert_ne!(resource.asset, child);
            DeclarationSource {
                project: project.into_raw(),
                asset: resource.asset.into_raw(),
                definition: definition.id,
                pinned_revision: resource.pinned_revision.map(|r| r.into_raw()),
            }
        } else {
            DeclarationSource {
                project: project.into_raw(),
                asset: child.into_raw(),
                definition: definition.id,
                pinned_revision: None,
            }
        };
        if f.session.state().working_copies[&child].dirty {
            f.execute(ProjectCommand::CommitWorkingCopy {
                asset: child,
                message: "actual constructor declaration source".into(),
            })
            .await;
        }
        assert!(
            f.session.state().catalog.assets[&child]
                .current_revision
                .is_some()
        );
        f.asset = parent;
        // Keep a real Inline parent attachment: cold incremental opening must
        // not validate an orphan constructor cache before a nonincremental reset.
        let revision = f
            .session
            .state()
            .working_copies
            .get(&parent)
            .map_or(0, |w| w.revision);
        let ensure = SemanticActionRequest {
            request_id: f.ids.generate(),
            target: blueprint_editor::behavior::behavior_owner_ref(parent.into_raw()),
            operation: name("behavior.ensure"),
            arguments: BTreeMap::new(),
            expected_revision: Some(revision),
            dry_run: false,
        };
        f.execute(ProjectCommand::ApplySemanticAction {
            asset: parent,
            request: ensure,
        })
        .await;
        let resource = cell_project::ProjectDomainAssetReference {
            asset: child,
            expected_kind: Some(AssetKind::Custom("ui".into())),
            pinned_revision: None,
        };
        let create = f.action(
            UiProjectAdapter::initial_root(parent),
            "ui.resource_instance_create",
            BTreeMap::from([(
                name("ui.resource"),
                UiProjectAdapter::resource_reference_value(&resource).unwrap(),
            )]),
            f.session.state().working_copies[&parent].revision,
        );
        f.execute(create).await;
        let doc = adapter
            .decode_layout(&f.session.state().working_copies[&parent].bytes)
            .unwrap();
        let anchor = doc.nodes[&doc.root].children[0].child;
        Self {
            f,
            parent,
            child,
            anchor,
            definition,
            source,
        }
    }
    fn bytes(&self) -> Vec<u8> {
        self.f.session.state().working_copies[&self.parent]
            .bytes
            .to_vec()
    }
    fn action(
        &mut self,
        signature: &PublicInterfaceSignature,
        value: Option<AuthorValue>,
    ) -> ProjectCommand {
        let revision = self.f.session.state().working_copies[&self.parent].revision;
        let export = blueprint_editor::behavior::member_ref(
            self.child.into_raw(),
            signature.qualified.definition,
            "interfaces",
            signature.qualified.export,
        );
        self.f.action(
            self.anchor,
            "ui.constructor_property_set",
            BTreeMap::from([
                (
                    name("ui.export"),
                    SemanticValue::Reference(Box::new(export)),
                ),
                (
                    name("ui.value"),
                    value
                        .map(|value| {
                            UiProjectAdapter::constructor_property_value(&UiConstructorProperty {
                                signature: signature.clone(),
                                value,
                            })
                            .unwrap()
                        })
                        .unwrap_or(SemanticValue::Null),
                ),
            ]),
            revision,
        )
    }
    async fn signatures(&self) -> Vec<PublicInterfaceSignature> {
        let project = self.f.session.state().catalog.project_id;
        let view = self
            .f
            .session
            .query_domain(
                &self.f.principal,
                &cell_project::ProjectDomainQuery::new(self.parent),
            )
            .await
            .unwrap();
        let anchor = view
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference == widget_ref(self.parent, self.anchor))
            .unwrap();
        let SemanticValue::Object(contract) =
            &anchor.properties[&name("ui.resource_contract")].value
        else {
            panic!("actual resource contract")
        };
        let result = signatures(&contract[&name("ui.constructor_exports")]);
        assert_eq!(result.len(), 1);
        for sig in &result {
            assert_eq!(sig.qualified.project, project.into_raw());
            assert_eq!(sig.qualified.owner_asset, self.child.into_raw());
            assert_eq!(sig.declaration_source, Some(self.source));
            assert_eq!(sig.required_library_types.len(), 1);
            assert_eq!(
                sig.required_library_types[0].reference_owner,
                Some(self.source)
            );
        }
        let own = self
            .f
            .session
            .query_domain(
                &self.f.principal,
                &cell_project::ProjectDomainQuery::new(self.child),
            )
            .await
            .unwrap();
        let root = UiProjectAdapter::initial_root(self.child);
        let root = own
            .snapshot
            .nodes
            .iter()
            .find(|n| n.reference == widget_ref(self.child, root))
            .unwrap();
        let child_exports = signatures(&root.properties[&name("ui.constructor_exports")].value);
        assert_eq!(child_exports, result);
        result
    }
}
fn snapshot_instance(
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
    anchor: ui_editor::UiNodeId,
    project: db::ProjectId,
) -> SemanticValue {
    fn complete(value: serde_json::Value) -> SemanticValue {
        match value {
            serde_json::Value::Null => SemanticValue::Null,
            serde_json::Value::Bool(v) => SemanticValue::Bool(v),
            serde_json::Value::Number(v) => match v.as_i64() {
                Some(v) => SemanticValue::Integer(v),
                None => SemanticValue::Number(v.as_f64().unwrap()),
            },
            serde_json::Value::String(v) => SemanticValue::Text(v),
            serde_json::Value::Array(v) => {
                SemanticValue::List(v.into_iter().map(complete).collect())
            }
            serde_json::Value::Object(v) => SemanticValue::List(
                v.into_iter()
                    .map(|(k, v)| SemanticValue::List(vec![SemanticValue::Text(k), complete(v)]))
                    .collect(),
            ),
        }
    }
    let document = UiProjectAdapter::new().decode_layout(bytes).unwrap();
    let full = complete(
        serde_json::to_value(document.nodes[&anchor].resource_instance.as_ref().unwrap()).unwrap(),
    );
    let snapshot = UiProjectAdapter::new()
        .query_snapshot_with_project(project, asset, bytes, revision)
        .unwrap();
    let projected = &snapshot
        .nodes
        .iter()
        .find(|n| n.reference == widget_ref(asset, anchor))
        .unwrap()
        .properties[&name("ui.resource_instance")]
        .value;
    let size = serde_json::to_vec(&full).unwrap().len();
    if size > 16 * 1024 {
        assert_eq!(
            projected,
            &SemanticValue::Object(BTreeMap::from([
                (name("ui.omitted"), SemanticValue::Bool(true)),
                (name("ui.bytes"), SemanticValue::Integer(size as i64))
            ]))
        );
    } else {
        assert_eq!(projected, &full);
    }
    full
}
fn assert_diff(
    result: &cell_project::ProjectCommandResult,
    parent: db::AssetId,
    anchor: ui_editor::UiNodeId,
    before: SemanticValue,
    after: SemanticValue,
) {
    let target = widget_ref(parent, anchor);
    let mut found = false;
    for change in &result.diff.changes {
        if let cell_project::ProjectChange::Semantic { asset, diff, .. } = change {
            assert_eq!(*asset, parent);
            for change in &diff.changes {
                match change {
                    cell_semantics::SemanticChange::PropertyChanged {
                        target: actual,
                        property,
                        before: old,
                        after: new,
                    } if actual == &target && property == &name("ui.resource_instance") => {
                        assert_eq!(old.as_ref(), Some(&before));
                        assert_eq!(new.as_ref(), Some(&after));
                        found = true;
                    }
                    cell_semantics::SemanticChange::NodeUpdated {
                        before: old,
                        after: new,
                    } if old.reference == target && new.reference == target => {
                        assert_eq!(old.properties[&name("ui.resource_instance")].value, before);
                        assert_eq!(new.properties[&name("ui.resource_instance")].value, after);
                        found = true;
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(
        found,
        "complete semantic Diff omitted constructor payload: {:?}",
        result.diff
    );
}
fn normalized(value: AuthorValue) -> AuthorValue {
    match value {
        AuthorValue::Number(v) => {
            AuthorValue::Number(if v == 0. { 0. } else { f64::from(v as f32) })
        }
        AuthorValue::Color(mut v) => {
            for n in &mut v {
                if *n == 0. {
                    *n = 0.;
                }
            }
            AuthorValue::Color(v)
        }
        AuthorValue::Vector(mut v) => {
            for n in &mut v {
                if *n == 0. {
                    *n = 0.;
                }
            }
            AuthorValue::Vector(v)
        }
        AuthorValue::Struct { ty, fields } => AuthorValue::Struct {
            ty,
            fields: fields
                .into_iter()
                .map(|(k, v)| (k, normalized(v)))
                .collect(),
        },
        AuthorValue::Array { ty, items } => AuthorValue::Array {
            ty,
            items: items.into_iter().map(normalized).collect(),
        },
        v => v,
    }
}
fn assert_policy(v: &AuthorValue) {
    match v {
        AuthorValue::Struct { fields, .. } => {
            let AuthorValue::Number(g) = fields[&fid("gain")] else {
                panic!()
            };
            assert!(g.to_bits() == f64::from(0.1f32).to_bits() || g.to_bits() == 0f64.to_bits());
            let AuthorValue::Integer(count) = fields[&fid("count")] else {
                panic!()
            };
            assert_eq!(count, 255);
            let AuthorValue::Color(c) = fields[&fid("color")] else {
                panic!()
            };
            assert_eq!(c[0].to_bits(), 0f32.to_bits());
            assert_eq!(&c[1..], &[2.5, -3.25, 1.]);
            let AuthorValue::Vector(p) = fields[&fid("vector")] else {
                panic!()
            };
            assert_eq!(p[0].to_bits(), 0f64.to_bits());
            assert_eq!(&p[1..], &[4.25, -6.5]);
        }
        AuthorValue::Array { items, .. } => {
            for v in items {
                assert_policy(v);
            }
        }
        AuthorValue::Enum { .. } => {}
        _ => panic!("compound root required"),
    }
}
fn has_integer(value: &SemanticValue, wanted: i64) -> bool {
    match value {
        SemanticValue::Integer(v) => *v == wanted,
        SemanticValue::List(v) => v.iter().any(|v| has_integer(v, wanted)),
        SemanticValue::Object(v) => v.values().any(|v| has_integer(v, wanted)),
        _ => false,
    }
}
async fn actual_inline_and_shared_constructor_values_persist_normalized_with_diff_history_and_cold_reopen_case()
 {
    for shared in [false, true] {
        for selected in ["record", "list", "enum"] {
            let mut s = Setup::for_export(shared, selected).await;
            let signatures = s.signatures().await;
            let import = s.definition.library_imports[0].id;
            let source_bytes = s.f.session.state().working_copies[&s.child].bytes.clone();
            for sig in &signatures {
                let expected_type = sig.inputs[0].data_type;
                let value = if expected_type == owned(import, "point") {
                    point(import, 0.1)
                } else if expected_type == owned(import, "points") {
                    list(import)
                } else {
                    state(import)
                };
                let expected = normalized(value.clone());
                let before = s.bytes();
                let revision = s.f.session.state().working_copies[&s.parent].revision;
                let history = s.f.session.history_state().undo_len;
                let command = s.action(sig, Some(value));
                let result = s.f.execute(command).await;
                assert_eq!(s.f.session.history_state().undo_len, history + 1);
                let after = s.bytes();
                let doc = UiProjectAdapter::new().decode_layout(&after).unwrap();
                let property = &doc.nodes[&s.anchor]
                    .resource_instance
                    .as_ref()
                    .unwrap()
                    .properties[&sig.qualified.export];
                assert_eq!(format!("{:?}", property.value), format!("{expected:?}"));
                assert_policy(&property.value);
                assert_eq!(&property.signature, sig);
                let project = s.f.session.state().catalog.project_id;
                assert_diff(
                    &result,
                    s.parent,
                    s.anchor,
                    snapshot_instance(s.parent, &before, revision, s.anchor, project),
                    snapshot_instance(s.parent, &after, revision + 1, s.anchor, project),
                );
                assert_eq!(
                    s.f.session.state().working_copies[&s.child].bytes,
                    source_bytes
                );
                s.f.execute(ProjectCommand::Undo).await;
                assert_eq!(s.bytes(), before);
                s.f.execute(ProjectCommand::Redo).await;
                assert_eq!(s.bytes(), after);
                if selected == "record" {
                    let before = s.bytes();
                    let revision = s.f.session.state().working_copies[&s.parent].revision;
                    let mut changed = property.value.clone();
                    let AuthorValue::Struct { fields, .. } = &mut changed else {
                        panic!()
                    };
                    fields.insert(fid("large"), AuthorValue::Integer(i64::MAX - 1));
                    let command = s.action(sig, Some(changed));
                    let result = s.f.execute(command).await;
                    let after = s.bytes();
                    let full_before =
                        snapshot_instance(s.parent, &before, revision, s.anchor, project);
                    let full_after =
                        snapshot_instance(s.parent, &after, revision + 1, s.anchor, project);
                    assert!(has_integer(&full_before, i64::MAX));
                    assert!(has_integer(&full_after, i64::MAX - 1));
                    assert_ne!(
                        full_before, full_after,
                        "MAX and MAX-1 must not collapse through f64 in full Diff"
                    );
                    assert_diff(&result, s.parent, s.anchor, full_before, full_after);
                }
            }
            s.f.execute(ProjectCommand::SaveAll).await;
            let saved = s.bytes();
            let principal = s.f.principal.clone();
            let mut cold = ProjectResourceSession::open(
                s.f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(99_000_000),
                Default::default(),
            )
            .await
            .unwrap();
            cold.register_domain_adapter(Arc::new(UiProjectAdapter::new()))
                .unwrap();
            cold.register_domain_adapter(Arc::new(
                blueprint_editor::BlueprintLibraryProjectAdapter::new(),
            ))
            .unwrap();
            assert_eq!(
                cold.state().working_copies[&s.parent].bytes.as_slice(),
                saved.as_slice()
            );
            assert!(!cold.state().working_copies[&s.parent].dirty);
            let view = cold
                .query_domain(&principal, &cell_project::ProjectDomainQuery::new(s.parent))
                .await
                .unwrap();
            assert!(
                view.snapshot
                    .nodes
                    .iter()
                    .any(|n| n.reference == widget_ref(s.parent, s.anchor))
            );
            let doc = UiProjectAdapter::new().decode_layout(&saved).unwrap();
            for property in doc.nodes[&s.anchor]
                .resource_instance
                .as_ref()
                .unwrap()
                .properties
                .values()
            {
                assert_policy(&property.value);
                if selected == "record" {
                    let AuthorValue::Struct { fields, .. } = &property.value else {
                        panic!()
                    };
                    assert_eq!(fields[&fid("large")], AuthorValue::Integer(i64::MAX - 1));
                }
            }
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn actual_inline_and_shared_constructor_values_persist_normalized_with_diff_history_and_cold_reopen()
 {
    pollster::block_on(actual_inline_and_shared_constructor_values_persist_normalized_with_diff_history_and_cold_reopen_case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn actual_inline_and_shared_constructor_values_persist_normalized_with_diff_history_and_cold_reopen()
 {
    actual_inline_and_shared_constructor_values_persist_normalized_with_diff_history_and_cold_reopen_case().await;
}
async fn bad_cached_scope_and_late_members_never_replace_an_already_confirmed_constructor_case() {
    for shared in [false, true] {
        let mut s = Setup::new(shared).await;
        let import = s.definition.library_imports[0].id;
        let signature = s
            .signatures()
            .await
            .into_iter()
            .find(|p| p.inputs[0].data_type == owned(import, "point"))
            .unwrap();
        let command = s.action(&signature, Some(point(import, 0.1)));
        s.f.execute(command).await;
        let good = s.bytes();
        for which in 0..9 {
            let mut property = UiConstructorProperty {
                signature: signature.clone(),
                value: point(import, -0.),
            };
            match which {
                0 => {
                    property.signature.qualified.project =
                        s.f.ids.generate::<ProjectId>().into_raw()
                }
                1 => {
                    property
                        .signature
                        .declaration_source
                        .as_mut()
                        .unwrap()
                        .asset = s.parent.into_raw()
                }
                2 => {
                    property.signature.required_library_types[0]
                        .reference_owner
                        .as_mut()
                        .unwrap()
                        .asset = s.parent.into_raw()
                }
                3 => {
                    let AuthorValue::Struct { ty, .. } = &mut property.value else {
                        panic!()
                    };
                    *ty = PinType::ImportedLibraryType {
                        import: s.f.ids.generate(),
                        library: import,
                        type_id: tid("point"),
                    };
                }
                _ => {
                    let AuthorValue::Struct { fields, .. } = &mut property.value else {
                        panic!()
                    };
                    match which {
                        4 => {
                            fields.insert(fid("count"), AuthorValue::Integer(256));
                        }
                        5 => {
                            fields.insert(fid("foreign"), AuthorValue::Integer(1));
                        }
                        6 => {
                            fields.insert(
                                fid("state"),
                                AuthorValue::Enum {
                                    ty: owned(import, "state"),
                                    variant: tag("foreign"),
                                },
                            );
                        }
                        7 => {
                            fields.insert(fid("gain"), AuthorValue::Number(3.));
                        }
                        _ => {
                            fields.remove(&fid("color"));
                        }
                    }
                }
            }
            let command = s.action(&property.signature, Some(property.value));
            let state = s.f.session.state().clone();
            let history = s.f.session.history_state();
            let request = s.f.request(command);
            let result = s.f.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Rejected,
                "{:?}",
                result.diagnostics
            );
            assert_eq!(s.f.session.state(), &state);
            assert_eq!(s.f.session.history_state(), history);
            assert_eq!(s.bytes(), good);
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn bad_cached_scope_and_late_members_never_replace_an_already_confirmed_constructor() {
    pollster::block_on(
        bad_cached_scope_and_late_members_never_replace_an_already_confirmed_constructor_case(),
    );
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn bad_cached_scope_and_late_members_never_replace_an_already_confirmed_constructor() {
    bad_cached_scope_and_late_members_never_replace_an_already_confirmed_constructor_case().await;
}
async fn source_less_write_fails_but_reset_removes_a_now_invalid_cached_literal_case() {
    let mut s = Setup::new(false).await;
    let import = s.definition.library_imports[0].id;
    let signature = s
        .signatures()
        .await
        .into_iter()
        .find(|p| p.inputs[0].data_type == owned(import, "point"))
        .unwrap();
    let command = s.action(&signature, Some(point(import, 0.1)));
    let ProjectCommand::ApplySemanticAction { request, .. } = &command else {
        panic!()
    };
    let bytes = s.bytes();
    let revision = s.f.session.state().working_copies[&s.parent].revision;
    let adapter = UiProjectAdapter::new();
    assert!(
        adapter
            .apply_action(s.parent, &bytes, revision, request)
            .is_err()
    );
    let command = s.action(&signature, Some(point(import, 0.1)));
    s.f.execute(command).await;
    let mut doc = adapter.decode_layout(&s.bytes()).unwrap();
    let property = doc
        .nodes
        .get_mut(&s.anchor)
        .unwrap()
        .resource_instance
        .as_mut()
        .unwrap()
        .properties
        .get_mut(&signature.qualified.export)
        .unwrap();
    let AuthorValue::Struct { fields, .. } = &mut property.value else {
        panic!()
    };
    fields.insert(fid("count"), AuthorValue::Integer(256));
    let bad = adapter.encode_layout(&doc).unwrap();
    let command = s.action(&signature, None);
    let ProjectCommand::ApplySemanticAction { request, .. } = command else {
        panic!()
    };
    let result = adapter
        .apply_action(
            s.parent,
            &bad,
            s.f.session.state().working_copies[&s.parent].revision,
            &request,
        )
        .unwrap();
    let mut foreign = request.clone();
    foreign.arguments.insert(
        name("ui.export"),
        SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
            s.child.into_raw(),
            s.f.ids.generate(),
            "interfaces",
            signature.qualified.export,
        ))),
    );
    assert!(
        adapter
            .apply_action(
                s.parent,
                &bad,
                s.f.session.state().working_copies[&s.parent].revision,
                &foreign
            )
            .is_err()
    );
    let clean = adapter.decode_layout(&result.bytes).unwrap();
    assert!(
        clean.nodes[&s.anchor]
            .resource_instance
            .as_ref()
            .unwrap()
            .properties
            .is_empty()
    );
    // With no cached value, the absence cannot itself authorize a MemberRef.
    assert!(
        adapter
            .apply_action(
                s.parent,
                &result.bytes,
                s.f.session.state().working_copies[&s.parent].revision,
                &request
            )
            .is_err()
    );
    let command = s.action(&signature, None);
    s.f.execute(command).await;
    let clean = s.bytes();
    let command = s.action(&signature, None);
    let result = s.f.execute(command).await;
    assert_eq!(
        s.bytes(),
        clean,
        "a repeated, source-verified reset changes no UI bytes"
    );
    for change in &result.diff.changes {
        if let cell_project::ProjectChange::Semantic { asset, diff, .. } = change {
            if *asset == s.parent {
                assert!(
                    diff.changes.is_empty(),
                    "Adapter NoChange must not invent semantic changes"
                );
            }
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn source_less_write_fails_but_reset_removes_a_now_invalid_cached_literal() {
    pollster::block_on(
        source_less_write_fails_but_reset_removes_a_now_invalid_cached_literal_case(),
    );
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn source_less_write_fails_but_reset_removes_a_now_invalid_cached_literal() {
    source_less_write_fails_but_reset_removes_a_now_invalid_cached_literal_case().await;
}

async fn unnormalized_constructor_fragment_and_content_replacement_cannot_bypass_the_setter_case() {
    for shared in [false, true] {
        let mut s = Setup::new(shared).await;
        let import = s.definition.library_imports[0].id;
        let signature = s
            .signatures()
            .await
            .into_iter()
            .find(|p| p.inputs[0].data_type == owned(import, "point"))
            .unwrap();
        let command = s.action(&signature, Some(point(import, 0.1)));
        s.f.execute(command).await;
        let good = s.bytes();
        let adapter = UiProjectAdapter::new();
        for raw_zero in [false, true] {
            let mut doc = adapter.decode_layout(&good).unwrap();
            let property = doc
                .nodes
                .get_mut(&s.anchor)
                .unwrap()
                .resource_instance
                .as_mut()
                .unwrap()
                .properties
                .get_mut(&signature.qualified.export)
                .unwrap();
            let AuthorValue::Struct { fields, .. } = &mut property.value else {
                panic!()
            };
            if raw_zero {
                fields.insert(fid("gain"), AuthorValue::Number(-0.));
            } else {
                fields.insert(fid("gain"), AuthorValue::Number(0.1));
            }
            assert_eq!(property.signature, signature);
            let bad = adapter.encode_layout(&doc).unwrap();
            let state = s.f.session.state().clone();
            let history = s.f.session.history_state();
            let command = ProjectCommand::ReplaceAssetContent {
                asset: s.parent,
                role: "content".into(),
                bytes: bad,
            };
            let request = s.f.request(command);
            let result = s.f.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Rejected,
                "noncanonical replacement: {:?}",
                result.diagnostics
            );
            assert_eq!(s.f.session.state(), &state);
            assert_eq!(s.f.session.history_state(), history);
            assert_eq!(s.bytes(), good);
            let registry = eui::WidgetFactoryRegistry::default();
            let budget = ui_editor::layout_document::LayoutBudget::default();
            let fragment = doc
                .copy_fragment(&[s.anchor], &registry, budget)
                .unwrap()
                .encode(&registry, budget)
                .unwrap();
            let current = adapter.decode_layout(&good).unwrap();
            let revision = s.f.session.state().working_copies[&s.parent].revision;
            let command = s.f.action(
                current.root,
                "ui.widget_paste",
                BTreeMap::from([(name("ui.fragment"), SemanticValue::Text(fragment))]),
                revision,
            );
            let request = s.f.request(command);
            let result = s.f.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Rejected,
                "noncanonical paste: {:?}",
                result.diagnostics
            );
            assert_eq!(s.f.session.state(), &state);
            assert_eq!(s.f.session.history_state(), history);
            assert_eq!(s.bytes(), good);
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn unnormalized_constructor_fragment_and_content_replacement_cannot_bypass_the_setter() {
    pollster::block_on(
        unnormalized_constructor_fragment_and_content_replacement_cannot_bypass_the_setter_case(),
    );
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn unnormalized_constructor_fragment_and_content_replacement_cannot_bypass_the_setter() {
    unnormalized_constructor_fragment_and_content_replacement_cannot_bypass_the_setter_case().await;
}
async fn session_reset_preserves_publication_invariants_and_repairs_accepted_orphans_case() {
    let mut s = Setup::new(false).await;
    let import = s.definition.library_imports[0].id;
    let signature = s
        .signatures()
        .await
        .into_iter()
        .find(|p| p.inputs[0].data_type == owned(import, "point"))
        .unwrap();
    let command = s.action(&signature, Some(point(import, 0.1)));
    s.f.execute(command).await;
    let mut foreign = signature.clone();
    foreign.qualified.definition = s.f.ids.generate();
    let command = s.action(&foreign, None);
    let state = s.f.session.state().clone();
    let history = s.f.session.history_state();
    let request = s.f.request(command);
    let result = s.f.session.execute(&request).await;
    assert_eq!(result.status, ProjectCommandStatus::Rejected);
    assert_eq!(s.f.session.state(), &state);
    assert_eq!(s.f.session.history_state(), history);
    let revision = s.f.session.state().working_copies[&s.child].revision;
    let request = SemanticActionRequest {
        request_id: s.f.ids.generate(),
        target: blueprint_editor::behavior::member_ref(
            s.child.into_raw(),
            signature.qualified.definition,
            "interfaces",
            signature.qualified.export,
        ),
        operation: name("behavior.interface_delete"),
        arguments: BTreeMap::new(),
        expected_revision: Some(revision),
        dry_run: false,
    };
    let command = ProjectCommand::ApplySemanticAction {
        asset: s.child,
        request,
    };
    let state = s.f.session.state().clone();
    let history = s.f.session.history_state();
    #[cfg(not(feature = "memory-first-authoring"))]
    let retired = {
        let request = s.f.request(command);
        let result = s.f.session.execute(&request).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Rejected,
            "durable publication cannot strand a constructor: {:?}",
            result.diagnostics
        );
        assert!(result.diagnostics.iter().any(|d| {
            d.message
                .contains("constructor Property export no longer exists")
        }));
        assert_eq!(s.f.session.state(), &state);
        assert_eq!(s.f.session.history_state(), history);
        false
    };
    #[cfg(feature = "memory-first-authoring")]
    let retired = {
        let request = cell_project::ProjectSessionEditRequest {
            command: s.f.request(command),
            expected: s.f.session.edit_cursor(),
        };
        let result = s.f.session.accept_in_session(&request).await;
        match result.status {
            cell_project::ProjectSessionEditStatus::AcceptedInSession => {
                assert_eq!(result.to.seq, result.from.seq + 1);
                true
            }
            cell_project::ProjectSessionEditStatus::Rejected => {
                assert!(
                    result.diagnostics.iter().any(|d| d
                        .message
                        .contains("constructor Property export no longer exists")
                        || d.message.contains("constructor cached ABI")),
                    "unexpected retirement refusal: {:?}",
                    result.diagnostics
                );
                assert_eq!(s.f.session.state(), &state);
                assert_eq!(s.f.session.history_state(), history);
                println!(
                    "actual source retirement remains prohibited by the formal candidate relation gate; no orphan state was fabricated"
                );
                false
            }
            _ => panic!(
                "unexpected source retirement status {:?}: {:?}",
                result.status, result.diagnostics
            ),
        }
    };
    let actual = UiProjectAdapter::new()
        .decode_layout(&s.f.session.state().working_copies[&s.child].bytes)
        .unwrap();
    assert_eq!(
        actual
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .interfaces
            .iter()
            .all(|e| e.id != signature.qualified.export),
        retired
    );
    println!("actual source export retired before reset: {retired}");
    #[cfg(feature = "memory-first-authoring")]
    assert!(
        retired,
        "this candidate's memory-first contract must exercise the real orphan repair path, including in Chrome"
    );
    let command = s.action(&signature, None);
    let history = s.f.session.history_state().undo_len;
    #[cfg(not(feature = "memory-first-authoring"))]
    {
        let result = s.f.execute(command).await;
        assert!(!result.diff.changes.is_empty());
        assert_eq!(s.f.session.history_state().undo_len, history + 1);
    }
    #[cfg(feature = "memory-first-authoring")]
    {
        let request = cell_project::ProjectSessionEditRequest {
            command: s.f.request(command),
            expected: s.f.session.edit_cursor(),
        };
        let result = s.f.session.accept_in_session(&request).await;
        assert_eq!(
            result.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession,
            "real cold Inline session reset: {:?}",
            result.diagnostics
        );
        assert_eq!(result.to.seq, result.from.seq + 1);
        assert!(!result.changes.is_empty());
        assert_eq!(
            s.f.session.history_state().undo_len,
            history + 1,
            "one constructor confirmation before the separate SaveAll"
        );
        let cursor = s.f.session.edit_cursor();
        let request = s.f.request(ProjectCommand::SaveAll);
        let saved = s.f.session.save_all_in_session(&request, cursor).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            saved.command.diagnostics
        );
    }
    let doc = UiProjectAdapter::new().decode_layout(&s.bytes()).unwrap();
    assert!(
        doc.attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .is_some()
    );
    assert!(
        doc.nodes[&s.anchor]
            .resource_instance
            .as_ref()
            .unwrap()
            .properties
            .is_empty()
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn session_reset_preserves_publication_invariants_and_repairs_accepted_orphans() {
    pollster::block_on(
        session_reset_preserves_publication_invariants_and_repairs_accepted_orphans_case(),
    );
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test]
async fn session_reset_preserves_publication_invariants_and_repairs_accepted_orphans() {
    session_reset_preserves_publication_invariants_and_repairs_accepted_orphans_case().await;
}
