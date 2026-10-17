//! Real sync-number IR/package admission and the ordinary Project author path.
//! No execution grant or guest runtime is substituted by this author regression.
#![cfg(feature = "memory-first-authoring")]

use blueprint_editor::{author_commands::*, function_library::*, *};
use cell_blueprint_function::{blueprint_sync_number, contract_digest};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection,
    pack::pack_library,
    package::{PackageFile, write_zip},
    section::SYNC_NUMBER_PROFILE,
    sync_guest,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

fn archive() -> Vec<u8> {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].inputs.truncate(1);
    let digest = contract_digest(&library, "lerp").unwrap();
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: SYNC_NUMBER_PROFILE.into(),
        library,
        entries: vec![ModuleEntry {
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest,
            entry_key: 0,
        }],
    };
    let program = blueprint_sync_number!(|value| value * 2.0 + 1.0).unwrap();
    let module = sync_guest::generate(&section, &program).unwrap();
    write_zip(
        &pack_library(
            vec![PackageFile::new("code/number.wasm", module.bytes().clone())],
            PackageFile::new("license.txt", b"sync number author fixture\n".to_vec()),
            vec![],
        )
        .unwrap(),
    )
    .unwrap()
}

struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(461_900_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "Sync Number formal author");
        let scope = "project"
            .parse::<ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.resource.import",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let mut session = Session::create(
            MemoryStorage::default(),
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(461_910_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(
                function_package_adapter::FunctionPackageProjectAdapter,
            ))
            .unwrap();
        Self {
            session,
            principal,
            ids: SequenceIdGenerator::new(461_920_000),
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "同步 Number 正式作者验收".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn accept(&mut self, command: ProjectCommand) -> ProjectSessionEditResult {
        let command = self.request(command);
        let expected = self.session.edit_cursor();
        let result = self
            .session
            .accept_in_session(&ProjectSessionEditRequest { command, expected })
            .await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        result
    }
    async fn save(&mut self) {
        let request = self.request(ProjectCommand::SaveAll);
        let cursor = self.session.edit_cursor();
        let saved = self.session.save_all_in_session(&request, cursor).await;
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        assert_eq!(saved.saved_through, cursor);
    }
    async fn body(&mut self, asset: db::AssetId) -> ProjectWorkingCopy {
        self.session
            .read_domain_document(&self.principal, asset)
            .await
            .unwrap()
    }
    async fn import(&mut self, bytes: &[u8]) -> ImportAssetIdentity {
        use function_package_document::*;
        let descriptor = FunctionPackageDocument::from_archive(bytes).unwrap();
        let context = OperationContext::default();
        let run = self
            .session
            .begin_import(
                &self.principal,
                self.session.revision(),
                ImportBudget::default(),
                &context,
            )
            .await
            .unwrap();
        let mut blobs = Vec::new();
        for chunk in &descriptor.chunks {
            let data = &bytes[chunk.offset as usize..(chunk.offset + chunk.len) as usize];
            let blob = self
                .session
                .stage_import_blob(&run, &self.principal, data, &context)
                .await
                .unwrap();
            blobs.push(ImportCandidateBlob {
                role: chunk.role.clone(),
                blob,
            });
        }
        let seal = self
            .session
            .seal_import(&run, &self.principal, &context)
            .await
            .unwrap();
        let graph = ImportCandidateGraph {
            assets: vec![ImportCandidateAsset {
                key: CandidateAssetKey::new("sync-number").unwrap(),
                kind: function_package_kind(),
                path: db::AssetPath::new("SyncNumber.cellfunclib").unwrap(),
                display_name: "Sync Number".into(),
                tags: BTreeSet::new(),
                document: encode_function_package_document(&descriptor).unwrap(),
                blobs,
                bindings: BTreeMap::new(),
            }],
            ..Default::default()
        };
        let request = self.request(ProjectCommand::ImportResourceGraph {
            destination: ProjectEntryRef::Project {
                id: self.session.state().catalog.project_id,
            },
        });
        let prepared = self
            .session
            .prepare_import_graph(&request, seal, graph, &Default::default())
            .await
            .unwrap();
        let source = *prepared.imported_assets().values().next().unwrap();
        let cursor = self.session.edit_cursor();
        let accepted = self
            .session
            .accept_prepared_in_session(prepared, cursor)
            .await;
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        self.save().await;
        source
    }
    async fn plan(
        &mut self,
        asset: db::AssetId,
        kind: BlueprintEditKind,
    ) -> ProjectSessionEditRequest {
        let body = self.body(asset).await;
        let document = decode_program(&body.bytes).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let graph = GraphTarget::Definition {
            definition: definition.id,
            graph: document.main_graph,
        };
        let editor =
            BlueprintEditor::from_graph_data(definition.graph(document.main_graph).unwrap())
                .unwrap();
        let plan = BlueprintAuthorPlan::from_kind_for_graph(asset, graph, &editor, kind)
            .unwrap()
            .unwrap();
        assert!(matches!(
            plan.operation,
            "blueprint.library_call_create" | "blueprint.property_set"
        ));
        if plan.operation == "blueprint.property_set" {
            assert_eq!(
                plan.arguments[&"blueprint.property_name".parse().unwrap()],
                SemanticValue::Text("blueprint.library_input".into())
            );
        }
        let request = SemanticActionRequest {
            request_id: self.ids.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(body.revision),
            dry_run: false,
        };
        let command = self.request(ProjectCommand::ApplySemanticAction { asset, request });
        ProjectSessionEditRequest {
            command,
            expected: self.session.edit_cursor(),
        }
    }
}

