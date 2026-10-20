//! Pure static release through a real Project authority, with no command fallback.
use super::*;
use crate::test_session::TestSessionCell;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, Storage, StorageScheme, VirtualPath};
use db::{AssetRecord, AssetRevision, ProjectManifest, ResourceCatalog};
use std::cell::Cell;

type Authority = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct Port {
    authority: TestSessionCell<Authority>,
    principal: PrincipalContext,
    manifest: ProjectManifest,
    author_reads: Cell<usize>,
    commands: Cell<usize>,
    mutate_during_saved_blob: Cell<bool>,
    root: AssetId,
    saved: Vec<u8>,
    draft: Vec<u8>,
}
fn port_error(e: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("static release fixture", e.code, e.message)
}
fn path(s: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, s).unwrap()
}
fn object(storage: &MemoryStorage, bytes: &[u8]) -> BlobId {
    let hash = BlobId::for_bytes(bytes);
    let hex = hash.hex();
    storage
        .write_atomic(
            &path(&format!(".cell/objects/{}/{hex}", &hex[..2])),
            bytes,
            &OperationContext::default(),
        )
        .unwrap();
    hash
}
impl Port {
    async fn external_archive(archive: &[u8], extra_current_package: Option<bool>) -> Self {
        Self::external_archive_case(archive, extra_current_package, false).await
    }
    async fn external_call(archive: &[u8]) -> Self {
        Self::external_archive_case(archive, None, true).await
    }
    async fn external_archive_case(
        archive: &[u8],
        extra_current_package: Option<bool>,
        invoke: bool,
    ) -> Self {
        use blueprint_editor::*;
        let package = FunctionPackageDocument::from_archive(archive).unwrap();
        let mut ids = SequenceIdGenerator::new(92_510_000);
        let project = ids.generate::<ProjectId>();
        let root = ids.generate::<AssetId>();
        let package_asset = ids.generate::<AssetId>();
        let root_revision = ids.generate::<AssetRevisionId>();
        let package_revision = ids.generate::<AssetRevisionId>();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Static external archive");
        for capability in ["project.view", "asset.view", "project.checkpoint"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let source = LibraryPackageSource {
            project: project.into_raw(),
            asset: package_asset.into_raw(),
            revision: package_revision.into_raw(),
        };
        let entries = package.catalog_entries(source).unwrap();
        let callable = entries
            .iter()
            .find(|e| e.reference.identity.function_id == "concat")
            .cloned();
        let adapter = BlueprintProjectAdapter::new();
        let mut document = decode_program(&adapter.create_document(root).unwrap()).unwrap();
        let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
            panic!()
        };
        let import = ids.generate();
        definition.library_imports.push(LibraryImport {
            id: import,
            reference_owner: None,
            library: package.library.clone(),
            callables: entries.into_iter().map(|e| e.reference).collect(),
            package_source: Some(source),
        });
        if invoke {
            let graph = document.main_graph;
            let begin = definition
                .handlers
                .iter()
                .find(|handler| handler.host_event == "blueprint.ready")
                .unwrap()
                .entry;
            let call = function_library::create_call(
                definition,
                graph,
                callable.expect("sealed scalar probe concat"),
                [200., 0.],
            )
            .unwrap();
            let namespace = package.library.namespace;
            let NodeProperty::LibraryCall(property) = &mut definition
                .graphs
                .iter_mut()
                .find(|item| item.id == graph)
                .unwrap()
                .data
                .nodes
                .iter_mut()
                .find(|node| node.id == call)
                .unwrap()
                .property
            else {
                panic!()
            };
            for (key, text) in [("left", "已发布 Cell："), ("right", "真实外部函数🦀")]
            {
                property.input_overrides.insert(
                    cell_blueprint_function::derive_port_id(
                        namespace,
                        "concat",
                        cell_blueprint_function::CallablePortRole::Input,
                        key,
                    )
                    .unwrap(),
                    AuthorValue::String(text.into()),
                );
            }
            let print = ids.generate();
            let mut print_node = NodeData::new(print, NodeTemplate::PrintString);
            print_node.property = NodeProperty::PrintString(PrintStringProperty {
                text: "EXTERNAL_CALL_NOT_EXECUTED".into(),
                print_to_screen: false,
                print_to_log: true,
                ..Default::default()
            });
            definition
                .graphs
                .iter_mut()
                .find(|item| item.id == graph)
                .unwrap()
                .data
                .push_node(print_node, [450., 0.]);
            let output = cell_blueprint_function::derive_port_id(
                namespace,
                "concat",
                cell_blueprint_function::CallablePortRole::Output,
                "result",
            )
            .unwrap()
            .to_string();
            for (from, out, to, input) in [
                (begin, "then", call, "exec"),
                (call, "completed", print, "exec"),
                (call, output.as_str(), print, "value"),
            ] {
                let data = &mut definition
                    .graphs
                    .iter_mut()
                    .find(|item| item.id == graph)
                    .unwrap()
                    .data;
                let pin = |id, key: &str| {
                    let node = data.nodes.iter().find(|node| node.id == id).unwrap();
                    (0..node.pin_count())
                        .find(|i| {
                            node.pin(*i).is_some_and(|pin| {
                                pin.id == key
                                    || pin.port.is_some_and(|port| port.to_string() == key)
                            })
                        })
                        .map(|i| node.pins[i])
                        .expect("formal author node pin")
                };
                data.connections.push(ConnectionData {
                    from_node: from,
                    from_pin: pin(from, out),
                    to_node: to,
                    to_pin: pin(to, input),
                });
            }
        } else {
            let list = package
                .library
                .types
                .iter()
                .find(|d| matches!(d.body, TypeDeclarationKind::Array { .. }))
                .expect("frozen typed fixture must contain an actual List");
            let ty = PinType::LibraryType {
                import,
                type_id: list.id,
            };
            definition.variables.push(VariableDeclaration {
                id: ids.generate(),
                name: "Archive type only".into(),
                data_type: ty,
                default: AuthorValue::Array { ty, items: vec![] },
            });
        }
        definition.validate(Default::default()).unwrap();
        let root_bytes = encode_program(&document).unwrap();
        let package_bytes = encode_function_package_document(&package).unwrap();
        let storage = MemoryStorage::default();
        let mut package_blobs = vec![db::BlobReference {
            role: "content".into(),
            blob: object(&storage, &package_bytes),
            len: package_bytes.len() as u64,
        }];
        for chunk in &package.chunks {
            let part = &archive[chunk.offset as usize..(chunk.offset + chunk.len) as usize];
            assert_eq!(object(&storage, part), chunk.blob);
            package_blobs.push(db::BlobReference {
                role: chunk.role.clone(),
                blob: chunk.blob,
                len: chunk.len,
            });
        }
        let root_blobs = vec![db::BlobReference {
            role: "content".into(),
            blob: object(&storage, &root_bytes),
            len: root_bytes.len() as u64,
        }];
        for (asset, revision, kind, source_path, bytes, blobs) in [
            (
                root,
                root_revision,
                AssetKind::Blueprint,
                "Blueprints/Main.blueprint",
                &root_bytes,
                root_blobs,
            ),
            (
                package_asset,
                package_revision,
                function_package_kind(),
                "Functions/Typed.cellfn",
                &package_bytes,
                package_blobs,
            ),
        ] {
            catalog.assets.insert(asset, serde_json::from_value(serde_json::json!({"id":asset,"kind":kind,"path":source_path,"display_name":"Saved","tags":[],"current_revision":revision,"created_at":"2026-10-15T00:00:00Z","updated_at":"2026-10-15T00:00:00Z"})).unwrap());
            catalog.revisions.insert(revision, serde_json::from_value(serde_json::json!({"id":revision,"asset_id":asset,"parent":null,"author":principal.principal(),"created_at":"2026-10-15T00:00:00Z","message":"Actual immutable archive","blobs":blobs})).unwrap());
            storage
                .write_atomic(
                    &path(&format!("Content/{source_path}")),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        if let Some(corrupt_archive) = extra_current_package {
            // A real pinned historical dependency also causes the portable codec
            // to retain this asset's current saved image. Identical archive bytes
            // do not make the new publication source the old exact revision.
            let current = ids.generate::<AssetRevisionId>();
            let mut image = catalog.revisions[&package_revision].clone();
            image.id = current;
            image.parent = Some(package_revision);
            if corrupt_archive {
                // Keep the descriptor and immutable blob inventory internally
                // consistent while making this extra current ZIP invalid. The
                // original historical package stays intact and compilable.
                let mut bad_archive = archive.to_vec();
                bad_archive[0] ^= 0xff;
                let mut bad_document = package.clone();
                bad_document.archive_sha256 =
                    format!("sha256:{}", BlobId::for_bytes(&bad_archive).hex());
                for chunk in &mut bad_document.chunks {
                    chunk.blob = object(
                        &storage,
                        &bad_archive[chunk.offset as usize..(chunk.offset + chunk.len) as usize],
                    );
                }
                let bytes = encode_function_package_document(&bad_document).unwrap();
                image.blobs = vec![db::BlobReference {
                    role: "content".into(),
                    blob: object(&storage, &bytes),
                    len: bytes.len() as u64,
                }];
                image.blobs.extend(bad_document.blob_references());
            }
            catalog.revisions.insert(current, image);
            catalog
                .assets
                .get_mut(&package_asset)
                .unwrap()
                .current_revision = Some(current);
        }
        let mut authority = Authority::create(
            storage,
            ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), root)])).unwrap(),
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        authority
            .register_domain_adapter(Arc::new(adapter))
            .unwrap();
        authority
            .register_domain_adapter(Arc::new(FunctionPackageProjectAdapter))
            .unwrap();
        authority
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Blueprint],
            })
            .unwrap();
        Self {
            authority: TestSessionCell::new(authority),
            principal,
            manifest: ProjectManifest::new(project, "Static external archive"),
            author_reads: Cell::new(0),
            commands: Cell::new(0),
            mutate_during_saved_blob: Cell::new(false),
            root,
            saved: root_bytes,
            draft: vec![],
        }
    }
    async fn new(saved: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(92_410_000);
        let project = ids.generate();
        let root = ids.generate();
        let revision = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Static release");
        for cap in [
            "project.view",
            "asset.view",
            "project.checkpoint",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.set_entrypoint",
            "project.resource.rename",
            "project.resource.move",
            "project.resource.delete",
            "project.resource.create",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    cap.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let adapter = scene_editor::SceneProjectAdapter::new();
        let document = cell_3d::document::SceneDocument::new("Saved static main");
        let bytes = adapter.encode(&document).unwrap();
        let draft = adapter
            .encode(&cell_3d::document::SceneDocument::new(
                "Unsaved author body excluded",
            ))
            .unwrap();
        let storage = MemoryStorage::default();
        let hash = object(&storage, &bytes);
        let record:AssetRecord=serde_json::from_value(serde_json::json!({"id":root,"kind":AssetKind::Scene,"path":"Scenes/Main.scene","display_name":"Main","tags":[],"current_revision":if saved{Some(revision)}else{None},"created_at":"2026-10-15T00:00:00Z","updated_at":"2026-10-15T00:00:00Z"})).unwrap();
        catalog.assets.insert(root, record);
        if saved {
            let record:AssetRevision=serde_json::from_value(serde_json::json!({"id":revision,"asset_id":root,"parent":null,"author":principal.principal(),"created_at":"2026-10-15T00:00:00Z","message":"Saved source","blobs":[{"role":"content","blob":hash,"len":bytes.len()}]})).unwrap();
            catalog.revisions.insert(revision, record);
        }
        storage
            .write_atomic(
                &path("Content/Scenes/Main.scene"),
                &bytes,
                &OperationContext::default(),
            )
            .unwrap();
        let mut state =
            ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), root)])).unwrap();
        state.working_copies.insert(
            root,
            ProjectWorkingCopy {
                domain: "cell.scene".into(),
                revision: 7,
                bytes: Arc::new(draft.clone()).into(),
                dirty: true,
            },
        );
        let mut authority = Authority::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        authority
            .register_domain_adapter(Arc::new(adapter))
            .unwrap();
        authority
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Scene],
            })
            .unwrap();
        Self {
            authority: TestSessionCell::new(authority),
            principal,
            manifest: ProjectManifest::new(project, "Static release"),
            author_reads: Cell::new(0),
            commands: Cell::new(0),
            mutate_during_saved_blob: Cell::new(false),
            root,
            saved: bytes,
            draft,
        }
    }
    #[cfg(feature = "memory-authoring-test")]
    async fn accept_metadata(&self, command: ProjectCommand) {
        let mut a = self.authority.checkout();
        let request = ProjectSessionEditRequest {
            expected: a.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: cell_id::SystemIdGenerator.generate(),
                expected_revision: a.revision(),
                principal: self.principal.clone(),
                label: "Saved publication metadata fixture".into(),
                merge_key: None,
                dry_run: false,
                command,
            },
        };
        assert_eq!(
            a.accept_in_session(&request).await.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
    }
    fn revision(&self) -> ProjectRevision {
        self.authority.borrow().revision()
    }
}
impl ProjectSessionQueryPort for Port {
    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.authority.borrow().authorize_asset_views(
            &self.principal,
            project,
            assets,
            expected_revision,
        )
    }
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        let a = self.authority.borrow();
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            a.state(),
            a.revision(),
            false,
        ))
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(self.authority.borrow().state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.authority.borrow().history_state())
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        #[cfg(feature = "memory-authoring-test")]
        {
            Ok(Some(self.authority.borrow().edit_cursor()))
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            Ok(None)
        }
    }
    fn resource_package_companions(
        &self,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<Vec<AssetId>, ProjectSessionPortError> {
        self.authority
            .borrow()
            .resource_package_companions(&self.principal, assets, revision)
    }
    fn capture_resource_package_source(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        cursor: Option<ProjectEditCursor>,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ResourcePackageSourceHead> {
        Box::pin(async move {
            let authority = self.authority.checkout();
            authority
                .capture_resource_package_source(
                    &self.principal,
                    project,
                    revision,
                    cursor,
                    &context,
                )
                .await
        })
    }
    fn verify_resource_package_source(
        &self,
        source: &ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        self.authority
            .borrow()
            .verify_resource_package_source(&self.principal, source)
    }
    fn query_entrypoint(
        &self,
        request: ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, ProjectEntrypointView> {
        Box::pin(async move {
            let a = self.authority.checkout();
            a.query_entrypoint(&self.principal, &request)
                .await
                .map_err(port_error)
        })
    }
    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            let a = self.authority.checkout();
            a.read_asset_metadata(&self.principal, project, asset, revision)
                .await
                .map_err(port_error)
        })
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.author_reads.set(self.author_reads.get() + 1);
            let a = self.authority.checkout();
            a.read_author_document(&self.principal, &request, &context)
                .await
        })
    }
    fn read_saved_author_document(
        &self,
        request: ProjectSavedAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument> {
        Box::pin(async move {
            let a = self.authority.checkout();
            a.read_saved_author_document(&self.principal, &request, &context)
                .await
        })
    }
    fn saved_publication_snapshot(
        &self,
        project: ProjectId,
        expected: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectSavedPublicationSnapshot> {
        Box::pin(async move {
            let a = self.authority.checkout();
            a.saved_publication_snapshot(&self.principal, project, expected)
                .await
        })
    }
    fn read_saved_publication_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            let mut a = self.authority.checkout();
            #[cfg(feature = "memory-authoring-test")]
            if self.mutate_during_saved_blob.replace(false) {
                let edit = ProjectSessionEditRequest {
                    expected: a.edit_cursor(),
                    command: ProjectCommandRequest {
                        command_id: cell_id::SystemIdGenerator.generate(),
                        expected_revision: a.revision(),
                        principal: self.principal.clone(),
                        label: "Concurrent accepted rename during saved publication".into(),
                        merge_key: None,
                        dry_run: false,
                        command: ProjectCommand::RenameEntry {
                            target: ProjectEntryRef::Asset { id: self.root },
                            name: "Concurrent.scene".into(),
                        },
                    },
                };
                assert_eq!(
                    a.accept_in_session(&edit).await.status,
                    ProjectSessionEditStatus::AcceptedInSession
                );
            }
            a.read_saved_publication_blob(&self.principal, &request, &context)
                .await
        })
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            let a = self.authority.checkout();
            a.read_resource_blob(&self.principal, &request, &context)
                .await
        })
    }
}
impl ProjectSessionAdapterPort for Port {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.authority
            .borrow_mut()
            .register_domain_adapter(adapter)
            .map_err(port_error)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self.authority.borrow().domain_adapter_count())
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(self.authority.borrow().domain_adapter_names())
    }
}
impl ProjectSessionCommandPort for Port {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.commands.set(self.commands.get() + 1);
        Box::pin(async {
            panic!("static publication must never execute an author or Save command")
        })
    }
}
impl ProjectSessionExternalPort for Port {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[test]
fn saved_static_release_uses_real_compiler_and_cellpack_without_author_reads_or_writes() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let before = port.authority.borrow().state().clone();
        let history = port.authority.borrow().history_state();
        let revision = port.revision();
        for target in [LibraryTarget::Native, LibraryTarget::Web] {
            let mut release =
                publish_saved_main(&port, revision, target, &[], OperationContext::default())
                    .await
                    .unwrap();
            cell_project::validate_resource_package(&release.cellpack).unwrap();
            assert_eq!(
                release.report.cellpack_digest,
                BlobId::for_bytes(&release.cellpack)
            );
            assert_eq!(release.report.cellpack_bytes, release.cellpack.len());
            assert_eq!(release.report.root.document, BlobId::for_bytes(&port.saved));
            assert_ne!(release.report.root.document, BlobId::for_bytes(&port.draft));
            assert_eq!(release.report.required_versions.len(), 1);
            assert!(release.report.external_packages.is_empty());
            assert!(!release.report.includes_unsaved_author_documents);
            assert!(!release.report.creates_execution_approval);
            assert_eq!(release.report.target, target);
            assert_eq!(release.report.schema_id, RELEASE_REPORT_SCHEMA);
            assert_eq!(release.report.schema_version, RELEASE_REPORT_VERSION);
            assert!(!release.report.json().unwrap().is_empty());
            release.report.schema_id.push_str(".foreign");
            assert!(release.report.json().is_err());
            release.report.schema_id = RELEASE_REPORT_SCHEMA.into();
            release.report.schema_version += 1;
            assert!(release.report.json().is_err());
        }
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.authority.borrow().history_state(), history);
        assert_eq!(port.revision(), revision);
        assert!(port.authority.borrow().state().working_copies[&port.root].dirty);
    });
}

