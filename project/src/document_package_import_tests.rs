//! Test the real schema, package closure, command plan and native v3 publication.
use super::super::tests::fixture;
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};

struct Link;

impl ProjectDomainAdapter for Link {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.link".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Document
    }
    fn create_document(&self, _: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        unreachable!()
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!()
    }
    fn validate_document(&self, bytes: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        self.referenced_assets(bytes).map(|_| ())
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> std::result::Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        serde_json::from_slice(bytes)
            .map_err(|e| ProjectCommandError::new(ProjectErrorCode::InvalidRequest, e.to_string()))
    }
    fn prepare_package_document_with_sources(
        &self,
        _: AssetId,
        bytes: &[u8],
        _: &ImportDocumentContext<'_>,
        mapping: &ProjectDocumentIdentityMap,
        sources: &ProjectDomainDescriptors,
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        let mut refs = self.referenced_assets(bytes)?;
        for r in &mut refs {
            assert!(sources.get(r.asset, r.pinned_revision).is_some());
            let mapped = mapping.remap(ImportAssetIdentity {
                asset: r.asset,
                revision: r.pinned_revision,
            })?;
            r.asset = mapped.asset;
            r.pinned_revision = mapped.revision;
        }
        Ok(serde_json::to_vec(&refs).unwrap())
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> std::result::Result<ProjectDomainRelationCheck, ProjectCommandError> {
        for r in self.referenced_assets(bytes)? {
            let target = sources
                .get(r.asset, r.pinned_revision)
                .expect("mapped target");
            if target.bytes.as_ref() != b"portable resource bytes" {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "wrong link target",
                ));
            }
        }
        Ok(ProjectDomainRelationCheck::Complete)
    }
}

fn linked() -> (Package, BTreeMap<BlobId, Vec<u8>>) {
    let (mut package, objects) = fixture();
    let raw = package.assets[0].source;
    let references = vec![ProjectDomainAssetReference {
        asset: raw.asset,
        pinned_revision: raw.revision,
        expected_kind: Some(AssetKind::Binary),
    }];
    let document = serde_json::to_vec(&references).unwrap();
    let revision = SystemIdGenerator.generate();
    package.assets.insert(
        0,
        PackageAsset {
            source: ImportAssetIdentity {
                asset: SystemIdGenerator.generate(),
                revision: Some(revision),
            },
            kind: AssetKind::Document,
            path: AssetPath::new("Nested/Ref.test").unwrap(),
            display_name: "Link".into(),
            tags: BTreeSet::new(),
            document: document.clone(),
            raw_content: None,
            references: references.clone(),
            blobs: vec![],
            saved_images: vec![PackageSavedImage {
                revision,
                hash: BlobId::for_bytes(&document),
                document,
                references,
                blobs: vec![],
            }],
        },
    );
    (package, objects)
}

#[test]
fn v3_cellpack_rejects_inexact_history_hidden_dependencies_and_invalid_relations() {
    for case in [
        "history",
        "changed",
        "omitted",
        "wrong_kind",
        "relations",
        "unknown",
        "corrupt",
    ] {
        let (mut package, mut objects) = linked();
        let mut domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(Link)];
        let link = &mut package.assets[0];
        match case {
            "history" => link.saved_images.push(PackageSavedImage {
                revision: SystemIdGenerator.generate(),
                hash: BlobId::for_bytes(&link.document),
                document: link.document.clone(),
                references: link.references.clone(),
                blobs: vec![],
            }),
            "changed" => link.document = b"[]".to_vec(),
            "omitted" => {
                link.references.clear();
                link.saved_images[0].references.clear();
            }
            "wrong_kind" => link.references[0].expected_kind = Some(AssetKind::Scene),
            "relations" => {
                let raw = &mut package.assets[1];
                let data = b"wrong link target".to_vec();
                let id = BlobId::for_bytes(&data);
                raw.raw_content = Some(id);
                raw.saved_images[0].hash = id;
                raw.saved_images[0].document = data.clone();
                package.objects = vec![PackageObject {
                    id,
                    len: data.len() as u64,
                }];
                objects = BTreeMap::from([(id, data)]);
            }
            "unknown" => domains.clear(),
            "corrupt" => objects.values_mut().next().unwrap()[0] ^= 1,
            _ => unreachable!(),
        }
        let bytes = encode(&package, &objects).unwrap();
        if case != "corrupt" {
            validate_resource_package(&bytes).unwrap();
        }
        let error = resolve(
            &bytes,
            SystemIdGenerator.generate(),
            SystemIdGenerator.generate(),
            "Imported Package",
            &domains,
            &OperationContext::default(),
        )
        .err()
        .expect(case);
        if matches!(case, "history" | "changed" | "unknown") {
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::Unsupported,
                "{case}: {error}"
            );
        } else {
            assert_eq!(
                error.code(),
                ProjectSessionErrorCode::InvalidRequest,
                "{case}: {error}"
            );
        }
    }
}

