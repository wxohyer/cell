#![cfg(not(target_arch = "wasm32"))]

use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, AssetRevisionId, BlobId};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Document {
    owner: AssetId,
    text: String,
    references: Vec<ImportAssetIdentity>,
}
fn decode(bytes: &[u8]) -> Document {
    serde_json::from_slice(bytes).unwrap()
}
struct Adapter;
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.copy_identity".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        unreachable!()
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!()
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        serde_json::from_slice::<Document>(bytes)
            .map(|_| ())
            .map_err(|e| ProjectCommandError::new(ProjectErrorCode::InvalidRequest, e.to_string()))
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(decode(bytes)
            .references
            .iter()
            .map(|r| ProjectDomainAssetReference {
                asset: r.asset,
                pinned_revision: r.revision,
                expected_kind: Some(AssetKind::Binary),
            })
            .collect())
    }
    fn query_source_requirements(
        &self,
        _: AssetId,
        bytes: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let references = self.referenced_assets(bytes)?;
        let pinned: Vec<_> = references
            .iter()
            .filter(|r| {
                r.pinned_revision.is_some() && sources.get(r.asset, r.pinned_revision).is_none()
            })
            .cloned()
            .collect();
        if !pinned.is_empty() {
            return Ok(ProjectDomainRelationCheck::Require(pinned));
        }
        let author: Vec<_> = references
            .into_iter()
            .filter(|r| r.pinned_revision.is_none() && sources.get_author(r.asset).is_none())
            .collect();
        if !author.is_empty() {
            return Ok(ProjectDomainRelationCheck::RequireAuthor(author));
        }
        Ok(ProjectDomainRelationCheck::Complete)
    }
    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
        sources: &ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        for reference in self.referenced_assets(bytes)? {
            if let Some(pin) = reference.pinned_revision {
                let proof = sources
                    .get(reference.asset, Some(pin))
                    .expect("authorized exact source");
                assert_eq!(proof.hash, BlobId::for_bytes(&proof.bytes));
            } else {
                let proof = sources
                    .get_author(reference.asset)
                    .expect("authorized author source");
                assert_eq!(Some(proof.project), sources.project());
                assert_eq!(proof.hash, BlobId::for_bytes(&proof.bytes));
            }
        }
        self.duplicate_document_with_identities(source, destination, bytes, identities)
    }
    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut doc = decode(bytes);
        assert_eq!(doc.owner, source);
        assert_eq!(identities.assets[&source], destination);
        doc.owner = destination;
        doc.references = doc
            .references
            .into_iter()
            .map(|r| identities.remap(r))
            .collect::<Result<_, _>>()?;
        Ok(serde_json::to_vec(&doc).unwrap())
    }
}
struct LegacyAdapter;
impl ProjectDomainAdapter for LegacyAdapter {
    fn prepare_package_document(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        assets: &BTreeMap<AssetId, ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut doc = decode(bytes);
        doc.owner = context.identity.asset;
        for reference in &mut doc.references {
            if let Some(identity) = assets.get(&reference.asset) {
                reference.asset = identity.asset;
                if reference.revision.is_some() {
                    reference.revision = identity.revision;
                }
            }
        }
        Ok(serde_json::to_vec(&doc).unwrap())
    }
    fn domain(&self) -> cell_semantics::SemanticName {
        Adapter.domain()
    }
    fn supports(&self, k: &AssetKind) -> bool {
        Adapter.supports(k)
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        unreachable!()
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        unreachable!()
    }
    fn validate_document(&self, b: &[u8]) -> Result<(), ProjectCommandError> {
        Adapter.validate_document(b)
    }
    fn referenced_assets(
        &self,
        b: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Adapter.referenced_assets(b)
    }
    fn duplicate_document(
        &self,
        _: AssetId,
        _: AssetId,
        b: &[u8],
        _: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b.to_vec())
    }
}
type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    assets: [AssetId; 3],
    revisions: [AssetRevisionId; 5],
}
fn object_path(blob: BlobId) -> VirtualPath {
    let h = blob.hex();
    VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/objects/{}/{}", &h[..2], h),
    )
    .unwrap()
}
impl Fixture {
    async fn new(legacy: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(3_100_000);
        let principal = PrincipalContext::new(ids.generate());
        let assets = [ids.generate(), ids.generate(), ids.generate()];
        let revisions = [
            ids.generate(),
            ids.generate(),
            ids.generate(),
            ids.generate(),
            ids.generate(),
        ];
        let [a, b, c] = assets;
        let [ar, b1, b2, b3, cr] = revisions;
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Copy exact identities");
        for capability in [
            "asset.view",
            "project.resource.duplicate",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.history.undo",
            "project.history.redo",
            "project.domain.commit",
        ] {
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
        let storage = MemoryStorage::default();
        let now = chrono::Utc::now();
        for (asset, current, name) in [(a, ar, "a.bin"), (b, b3, "b.bin"), (c, cr, "c.bin")] {
            catalog.assets.insert(
                asset,
                db::AssetRecord {
                    id: asset,
                    path: db::AssetPath::new(name).unwrap(),
                    kind: AssetKind::Binary,
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: Some(current),
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        for (asset, revision, text, references) in [
            (
                a,
                ar,
                "saved-a",
                vec![ImportAssetIdentity {
                    asset: b,
                    revision: Some(b1),
                }],
            ),
            (
                b,
                b1,
                "oldest-b",
                vec![ImportAssetIdentity {
                    asset: a,
                    revision: Some(ar),
                }],
            ),
            (b, b2, "middle-b", vec![]),
            (b, b3, "latest-b", vec![]),
            (c, cr, "external-c", vec![]),
        ] {
            let bytes = serde_json::to_vec(&Document {
                owner: asset,
                text: text.into(),
                references,
            })
            .unwrap();
            let blob = BlobId::for_bytes(&bytes);
            storage
                .write_atomic(&object_path(blob), &bytes, &OperationContext::default())
                .unwrap();
            catalog.revisions.insert(
                revision,
                db::AssetRevision {
                    id: revision,
                    asset_id: asset,
                    parent: None,
                    author: principal.principal(),
                    created_at: now,
                    message: "fixture".into(),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob,
                        len: bytes.len() as u64,
                    }],
                },
            );
            if catalog.assets[&asset].current_revision == Some(revision) {
                storage
                    .write_atomic(
                        &VirtualPath::new(
                            StorageScheme::Project,
                            format!("Content/{}", catalog.assets[&asset].path.as_str()),
                        )
                        .unwrap(),
                        &bytes,
                        &OperationContext::default(),
                    )
                    .unwrap();
            }
        }
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            a,
            ProjectWorkingCopy {
                domain: "test.copy_identity".into(),
                revision: 7,
                dirty: true,
                bytes: serde_json::to_vec(&Document {
                    owner: a,
                    text: "dirty-a".into(),
                    references: vec![
                        ImportAssetIdentity {
                            asset: b,
                            revision: Some(b2),
                        },
                        ImportAssetIdentity {
                            asset: c,
                            revision: Some(cr),
                        },
                    ],
                })
                .unwrap()
                .into(),
            },
        );
        let mut session = Session::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(3_200_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(if legacy {
                Arc::new(LegacyAdapter)
            } else {
                Arc::new(Adapter)
            })
            .unwrap();
        Self {
            session,
            principal,
            ids,
            assets,
            revisions,
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "copy regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn copy_request(&mut self) -> ProjectCommandRequest {
        self.request(ProjectCommand::DuplicateAssets {
            assets: self.assets[..2].to_vec(),
            destination: ProjectEntryRef::Project {
                id: self.session.state().catalog.project_id,
            },
        })
    }
    fn image(&self, revision: AssetRevisionId) -> Document {
        let blob = &self.session.state().catalog.revisions[&revision].blobs[0];
        decode(
            &self
                .session
                .storage()
                .read(&object_path(blob.blob), &OperationContext::default())
                .unwrap(),
        )
    }
}
#[test]
fn copy_saved_dirty_and_historical_pins_share_complete_map_through_undo_and_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let before = f.session.state().clone();
        let request = f.copy_request();
        let names = NamespacedIdGenerator::new(*request.command_id.as_raw());
        let [a, b, c] = f.assets;
        let [ar, b1, b2, b3, cr] = f.revisions;
        let ca: AssetId = names.derive(format!("copy/asset/{a}"));
        let cb: AssetId = names.derive(format!("copy/asset/{b}"));
        let revision =
            |asset, rev| names.derive::<AssetRevisionId>(format!("copy/revision/{asset}/{rev}"));
        let plan = f.session.prepare_command(&request).await.unwrap();
        assert_eq!(f.session.state(), &before);
        let result = f.session.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let saved = f.image(revision(a, ar));
        let dirty = decode(&f.session.state().working_copies[&ca].bytes);
        assert_eq!(saved.owner, ca);
        assert_eq!(dirty.owner, ca);
        assert_eq!(
            saved.references,
            vec![ImportAssetIdentity {
                asset: cb,
                revision: Some(revision(b, b1))
            }]
        );
        assert_eq!(
            dirty.references,
            vec![
                ImportAssetIdentity {
                    asset: cb,
                    revision: Some(revision(b, b2))
                },
                ImportAssetIdentity {
                    asset: c,
                    revision: Some(cr)
                }
            ]
        );
        assert_eq!(
            f.image(revision(b, b1)).references,
            vec![ImportAssetIdentity {
                asset: ca,
                revision: Some(revision(a, ar))
            }]
        );
        assert_eq!(f.image(revision(b, b2)).text, "middle-b");
        assert_eq!(
            f.session.state().catalog.assets[&cb].current_revision,
            Some(revision(b, b3))
        );
        assert_eq!(
            f.session.state().working_copies[&a],
            before.working_copies[&a]
        );
        let undo = f.request(ProjectCommand::Undo);
        assert_eq!(
            f.session.execute(&undo).await.status,
            ProjectCommandStatus::Applied
        );
        assert!(!f.session.state().catalog.assets.contains_key(&ca));
        let redo = f.request(ProjectCommand::Redo);
        let result = f.session.execute(&redo).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let storage = f.session.into_storage();
        f.session = Session::open(
            storage,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(3_300_000),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(decode(&f.session.state().working_copies[&ca].bytes), dirty);
        assert_eq!(f.image(revision(a, ar)), saved);
        assert!(f.session.state().working_copies[&ca].dirty);
    });
}
#[test]
fn legacy_copy_adapter_rejects_pins_without_changing_head_or_history() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        let before = f.session.state().clone();
        let history = f.session.history_state();
        let revision = f.session.revision();
        let request = f.copy_request();
        let error = f.session.prepare_command(&request).await.err().unwrap();
        assert_eq!(error.code, ProjectErrorCode::Unsupported);
        assert_eq!(f.session.state(), &before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.revision(), revision);
    });
}
#[test]
fn exact_identity_map_never_combines_new_asset_with_old_or_latest_revision() {
    let mut ids = SequenceIdGenerator::new(3_400_000);
    let source = ids.generate();
    let target = ids.generate();
    let old = ids.generate();
    let new = ids.generate();
    let missing = ids.generate();
    let external = ids.generate();
    let map = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(source, target)]),
        revisions: BTreeMap::from([((source, old), new)]),
    };
    assert_eq!(
        map.remap(ImportAssetIdentity {
            asset: source,
            revision: Some(old)
        })
        .unwrap(),
        ImportAssetIdentity {
            asset: target,
            revision: Some(new)
        }
    );
    assert_eq!(
        map.remap(ImportAssetIdentity {
            asset: source,
            revision: None
        })
        .unwrap(),
        ImportAssetIdentity {
            asset: target,
            revision: None
        }
    );
    assert_eq!(
        map.remap(ImportAssetIdentity {
            asset: source,
            revision: Some(missing)
        })
        .unwrap_err()
        .code,
        ProjectErrorCode::Unsupported
    );
    assert_eq!(
        map.remap(ImportAssetIdentity {
            asset: external,
            revision: Some(old)
        })
        .unwrap(),
        ImportAssetIdentity {
            asset: external,
            revision: Some(old)
        }
    );
}

