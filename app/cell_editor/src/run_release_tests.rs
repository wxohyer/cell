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
            root,
            saved: bytes,
            draft,
        }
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