#[test]
fn v3_cellpack_exact_pin_one_command_reopen_and_conflict() {
    pollster::block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(dir.path().join("Import.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(dir.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Link)])
            .unwrap();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    locator: Some(locator.clone()),
                    name: "Import".into(),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![],
                },
            )
            .await
            .unwrap();
        let (package, objects) = linked();
        let bytes = encode(&package, &objects).unwrap();
        let project = session.manifest().project_id;
        let destination = ProjectEntryRef::Project { id: project };
        let before = session.state().unwrap();
        let at = session.current_revision().unwrap();
        let prepare = |rev| {
            session.prepare_portable_package_import(
                &bytes,
                destination.clone(),
                rev,
                SystemIdGenerator.generate(),
                OperationContext::default(),
            )
        };
        let plan = prepare(at).await.unwrap();
        let stale = prepare(at).await.unwrap();
        let ticket = plan.document_project_result_ticket().unwrap();
        let imported = &plan.preview().imported_assets;
        assert_eq!(imported.len(), 2);
        let mapped = |n: usize| {
            let source = package.assets[n].source;
            let id = imported[&CandidateAssetKey::new(source.asset.to_string()).unwrap()];
            assert_ne!(id.asset, source.asset);
            assert_ne!(id.revision, source.revision);
            id
        };
        let owner = mapped(0);
        let target = mapped(1);
        assert_eq!(session.state().unwrap(), before);
        let result = session.apply_prepared_project_command(plan).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.revision.value(), at.value() + 1);
        assert_eq!(
            session
                .apply_prepared_project_command(stale)
                .await
                .err()
                .unwrap()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert_eq!(
            prepare(at).await.err().unwrap().code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        let next = prepare(result.revision).await.unwrap();
        assert!(next.preview().changes.iter().any(|change| matches!(change, ProjectChange::EntryCreated {entry}
            if entry.relative_path.as_ref().unwrap().as_str() == "Imported Package (2)/Nested/Ref.test")));
        drop(next);
        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert!(matches!(
            reopened.query_command_result(ticket).await.unwrap(),
            ProjectDocumentCommandOutcome::Synced { .. }
        ));
        assert_eq!(
            reopened
                .list_project_documents(ProjectDocumentSource::Saved, None, 128)
                .await
                .unwrap()
                .assets
                .len(),
            2
        );
        let doc = reopened
            .read_execution_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: owner.asset,
                    expected_project_revision: result.revision,
                    max_bytes: 4096,
                },
                owner.revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
        let refs = Link.referenced_assets(&doc.document.bytes).unwrap();
        assert_eq!(refs[0].asset, target.asset);
        assert_eq!(refs[0].pinned_revision, target.revision);
        assert!(
            reopened
                .prepare_portable_package_import(
                    &bytes,
                    destination,
                    result.revision,
                    SystemIdGenerator.generate(),
                    OperationContext::default()
                )
                .await
                .is_err()
        );
    })
}