#[test]
fn missing_dirty_only_pinned_image_rejects_before_publication() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let before = f.session.state().clone();
        let revision = f.session.revision();
        let history = f.session.history_state();
        // B2 is only referenced by the dirty image, not current B nor the index.
        let blob = f.session.state().catalog.revisions[&f.revisions[2]].blobs[0].blob;
        f.session.storage().remove(&object_path(blob)).unwrap();
        let request = f.copy_request();
        assert!(f.session.prepare_command(&request).await.is_err());
        assert_eq!(f.session.state(), &before);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn legacy_package_delegation_checks_source_exact_revision_before_remapping() {
    let mut ids = SequenceIdGenerator::new(3_500_000);
    let owner = ids.generate();
    let target = ids.generate();
    let asset = ids.generate();
    let copied = ids.generate();
    let old = ids.generate();
    let new = ids.generate();
    let other = ids.generate();
    let mut map = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(owner, target), (asset, copied)]),
        revisions: BTreeMap::from([((asset, old), new)]),
    };
    let bytes = serde_json::to_vec(&Document {
        owner,
        text: "package".into(),
        references: vec![ImportAssetIdentity {
            asset,
            revision: Some(old),
        }],
    })
    .unwrap();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: ImportAssetIdentity {
            asset: target,
            revision: None,
        },
        kind: &AssetKind::Binary,
        blobs: &[],
        bindings: &bindings,
    };
    let copied_doc = decode(
        &LegacyAdapter
            .prepare_package_document_with_identities(owner, &bytes, &context, &map)
            .unwrap(),
    );
    assert_eq!(copied_doc.owner, target);
    assert_eq!(
        copied_doc.references,
        vec![ImportAssetIdentity {
            asset: copied,
            revision: Some(new)
        }]
    );
    map.revisions = BTreeMap::from([((asset, other), new)]);
    assert_eq!(
        LegacyAdapter
            .prepare_package_document_with_identities(owner, &bytes, &context, &map)
            .unwrap_err()
            .code,
        ProjectErrorCode::Unsupported
    );
    map.revisions.insert((asset, old), ids.generate());
    assert_eq!(
        LegacyAdapter
            .prepare_package_document_with_identities(owner, &bytes, &context, &map)
            .unwrap_err()
            .code,
        ProjectErrorCode::Unsupported
    );
}