fn call(document: &BlueprintProgramDocument) -> &NodeData {
    document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::LibraryCall)
        .unwrap()
}
fn assert_number_function(document: &BlueprintProgramDocument, entry: &LibraryCatalogEntry) {
    let definition = document.attachment.inline_definition().unwrap();
    let node = call(document);
    let NodeProperty::LibraryCall(property) = &node.property else {
        panic!("ordinary LibraryCall required")
    };
    assert!(property.context_target.is_none());
    assert_eq!(node.pins.len(), 2);
    assert_eq!(node.dynamic_pins.len(), 2);
    assert!(
        node.dynamic_pins
            .iter()
            .all(|pin| pin.data_type == PinType::Number)
    );
    assert_eq!(
        node.dynamic_pins
            .iter()
            .filter(|pin| pin.direction == PinDirection::Input)
            .count(),
        1
    );
    assert_eq!(
        node.dynamic_pins
            .iter()
            .filter(|pin| pin.direction == PinDirection::Output)
            .count(),
        1
    );
    assert!(
        !node
            .dynamic_pins
            .iter()
            .any(|pin| pin.data_type == PinType::Flow)
    );
    let import = definition
        .library_imports
        .iter()
        .find(|import| Some(import.id) == property.import)
        .unwrap();
    assert_eq!(import.callables, vec![entry.reference.clone()]);
    assert_eq!(import.package_source, entry.package_source);
    assert_eq!(import.library, *entry.library);
}
fn input(node: NodeId, port: PortId, value: f64) -> BlueprintEditKind {
    BlueprintEditKind::SetProperty {
        node,
        name: "blueprint.library_input".into(),
        value: function_library::override_value(port, SemanticValue::Number(value)),
    }
}
fn compile(
    project: db::ProjectId,
    asset: db::AssetId,
    published: ProjectRevision,
    body: &ProjectWorkingCopy,
    entry: &LibraryCatalogEntry,
) {
    let document = decode_program(&body.bytes).unwrap();
    let definition = document.attachment.inline_definition().unwrap();
    let resource = blueprint::FrozenResourceRef {
        project: project.into_raw(),
        resource: asset.into_raw(),
        kind: blueprint::ResourceKind::Blueprint,
        version: blueprint::ResourceVersion::Author {
            project_revision: published.value(),
            document_revision: body.revision,
            fingerprint: *db::BlobId::for_bytes(&body.bytes).as_bytes(),
        },
    };
    let compiled = compile_definition(CompileDefinitionInput {
        owner: blueprint::SourceOwner {
            project: project.into_raw(),
            resource: asset.into_raw(),
            definition: definition.id,
        },
        source: blueprint::DefinitionSourceKey {
            definition: definition.id,
            resource,
        },
        definition,
        library_catalog: std::slice::from_ref(entry),
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &blueprint::builtin_operation_specs(),
        module: CompileModuleKind::Blueprint {
            main_graph: document.main_graph,
        },
    })
    .unwrap();
    assert_eq!(compiled.required_library_calls.len(), 1);
    assert_eq!(
        compiled.required_library_calls[0].reference(),
        &entry.reference
    );
    assert!(
        compiled
            .required_library_calls
            .iter()
            .all(|call| !call.is_task() && call.context_target().is_none())
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sync_number_formal_import_command_draft_history_and_new_session_keep_exact_package() {
    pollster::block_on(async {
        use function_package_document::*;
        let bytes = archive();
        let descriptor = FunctionPackageDocument::from_archive(&bytes).unwrap();
        assert_eq!(descriptor.modules[0].profile, SYNC_NUMBER_PROFILE);
        let function = &descriptor.library.functions[0];
        assert_eq!(
            (
                function.effect,
                function.call_kind,
                function.state_model,
                function.determinism,
                function.query_epoch
            ),
            (
                CallableEffect::Compute,
                CallableKind::Function,
                CallableStateModel::Invocation,
                CallableDeterminism::InputDeterministic,
                QueryEpoch::None
            )
        );
        assert!(function.host_context.is_none());
        assert_eq!(function.inputs.len(), 1);
        assert_eq!(function.outputs.len(), 1);
        assert_eq!(function.inputs[0].value_type, ScalarType::Number);
        assert_eq!(function.outputs[0].value_type, ScalarType::Number);
        let mut f = Fixture::new().await;
        let source = f.import(&bytes).await;
        let project = f.session.state().catalog.project_id;
        let source_ref = LibraryPackageSource {
            project: project.into_raw(),
            asset: source.asset.into_raw(),
            revision: source.revision.unwrap().into_raw(),
        };
        let entry = descriptor.catalog_entries(source_ref).unwrap().remove(0);
        assert_eq!(
            entry.reference.identity.contract_digest,
            contract_digest(&descriptor.library, "lerp").unwrap()
        );
        let package_revision = f.session.state().catalog.assets[&source.asset].current_revision;
        assert_eq!(package_revision, source.revision);
        f.accept(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: "Main.bp".into(),
            kind: db::AssetKind::Blueprint,
        })
        .await;
        let asset = f
            .session
            .state()
            .catalog
            .assets
            .values()
            .find(|asset| asset.kind == db::AssetKind::Blueprint)
            .unwrap()
            .id;
        let request = f
            .plan(
                asset,
                BlueprintEditKind::CreateLibraryCall {
                    entry: entry.clone(),
                    position: math::Vec2::new(120., 80.),
                },
            )
            .await;
        let ProjectCommand::ApplySemanticAction {
            request: action, ..
        } = &request.command.command
        else {
            unreachable!()
        };
        assert_eq!(action.operation.as_str(), "blueprint.library_call_create");
        let before = f.session.history_state();
        let cursor = f.session.edit_cursor();
        let published = f.session.revision();
        let accepted = f.session.accept_in_session(&request).await;
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(accepted.history.undo_len, before.undo_len + 1);
        assert_eq!(f.session.revision(), published);
        let created = decode_program(&f.body(asset).await.bytes).unwrap();
        assert_number_function(&created, &entry);
        let node = call(&created).id;
        let pins = call(&created).pins.clone();
        f.accept(ProjectCommand::Undo).await;
        assert!(
            !decode_program(&f.body(asset).await.bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .graph(created.main_graph)
                .unwrap()
                .nodes
                .iter()
                .any(|item| item.id == node)
        );
        f.accept(ProjectCommand::Redo).await;
        assert_eq!(
            call(&decode_program(&f.body(asset).await.bytes).unwrap()).pins,
            pins
        );
        let port = derive_port_id(
            entry.library.namespace,
            "lerp",
            CallablePortRole::Input,
            "a",
        )
        .unwrap();
        let before = f.body(asset).await;
        let history = f.session.history_state();
        let cursor = f.session.edit_cursor();
        let request = f.plan(asset, input(node, port, 2.5)).await;
        let draft = f.session.prepare_session_edit(&request).await.unwrap();
        assert!(!draft.preview().changes.is_empty());
        drop(draft); // Cancel the original reviewed candidate; no compensating write.
        assert_eq!(f.body(asset).await, before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.revision(), published);
        let request = f.plan(asset, input(node, port, 2.5)).await;
        let prepared = f.session.prepare_session_edit(&request).await.unwrap();
        let confirmed = f.session.apply_prepared_session_edit(prepared).await;
        assert_eq!(
            confirmed.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{confirmed:?}"
        );
        assert_eq!(confirmed.from, cursor);
        assert_eq!(confirmed.to.seq, cursor.seq + 1);
        assert_eq!(confirmed.history.undo_len, history.undo_len + 1);
        assert_eq!(confirmed.published_revision, published);
        let changed = f.body(asset).await;
        assert_eq!(changed.revision, before.revision + 1);
        assert!(changed.dirty);
        let authored = decode_program(&changed.bytes).unwrap();
        assert_number_function(&authored, &entry);
        assert_eq!(call(&authored).pins, pins);
        let NodeProperty::LibraryCall(property) = &call(&authored).property else {
            unreachable!()
        };
        assert_eq!(property.input_overrides[&port], AuthorValue::Number(2.5));
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let same = f.plan(asset, input(node, port, 2.5)).await;
        let prepared = f.session.prepare_session_edit(&same).await.unwrap();
        assert!(prepared.preview().changes.is_empty());
        let no_op = f.session.apply_prepared_session_edit(prepared).await;
        assert_eq!(no_op.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(no_op.from, no_op.to);
        assert_eq!(f.body(asset).await, changed);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        f.accept(ProjectCommand::Undo).await;
        assert_eq!(
            call(&decode_program(&f.body(asset).await.bytes).unwrap()).pins,
            pins
        );
        f.accept(ProjectCommand::Redo).await;
        assert_eq!(
            decode_program(&f.body(asset).await.bytes).unwrap(),
            authored
        );
        compile(
            project,
            asset,
            f.session.revision(),
            &f.body(asset).await,
            &entry,
        );
        f.save().await;
        let saved = f.body(asset).await;
        assert!(!saved.dirty);
        let history = f.session.history_state();
        let cursor = f.session.edit_cursor();
        let published = f.session.revision();
        let same = f.plan(asset, input(node, port, 2.5)).await;
        let no_op = f.session.execute(&same.command).await;
        assert_eq!(no_op.status, ProjectCommandStatus::Validated, "{no_op:?}");
        assert!(no_op.diff.changes.is_empty());
        assert_eq!(f.body(asset).await, saved);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.revision(), published);
        let path: VirtualPath = format!(
            "project://Content/{}",
            f.session.state().catalog.assets[&asset].path.as_str()
        )
        .parse()
        .unwrap();
        assert_eq!(
            f.session
                .storage()
                .read(&path, &OperationContext::default())
                .unwrap()
                .as_slice(),
            saved.bytes.as_slice()
        );
        assert_eq!(
            f.session.state().catalog.assets[&source.asset].current_revision,
            package_revision
        );
        let mut reopened = Session::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(461_930_000),
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(
                function_package_adapter::FunctionPackageProjectAdapter,
            ))
            .unwrap();
        let reopened_body = reopened
            .read_domain_document(&f.principal, asset)
            .await
            .unwrap();
        assert_eq!(reopened_body.bytes, saved.bytes);
        let reopened_doc = decode_program(&reopened_body.bytes).unwrap();
        assert_number_function(&reopened_doc, &entry);
        assert_eq!(call(&reopened_doc).pins, pins);
        let package = reopened
            .read_domain_document(&f.principal, source.asset)
            .await
            .unwrap();
        let reopened_descriptor = decode_function_package_document(&package.bytes).unwrap();
        assert_eq!(reopened_descriptor, descriptor);
        let mut retained_archive = Vec::new();
        let revision = &reopened.state().catalog.revisions[&package_revision.unwrap()];
        for chunk in &reopened_descriptor.chunks {
            let blob = revision
                .blobs
                .iter()
                .find(|blob| blob.role == chunk.role)
                .unwrap()
                .blob;
            let hash = blob.hex();
            let path: VirtualPath = format!("project://.cell/objects/{}/{}", &hash[..2], hash)
                .parse()
                .unwrap();
            let data = reopened
                .storage()
                .read(&path, &OperationContext::default())
                .unwrap();
            assert_eq!(data.len() as u64, chunk.len);
            retained_archive.extend_from_slice(&data);
        }
        assert_eq!(
            retained_archive, bytes,
            "cold reopen must retain the original archive bytes"
        );
        reopened_descriptor
            .validate_archive(&retained_archive)
            .unwrap();
        assert_eq!(
            reopened_descriptor
                .catalog_entries(entry.package_source.unwrap())
                .unwrap(),
            vec![entry.clone()]
        );
        assert_eq!(
            reopened.state().catalog.assets[&source.asset].current_revision,
            package_revision
        );
        compile(project, asset, reopened.revision(), &reopened_body, &entry);
    });
}