#[test]
fn report_counter_accepts_exact_bound_and_rejects_next_write_without_growth() {
    use std::io::Write;
    let mut count = ReportByteCount(MAX_REPORT_BYTES - 3);
    count.write_all(b"end").unwrap();
    assert_eq!(count.0, MAX_REPORT_BYTES);
    assert!(count.write_all(b"!").is_err());
    assert_eq!(count.0, MAX_REPORT_BYTES);
    assert!(ReportByteCount(usize::MAX).write_all(b"!").is_err());
}
#[test]
fn static_release_missing_saved_main_stale_revision_and_cancellation_fail_closed() {
    pollster::block_on(async {
        let port = Port::new(false).await;
        assert!(
            publish_saved_main(
                &port,
                port.revision(),
                LibraryTarget::Native,
                &[],
                OperationContext::default()
            )
            .await
            .is_err()
        );
        assert_eq!(port.commands.get(), 0);
        let port = Port::new(true).await;
        assert!(
            publish_saved_main(
                &port,
                ProjectRevision::new(port.revision().value() + 1),
                LibraryTarget::Native,
                &[],
                OperationContext::default()
            )
            .await
            .is_err()
        );
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert!(
            publish_saved_main(&port, port.revision(), LibraryTarget::Native, &[], context)
                .await
                .is_err()
        );
        assert_eq!(port.commands.get(), 0);
        assert_eq!(port.author_reads.get(), 0);
    });
}
#[test]
fn release_requires_exact_saved_document_blob_inventory_and_source_revision() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let input = crate::run_input::resolve_main(
            &port,
            port.revision(),
            RunReadPolicy::SavedPublished,
            RunInputLimits::default(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let export = cell_project::export_saved_resource_package(
            &port,
            &[ProjectEntryRef::Asset { id: port.root }],
            port.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert!(verify_export(&input, &export).unwrap().is_empty());
        for mode in 0..5 {
            let mut bad = export.clone();
            match mode {
                0 => bad.versions.clear(),
                1 => bad.versions[0].document = BlobId::for_bytes(b"different saved source"),
                2 => bad.versions[0].blobs.clear(),
                3 => bad.versions.push(bad.versions[0].clone()),
                _ => bad.revision = ProjectRevision::new(bad.revision.value() + 1),
            }
            assert!(verify_export(&input, &bad).is_err(), "mode={mode}");
        }
    });
}