#[test]
fn source_only_dependency_is_authorized_and_retained_in_prepared_copy_requirements() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let before = f.session.state().clone();
        let request = f.copy_request();
        let plan = f.session.prepare_command(&request).await.unwrap();
        let external = f.assets[2];
        let scope = db::asset_scope(&before.catalog, external).unwrap();
        assert!(
            plan.authorization_requirements()
                .iter()
                .any(|r| r.capability.as_str() == "asset.view" && r.scope == scope)
        );
        assert_eq!(f.session.state(), &before);
        // The source-only dependency is not copied and still needs its own asset.view grant.
        let mut denied = before;
        denied
            .catalog
            .policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                scope,
                Effect::Deny,
            ))
            .unwrap();
        // A separate initial session gets the same immutable CAS images and denied policy.
        // Recreating an installed format in place is intentionally rejected by Project.
        let storage = MemoryStorage::default();
        for revision in denied.catalog.revisions.values() {
            for blob in &revision.blobs {
                let path = object_path(blob.blob);
                let bytes = f
                    .session
                    .storage()
                    .read(&path, &OperationContext::default())
                    .unwrap();
                storage
                    .write_atomic(&path, &bytes, &OperationContext::default())
                    .unwrap();
            }
        }
        f.session = Session::create(
            storage,
            denied,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(3_600_000),
            Default::default(),
        )
        .await
        .unwrap();
        f.session
            .register_domain_adapter(Arc::new(Adapter))
            .unwrap();
        let before = f.session.state().clone();
        let history = f.session.history_state();
        let head = f
            .session
            .storage()
            .read(
                &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let request = f.copy_request();
        let error = f.session.prepare_command(&request).await.err().unwrap();
        assert_eq!(error.code, ProjectErrorCode::PermissionDenied);
        assert_eq!(f.session.state(), &before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(
            f.session
                .storage()
                .read(
                    &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
                    &OperationContext::default()
                )
                .unwrap(),
            head
        );
    });
}