#[test]
#[ignore = "requires actual CELL_TYPED_PARAMETER_TASK_PACKAGE; never synthesizes a guest"]
fn static_type_only_external_archive_checks_all_modules_license_and_payload_without_execution() {
    pollster::block_on(async {
        let path = std::env::var("CELL_TYPED_PARAMETER_TASK_PACKAGE")
            .expect("set the actual frozen .cellfn path; no synthetic fallback");
        let archive = std::fs::read(path).unwrap();
        let validated = cell_blueprint_function_wasm::package::read_zip(&archive).unwrap();
        let port = Port::external_archive(&archive, None).await;
        let before = port.authority.borrow().state().clone();
        for target in [LibraryTarget::Native, LibraryTarget::Web] {
            let release = publish_saved_main(
                &port,
                port.revision(),
                target,
                &[],
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(release.report.external_packages.len(), 1);
            let package = &release.report.external_packages[0];
            assert_eq!(package.package_digest, validated.digest());
            assert_eq!(
                package.archive_digest,
                format!("sha256:{}", BlobId::for_bytes(&archive).hex())
            );
            assert_eq!(package.modules.len(), validated.modules().len());
            assert!(package.license_bytes > 0);
            assert!(package.retained_files.contains(&package.license_path));
            assert_eq!(package.retained_files.len(), validated.files().len());
            assert!(!release.report.creates_execution_approval);
            assert_eq!(release.report.required_versions.len(), 2);
            cell_project::validate_resource_package(&release.cellpack).unwrap();
        }
        // Remove a real retained file: validation must reject the complete
        // archive closure rather than accept its unchanged module summary.
        let files: Vec<_> = validated
            .files()
            .iter()
            .filter(|(p, _)| *p != &validated.manifest().license)
            .map(|(path, bytes)| {
                cell_blueprint_function_wasm::package::PackageFile::new(path.clone(), bytes.clone())
            })
            .collect();
        assert!(cell_blueprint_function_wasm::package::ValidatedPackage::validate(files).is_err());
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

#[test]
#[ignore = "requires actual CELL_TYPED_PARAMETER_TASK_PACKAGE; never synthesizes a guest"]
fn static_release_verifies_real_codec_extra_current_function_package_source() {
    pollster::block_on(async {
        let archive = std::fs::read(
            std::env::var("CELL_TYPED_PARAMETER_TASK_PACKAGE")
                .expect("set the actual frozen .cellfn path; no synthetic fallback"),
        )
        .unwrap();
        let port = Port::external_archive(&archive, Some(false)).await;
        let before = port.authority.borrow().state().clone();
        let input = crate::run_input::resolve_main(
            &port,
            port.revision(),
            RunReadPolicy::SavedPublished,
            RunInputLimits::default(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(input.assets.len(), 2);
        let export = cell_project::export_saved_resource_package(
            &port,
            &[ProjectEntryRef::Asset { id: port.root }],
            port.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        cell_project::validate_resource_package(&export.package.bytes).unwrap();
        assert_eq!(export.versions.len(), 3);
        assert_eq!(
            export
                .versions
                .iter()
                .filter(|v| v.kind == blueprint_editor::function_package_kind())
                .count(),
            2
        );
        for target in [LibraryTarget::Native, LibraryTarget::Web] {
            let release = publish_saved_main(
                &port,
                port.revision(),
                target,
                &[],
                OperationContext::default(),
            )
            .await
            .unwrap();
            assert_eq!(release.report.external_packages.len(), 2);
            assert_eq!(release.report.additional_saved_versions.len(), 1);
            let sources: BTreeSet<_> = release
                .report
                .external_packages
                .iter()
                .map(|p| (p.source.project, p.source.asset, p.source.revision))
                .collect();
            assert_eq!(sources.len(), 2);
            for package in &release.report.external_packages {
                assert!(package.license_bytes > 0);
                assert!(!package.modules.is_empty());
                assert!(package.retained_files.contains(&package.license_path));
            }
        }
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

#[test]
#[ignore = "requires actual CELL_TYPED_PARAMETER_TASK_PACKAGE; never synthesizes a guest"]
fn static_release_rejects_corrupt_extra_archive_after_valid_exact_historical_compile() {
    pollster::block_on(async {
        let archive = std::fs::read(
            std::env::var("CELL_TYPED_PARAMETER_TASK_PACKAGE")
                .expect("set the actual frozen .cellfn path; no synthetic fallback"),
        )
        .unwrap();
        let port = Port::external_archive(&archive, Some(true)).await;
        let before = port.authority.borrow().state().clone();
        let input = Arc::new(
            crate::run_input::resolve_main(
                &port,
                port.revision(),
                RunReadPolicy::SavedPublished,
                RunInputLimits::default(),
                OperationContext::default(),
            )
            .await
            .unwrap(),
        );
        crate::run_compile::prepare_run(input, &[]).unwrap();
        let export = cell_project::export_saved_resource_package(
            &port,
            &[ProjectEntryRef::Asset { id: port.root }],
            port.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        cell_project::validate_resource_package(&export.package.bytes).unwrap();
        assert_eq!(export.versions.len(), 3);
        for target in [LibraryTarget::Native, LibraryTarget::Web] {
            assert!(
                publish_saved_main(
                    &port,
                    port.revision(),
                    target,
                    &[],
                    OperationContext::default(),
                )
                .await
                .is_err()
            );
        }
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

#[test]
fn runtime_publication_uses_saved_scene_dto_and_keeps_dirty_authority_untouched() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let before = port.authority.borrow().state().clone();
        let history = port.authority.borrow().history_state();
        let publication = cell_publish::build::publish_saved_main(
            &port,
            port.revision(),
            cell_publish::build::PublishOptions {
                title: "Published saved scene".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &[],
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_ne!(&publication.cellapp[..8], b"CELLPKB1");
        write_runtime_qa_package("saved-scene", &publication);
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        reader.verify_all(&OperationContext::default()).unwrap();
        let manifest = &reader.index().manifest;
        assert_eq!(manifest.application.entry_resource.asset, port.root);
        assert_eq!(manifest.resources.len(), 1);
        let record = &manifest.resources[0];
        assert_eq!(
            record.domain_codec.id,
            cell_3d::runtime::scene_data::SCENE_RUNTIME_SCHEMA
        );
        let bytes = reader
            .read_chunk(
                &record.runtime_descriptor_chunk,
                &OperationContext::default(),
            )
            .unwrap();
        let scene =
            cell_3d::runtime::scene_data::SceneRuntimeData::decode(&bytes, Default::default())
                .unwrap();
        assert_eq!(scene.name, "Saved static main");
        assert!(scene.behavior.is_none());
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(!text.contains("Unsaved author body excluded"));
        assert!(!text.contains("attachment"));
        assert!(!text.contains("presentation"));
        assert_eq!(publication.report.content_id, manifest.content_id);
        assert!(!publication.report.creates_execution_approval);
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.authority.borrow().history_state(), history);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

#[test]
fn runtime_publication_refuses_unsaved_sources_and_cancelled_reads_without_writes() {
    pollster::block_on(async {
        for saved in [false, true] {
            let port = Port::new(saved).await;
            let context = OperationContext::default();
            if saved {
                context.cancellation.cancel();
            }
            let result = cell_publish::build::publish_saved_main(
                &port,
                port.revision(),
                cell_publish::build::PublishOptions {
                    title: "Candidate".into(),
                    target_profile: "native.raster".into(),
                    target: LibraryTarget::Native,
                    host_specs: &[],
                    contracts: publication_contracts(),
                    validate_ui: &|_| Ok(()),
                    limits: Default::default(),
                },
                context,
            )
            .await;
            assert!(result.is_err());
            assert_eq!(port.commands.get(), 0);
            assert_eq!(port.author_reads.get(), 0);
        }
    });
}

#[test]
fn explicit_dynamic_set_freezes_actual_saved_roots_on_the_same_authority() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let before = port.authority.borrow().state().clone();
        let publication = cell_publish::build::publish_saved_main_with_dynamic(
            &port,
            port.revision(),
            cell_publish::build::PublishOptions {
                title: "Explicit dynamic release".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &[],
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            &[cell_publish::build::DynamicResourceSelection {
                id: "scene_choices".into(),
                assets: vec![port.root],
            }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        write_runtime_qa_package("dynamic-scene", &publication);
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let sets = &reader.index().manifest.dynamic_resource_sets;
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].id, "scene_choices");
        assert_eq!(
            sets[0].resources,
            vec![reader.index().manifest.application.entry_resource.clone()]
        );
        assert_eq!(reader.index().manifest.resources.len(), 1);
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

#[test]
#[ignore = "requires actual CELL_TYPED_PARAMETER_TASK_PACKAGE; never synthesizes a guest"]
fn runtime_publication_retains_actual_cellfn_and_license_without_editor_descriptor() {
    pollster::block_on(async {
        let archive = std::fs::read(
            std::env::var("CELL_TYPED_PARAMETER_TASK_PACKAGE")
                .expect("set frozen real cellfn fixture"),
        )
        .unwrap();
        let actual = cell_blueprint_function_wasm::package::read_zip(&archive).unwrap();
        let port = Port::external_archive(&archive, None).await;
        let before = port.authority.borrow().state().clone();
        let publication = cell_publish::build::publish_saved_main(
            &port,
            port.revision(),
            cell_publish::build::PublishOptions {
                title: "Exact external implementation".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &[],
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        write_runtime_qa_package("external-function", &publication);
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let manifest = &reader.index().manifest;
        let record = manifest
            .resources
            .iter()
            .find(|record| record.kind == "blueprint_function_package")
            .unwrap();
        assert_eq!(record.domain_codec.id, "cell.blueprint_function_package");
        let bytes = reader
            .read_chunk(
                &record.runtime_descriptor_chunk,
                &OperationContext::default(),
            )
            .unwrap();
        assert_eq!(&*bytes, archive.as_slice());
        let independent = cell_blueprint_function_wasm::package::read_zip(&bytes).unwrap();
        assert_eq!(independent.digest(), actual.digest());
        assert_eq!(manifest.license_chunks.len(), 1);
        let license = reader
            .read_chunk(&manifest.license_chunks[0], &OperationContext::default())
            .unwrap();
        assert_eq!(
            &*license,
            actual.files()[&actual.manifest().license].as_ref()
        );
        assert!(!publication.report.creates_execution_approval);
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

#[test]
fn runtime_publication_compiles_a_real_external_call_from_saved_project() {
    pollster::block_on(async {
        let archive = include_bytes!(
            "../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
        );
        let actual = cell_blueprint_function_wasm::package::read_zip(archive).unwrap();
        assert_eq!(actual.library().id, "org.cell.probe");
        let port = Port::external_call(archive).await;
        let before = port.authority.borrow().state().clone();
        let publication = cell_publish::build::publish_saved_main(
            &port,
            port.revision(),
            cell_publish::build::PublishOptions {
                title: "Saved external Task execution".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &blueprint::builtin_operation_specs(),
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        assert!(
            reader
                .index()
                .manifest
                .runtime_contract
                .exact_function_implementations
                .iter()
                .any(|implementation| implementation.function_id == "concat")
        );
        let root = reader
            .index()
            .manifest
            .resources
            .iter()
            .find(|record| record.key.asset == port.root)
            .unwrap();
        let program = reader
            .read_chunk(
                &root.behavior.as_ref().unwrap().program_chunk,
                &OperationContext::default(),
            )
            .unwrap();
        let program =
            blueprint_program_codec::decode_program(&program, Default::default()).unwrap();
        assert_eq!(program.required_library_calls.len(), 1);
        assert!(!program.startup.is_empty());
        assert!(!publication.report.creates_execution_approval);
        write_runtime_qa_package("external-call", &publication);
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

/// Explicit test-agent handoff only; ordinary test runs have no filesystem output.
fn write_runtime_qa_package(name: &str, publication: &cell_publish::build::RuntimePublication) {
    let Some(directory) = std::env::var_os("CELL_PLAYER_QA_OUTPUT") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    assert!(
        directory.is_absolute(),
        "QA output must be an absolute task path"
    );
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join(format!("{name}.cellapp")),
        &publication.cellapp,
    )
    .unwrap();
    std::fs::write(
        directory.join(format!("{name}.report.json")),
        publication.report.json().unwrap(),
    )
    .unwrap();
}

#[test]
fn runtime_publication_rejects_altered_compiled_frozen_bytes_before_delivery() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let frozen = crate::run_input::resolve_main(
            &port,
            port.revision(),
            RunReadPolicy::SavedPublished,
            Default::default(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let mut compiled = cell_publish::compile::prepare_run(
            Arc::new(frozen),
            &[],
            crate::builtin_function_libraries::catalog(),
        )
        .unwrap();
        let root = compiled.frozen.root;
        Arc::make_mut(&mut compiled.frozen)
            .assets
            .get_mut(&root)
            .unwrap()
            .bytes = Arc::new(port.draft.clone());
        let result = cell_publish::build::build_from_compiled(
            &compiled,
            &port,
            cell_publish::build::PublishOptions {
                title: "Corrupt candidate".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &[],
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            OperationContext::default(),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(port.commands.get(), 0);
        assert_eq!(port.author_reads.get(), 0);
    });
}

impl Port {
    /// Reuses the existing formal author graph, then installs its documents as
    /// real immutable saved revisions in a fresh Project authority.
    async fn shared_ui_release() -> (
        Self,
        blueprint_editor::VariableId,
        AssetId,
        AssetId,
        AssetId,
    ) {
        use ui_editor::layout_document::{IntoStoredSlot, UiLayoutNode};
        let (source, variable, _) =
            crate::application_runtime_host::tests::shared_children_fixture_with_output(true);
        let mut ids = SequenceIdGenerator::new(92_615_000);
        let project = source.frozen.project;
        let principal = PrincipalContext::new(ids.generate());
        let root = source.frozen.root.asset;
        let adapter = ui_editor::UiProjectAdapter::new();
        let mut parent = adapter
            .decode_layout(&source.frozen.assets[&source.frozen.root].bytes)
            .unwrap();
        let children = parent.nodes[&parent.root]
            .children
            .iter()
            .map(|link| link.child)
            .collect::<Vec<_>>();
        assert_eq!(children.len(), 2);
        let child_a = parent.nodes[&children[0]]
            .resource_instance
            .as_ref()
            .unwrap()
            .resource
            .asset;
        let child_b = parent.nodes[&children[1]]
            .resource_instance
            .as_ref()
            .unwrap()
            .resource
            .asset;
        let mut third = parent.nodes[&children[1]].clone();
        third.id = ids.generate();
        third.name = format!("Shared child third {}", third.id);
        third.resource_instance.as_mut().unwrap().instance = ids.generate();
        third.resource_instance.as_mut().unwrap().properties.clear();
        for (index, value) in [(0, 5.), (1, 11.)] {
            let mount = parent
                .nodes
                .get_mut(&children[index])
                .unwrap()
                .resource_instance
                .as_mut()
                .unwrap();
            mount.resource.asset = child_a;
            for property in mount.properties.values_mut() {
                property.signature.qualified.owner_asset = child_a.into_raw();
                property.value = blueprint_editor::AuthorValue::Number(value);
            }
        }
        parent
            .add_node(
                parent.root,
                2,
                third,
                eui::LinearSlot {
                    grow: 1.,
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                }
                .into_stored(),
                &eui::WidgetFactoryRegistry::default(),
                Default::default(),
            )
            .unwrap();
        let root_bytes = adapter.encode_layout(&parent).unwrap();
        let library = source
            .frozen
            .assets
            .values()
            .find(|asset| asset.kind == blueprint_editor::library_document::library_asset_kind())
            .unwrap()
            .key
            .asset;
        let storage = MemoryStorage::default();
        let mut catalog = ResourceCatalog::new(project, "Shared published UI");
        for capability in ["project.view", "asset.view", "project.checkpoint"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        for asset in source.frozen.assets.values() {
            let mut bytes = if asset.key.asset == root {
                root_bytes.clone()
            } else {
                asset.bytes.as_ref().clone()
            };
            if asset.kind == AssetKind::Custom("ui".into()) && asset.key.asset != root {
                let mut ui = adapter.decode_layout(&bytes).unwrap();
                let mut label = UiLayoutNode::new("Label");
                label.id = ids.generate();
                label.text = if asset.key.asset == child_a {
                    "Shared UI A - constructor 5 / 11".into()
                } else {
                    "Shared UI B - default".into()
                };
                ui.add_node(
                    ui.root,
                    0,
                    label,
                    eui::LinearSlot::default().into_stored(),
                    &eui::WidgetFactoryRegistry::default(),
                    Default::default(),
                )
                .unwrap();
                bytes = adapter.encode_layout(&ui).unwrap();
            }
            let revision: AssetRevisionId = ids.generate();
            let hash = object(&storage, &bytes);
            catalog.assets.insert(asset.key.asset, serde_json::from_value(serde_json::json!({
                "id":asset.key.asset,"kind":asset.kind,"path":asset.path,"display_name":"Saved UI source","tags":[],
                "current_revision":revision,"created_at":"2026-10-18T00:00:00Z","updated_at":"2026-10-18T00:00:00Z"
            })).unwrap());
            catalog.revisions.insert(revision, serde_json::from_value(serde_json::json!({
                "id":revision,"asset_id":asset.key.asset,"parent":null,"author":principal.principal(),
                "created_at":"2026-10-18T00:00:00Z","message":"Saved shared UI baseline",
                "blobs":[{"role":"content","blob":hash,"len":bytes.len()}]
            })).unwrap());
            storage
                .write_atomic(
                    &path(&format!("Content/{}", asset.path.as_str())),
                    &bytes,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        let mut authority = Authority::create(
            storage,
            ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), root)])).unwrap(),
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        authority
            .register_domain_adapter(Arc::new(adapter))
            .unwrap();
        authority
            .register_domain_adapter(Arc::new(
                blueprint_editor::BlueprintLibraryProjectAdapter::new(),
            ))
            .unwrap();
        authority
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Custom("ui".into())],
            })
            .unwrap();
        (
            Self {
                authority: TestSessionCell::new(authority),
                principal,
                manifest: ProjectManifest::new(project, "Shared published UI"),
                author_reads: Cell::new(0),
                commands: Cell::new(0),
                mutate_during_saved_blob: Cell::new(false),
                root,
                saved: root_bytes,
                draft: vec![],
            },
            variable,
            child_a,
            child_b,
            library,
        )
    }
}

#[test]
fn runtime_publication_keeps_shared_library_code_and_three_distinct_ui_mount_initializers() {
    pollster::block_on(async {
        let (port, variable, child_a, child_b, library) = Port::shared_ui_release().await;
        let before = port.authority.borrow().state().clone();
        let registry = eui::WidgetFactoryRegistry::default();
        let validate_ui = |data: &cell_ui::runtime::UiRuntimeData<cell_release::ResourceKey>| {
            cell_ui_eui::lowering::validate_public_slots(
                &data.nodes,
                &data.public_slots,
                &registry,
            )
            .map_err(|error| error.to_string())?;
            cell_ui_eui::lowering::UiTree {
                root: data.root,
                nodes: &data.nodes,
                title: "",
                stylesheet: &data.stylesheet,
            }
            .validate(&registry, Default::default())
            .map_err(|error| error.to_string())
        };
        let specs = blueprint::builtin_operation_specs();
        let frozen = crate::run_input::resolve_main(
            &port,
            port.revision(),
            RunReadPolicy::SavedPublished,
            Default::default(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let original_parent = ui_editor::UiProjectAdapter::new()
            .decode_layout(&frozen.assets[&frozen.root].bytes)
            .unwrap();
        let target = *frozen.floating.get(&child_a).unwrap();
        let compiled = cell_publish::compile::prepare_run(
            Arc::new(frozen),
            &specs,
            crate::builtin_function_libraries::catalog(),
        )
        .unwrap();
        let mut wrong_pin = original_parent
            .nodes
            .values()
            .filter_map(|node| node.resource_instance.as_ref())
            .find(|mount| mount.resource.asset == child_a)
            .unwrap()
            .properties
            .clone();
        let mut wrong_ids = SequenceIdGenerator::new(92_619_000);
        for property in wrong_pin.values_mut() {
            property
                .signature
                .declaration_source
                .as_mut()
                .unwrap()
                .pinned_revision = Some(wrong_ids.generate::<AssetRevisionId>().into_raw());
        }
        assert!(
            cell_publish::compile::constructor_overrides(&compiled, target, &wrong_pin).is_err(),
            "explicit stale pins cannot normalize to current"
        );
        let publication = cell_publish::build::publish_saved_main(
            &port,
            port.revision(),
            cell_publish::build::PublishOptions {
                title: "Shared UI constructor release".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &specs,
                contracts: publication_contracts(),
                validate_ui: &validate_ui,
                limits: Default::default(),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        write_runtime_qa_package("shared-ui-constructors", &publication);
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let manifest = &reader.index().manifest;
        let parent = manifest
            .resources
            .iter()
            .find(|record| record.key.asset == port.root)
            .unwrap();
        assert_eq!(parent.constructor_bindings.len(), 3);
        let mut initializers = vec![];
        for binding in &parent.constructor_bindings {
            let target = manifest
                .resources
                .iter()
                .find(|record| record.key == binding.target)
                .unwrap();
            let behavior = target.behavior.as_ref().unwrap();
            let bytes = reader
                .read_chunk(&behavior.program_chunk, &OperationContext::default())
                .unwrap();
            let program =
                blueprint_program_codec::decode_program(&bytes, Default::default()).unwrap();
            assert_eq!(program.owner.resource, library.into_raw());
            assert_ne!(program.owner.resource, target.key.asset.into_raw());
            let bytes = reader
                .read_chunk(&binding.binding_plan_chunk, &OperationContext::default())
                .unwrap();
            let plan =
                blueprint_program_codec::decode_binding_plan(&bytes, &program, Default::default())
                    .unwrap();
            if let Some(blueprint::Value::Float(value)) =
                plan.initial_values.get(&variable).cloned()
            {
                initializers.push(value);
            }
        }
        initializers.sort_by(f64::total_cmp);
        assert_eq!(initializers, vec![5., 11.]);
        let a = manifest
            .resources
            .iter()
            .find(|record| record.key.asset == child_a)
            .unwrap();
        let b = manifest
            .resources
            .iter()
            .find(|record| record.key.asset == child_b)
            .unwrap();
        let ap = blueprint_program_codec::decode_program(
            &reader
                .read_chunk(
                    &a.behavior.as_ref().unwrap().program_chunk,
                    &OperationContext::default(),
                )
                .unwrap(),
            Default::default(),
        )
        .unwrap();
        let bp = blueprint_program_codec::decode_program(
            &reader
                .read_chunk(
                    &b.behavior.as_ref().unwrap().program_chunk,
                    &OperationContext::default(),
                )
                .unwrap(),
            Default::default(),
        )
        .unwrap();
        assert_eq!(ap.owner, bp.owner);
        assert_ne!(a.key, b.key);
        assert_eq!(
            a.behavior.as_ref().unwrap().program_chunk,
            b.behavior.as_ref().unwrap().program_chunk,
            "shared code is stored once"
        );
        assert_ne!(
            a.behavior.as_ref().unwrap().binding_plan_chunk,
            b.behavior.as_ref().unwrap().binding_plan_chunk
        );
        let raw = reader
            .read_chunk(
                &parent.runtime_descriptor_chunk,
                &OperationContext::default(),
            )
            .unwrap();
        let ui: cell_ui::runtime::UiRuntimeData<cell_release::ResourceKey> =
            cell_ui::runtime_codec::decode_runtime(&raw, Default::default()).unwrap();
        assert!(
            ui.nodes
                .values()
                .filter_map(|node| node.resource_instance.as_ref())
                .all(|mount| mount.properties.is_empty())
        );
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.commands.get(), 0);
        assert_eq!(port.author_reads.get(), 0);
    });
}

impl Port {
    async fn large_raw_source(size: usize) -> (Self, AssetId) {
        let base = Port::new(true).await;
        let mut ids = SequenceIdGenerator::new(92_710_000);
        // The parent folder enters the fixture through the same formal author
        // command as the GUI. Never weaken the Project folder invariant.
        let mut policies = base.authority.borrow().state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(base.principal.principal()),
                "project.resource.create".parse().unwrap(),
                db::project_scope(&base.authority.borrow().state().catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
        {
            let mut authority = base.authority.checkout();
            authority
                .replace_policies_from_trusted_host(policies)
                .await
                .unwrap();
            let request = ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: authority.revision(),
                principal: base.principal.clone(),
                label: "Create source fixture Data folder".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: base.manifest.project_id,
                    },
                    name: "Data".into(),
                },
            };
            let result = authority.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                result.diagnostics
            );
        }
        let mut state = base.authority.borrow().state().clone();
        let principal = base.principal.clone();
        let manifest = base.manifest.clone();
        let root = base.root;
        let saved = base.saved.clone();
        let draft = base.draft.clone();
        let root_path = state.catalog.assets[&root].path.clone();
        drop(base);
        let asset: AssetId = ids.generate();
        let revision: AssetRevisionId = ids.generate();
        let mut bytes = vec![7u8; size];
        if size > 17 * 1024 * 1024 {
            bytes[17 * 1024 * 1024] = 19;
        }
        if size > 39 * 1024 * 1024 {
            bytes[39 * 1024 * 1024] = 23;
        }
        let storage = MemoryStorage::default();
        object(&storage, &saved);
        storage
            .write_atomic(
                &path(&format!("Content/{}", root_path.as_str())),
                &saved,
                &OperationContext::default(),
            )
            .unwrap();
        let hash = object(&storage, &bytes);
        storage
            .write_atomic(
                &path("Content/Data/Large.bin"),
                &bytes,
                &OperationContext::default(),
            )
            .unwrap();
        state.catalog.assets.insert(
            asset,
            serde_json::from_value(
                serde_json::json!({"id":asset,"kind":"binary","path":"Data/Large.bin",
            "display_name":"Large frozen raw source","tags":[],"current_revision":revision,
            "created_at":"2026-10-18T00:00:00Z","updated_at":"2026-10-18T00:00:00Z"}),
            )
            .unwrap(),
        );
        state.catalog.revisions.insert(revision,serde_json::from_value(serde_json::json!({"id":revision,"asset_id":asset,"parent":null,
            "author":principal.principal(),"created_at":"2026-10-18T00:00:00Z","message":"Bounded large raw source",
            "blobs":[{"role":"content","blob":hash,"len":bytes.len()}]})).unwrap());
        let mut authority = Authority::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        authority
            .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
            .unwrap();
        authority
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Scene],
            })
            .unwrap();
        (
            Self {
                authority: TestSessionCell::new(authority),
                principal,
                manifest,
                author_reads: Cell::new(0),
                commands: Cell::new(0),
                mutate_during_saved_blob: Cell::new(false),
                root,
                saved,
                draft,
            },
            asset,
        )
    }
}

#[test]
fn runtime_publication_chunks_a_real_40_mib_source_without_enlarging_container_limits() {
    pollster::block_on(async {
        let (port, asset) = Port::large_raw_source(40 * 1024 * 1024).await;
        let before = port.authority.borrow().state().clone();
        for limits in [
            crate::run_input::RunInputLimits {
                total_bytes: 32 * 1024 * 1024,
                ..Default::default()
            },
            crate::run_input::RunInputLimits {
                opaque_bytes: 16 * 1024 * 1024,
                ..Default::default()
            },
        ] {
            let error = crate::run_input::resolve_asset(
                &port,
                asset,
                port.revision(),
                RunReadPolicy::SavedPublished,
                limits,
                OperationContext::default(),
            )
            .await
            .unwrap_err();
            assert_eq!(error.code(), ProjectSessionErrorCode::BudgetExceeded);
        }
        let publication = cell_publish::build::publish_saved_main_with_dynamic(
            &port,
            port.revision(),
            cell_publish::build::PublishOptions {
                title: "Large raw runtime source".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &[],
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            &[cell_publish::build::DynamicResourceSelection {
                id: "raw_sources".into(),
                assets: vec![asset],
            }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        write_runtime_qa_package("large-raw-source", &publication);
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let record = reader
            .index()
            .manifest
            .resources
            .iter()
            .find(|record| record.key.asset == asset)
            .unwrap();
        assert_eq!(
            record.domain_codec.id,
            cell_resources::runtime_source::RAW_RUNTIME_SOURCE_SCHEMA_ID
        );
        let descriptor = reader
            .read_chunk(
                &record.runtime_descriptor_chunk,
                &OperationContext::default(),
            )
            .unwrap();
        let source = cell_resources::runtime_source::RawRuntimeSource::decode(
            &descriptor,
            Default::default(),
        )
        .unwrap();
        assert_eq!(source.total_length, 40 * 1024 * 1024);
        assert_eq!(source.parts.len(), 3);
        let payloads = &record.variants[0].payload_chunks;
        assert_eq!(payloads.len(), 3);
        let chunks = payloads
            .iter()
            .map(|id| reader.read_chunk(id, &OperationContext::default()).unwrap())
            .collect::<Vec<_>>();
        assert!(chunks.iter().all(|chunk| chunk.len() <= 16 * 1024 * 1024));
        let slices = chunks
            .iter()
            .map(|chunk| chunk.as_ref())
            .collect::<Vec<_>>();
        let assembled = source
            .assemble_parts(&slices, Default::default(), &OperationContext::default())
            .unwrap();
        assert_eq!(assembled.len(), 40 * 1024 * 1024);
        assert_eq!(assembled[17 * 1024 * 1024], 19);
        assert_eq!(assembled[39 * 1024 * 1024], 23);
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.author_reads.get(), 0);
        assert_eq!(port.commands.get(), 0);
    });
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn runtime_publication_ignores_accepted_entrypoint_paths_creation_and_deletion_until_save() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let original = crate::run_input::resolve_main(
            &port,
            port.revision(),
            RunReadPolicy::SavedPublished,
            Default::default(),
            Default::default(),
        )
        .await
        .unwrap();
        let project = port.manifest.project_id;
        port.accept_metadata(ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: port.root },
            name: "Unsaved.scene".into(),
        })
        .await;
        port.accept_metadata(ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project { id: project },
            name: "Unsaved".into(),
        })
        .await;
        port.accept_metadata(ProjectCommand::MoveEntries {
            targets: vec![ProjectEntryRef::Asset { id: port.root }],
            destination: ProjectEntryRef::Folder {
                path: db::AssetPath::new("Unsaved").unwrap(),
            },
        })
        .await;
        port.accept_metadata(ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: None,
        })
        .await;
        port.accept_metadata(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Folder {
                path: db::AssetPath::new("Unsaved").unwrap(),
            },
            name: "Created.scene".into(),
            kind: AssetKind::Scene,
        })
        .await;
        port.accept_metadata(ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset { id: port.root }],
        })
        .await;
        let before = port.authority.borrow().state().clone();
        let history = port.authority.borrow().history_state();
        let cursor = port.authority.borrow().edit_cursor();
        let frozen = crate::run_input::resolve_main(
            &port,
            port.revision(),
            RunReadPolicy::SavedPublished,
            Default::default(),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(frozen.root, original.root);
        assert_eq!(frozen.assets, original.assets);
        assert_eq!(frozen.fingerprint, original.fingerprint);
        let publication = cell_publish::build::publish_saved_main(
            &port,
            port.revision(),
            cell_publish::build::PublishOptions {
                title: "Saved metadata only".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &[],
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        let reader = cell_release::ReleaseReader::open(
            cell_release::SliceSource(&publication.cellapp),
            0,
            publication.cellapp.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        assert_eq!(
            reader.index().manifest.application.entry_resource.asset,
            port.root
        );
        assert_eq!(reader.index().manifest.resources.len(), 1);
        assert_eq!(port.authority.borrow().state(), &before);
        assert_eq!(port.authority.borrow().history_state(), history);
        assert_eq!(port.authority.borrow().edit_cursor(), cursor);
        assert!(
            crate::run_input::resolve_main(
                &port,
                port.revision(),
                RunReadPolicy::ConfirmedAuthor,
                Default::default(),
                Default::default()
            )
            .await
            .is_err()
        );
    });
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn runtime_publication_rejects_an_accepted_metadata_change_during_saved_blob_read() {
    pollster::block_on(async {
        let port = Port::new(true).await;
        let before_revision = port.revision();
        let before_cursor = port.authority.borrow().edit_cursor();
        port.mutate_during_saved_blob.set(true);
        let result = cell_publish::build::publish_saved_main(
            &port,
            before_revision,
            cell_publish::build::PublishOptions {
                title: "Concurrent metadata".into(),
                target_profile: "native.raster".into(),
                target: LibraryTarget::Native,
                host_specs: &[],
                contracts: publication_contracts(),
                validate_ui: &|_| Ok(()),
                limits: Default::default(),
            },
            OperationContext::default(),
        )
        .await;
        assert!(matches!(result, Err(error) if error.contains("作者游标")));
        assert_eq!(port.revision(), before_revision);
        assert_ne!(port.authority.borrow().edit_cursor(), before_cursor);
        assert!(
            port.authority.borrow().state().catalog.assets[&port.root]
                .path
                .as_str()
                .ends_with("Concurrent.scene")
        );
    });
}
