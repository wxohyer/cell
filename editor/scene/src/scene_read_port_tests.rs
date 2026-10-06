use super::*;
use cell_3d::{asset::*, display::ResourceDemand, document::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};
struct FrozenReader {
    project: ProjectId,
    revision: ProjectRevision,
    root: AssetId,
    root_bytes: Arc<Vec<u8>>,
    catalog: SceneProjectionCatalog,
    bodies: BTreeMap<ResourceVersion, Vec<u8>>,
    current: ResourceVersion,
    old: ResourceVersion,
    deny: Cell<bool>,
    generation: Cell<u64>,
    corrupt: Cell<bool>,
    reads: RefCell<Vec<(ResourceVersion, String)>>,
}
impl FrozenReader {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(99_500_000);
        let project = ids.generate();
        let root = ids.generate();
        let prefab = ids.generate();
        let current = ResourceVersion {
            asset: prefab,
            revision: ids.generate(),
        };
        let old = ResourceVersion {
            asset: prefab,
            revision: ids.generate(),
        };
        let revision = ProjectRevision::new(7);
        let mut scene = SceneDocument::new("Unpublished scene");
        scene
            .instantiate_prefab(&mut ids, None, prefab, "Prefab placement")
            .unwrap();
        let root_bytes = Arc::new(serde_json::to_vec(&scene).unwrap());
        let current_bytes =
            serde_json::to_vec(&PrefabDocument::new(prefab, "Unpublished prefab")).unwrap();
        let old_bytes =
            serde_json::to_vec(&PrefabDocument::new(prefab, "Published old prefab")).unwrap();
        let mut records = ResourceCatalog::new(project, "Local frozen view");
        let now = records.created_at;
        for (asset, kind, path, revision) in [
            (root, db::AssetKind::Scene, "Root.scene", None),
            (
                prefab,
                db::AssetKind::Prefab,
                "Child.prefab",
                Some(current.revision),
            ),
        ] {
            records.assets.insert(
                asset,
                db::AssetRecord {
                    id: asset,
                    kind,
                    path: db::AssetPath::new(path).unwrap(),
                    display_name: path.into(),
                    tags: Default::default(),
                    current_revision: revision,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let mut provenance = BTreeMap::new();
        for (version, bytes) in [(current, &current_bytes), (old, &old_bytes)] {
            records.revisions.insert(
                version.revision,
                db::AssetRevision {
                    id: version.revision,
                    asset_id: prefab,
                    parent: None,
                    author: ids.generate(),
                    created_at: now,
                    message: "Projection only".into(),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: BlobId::for_bytes(bytes),
                        len: bytes.len() as u64,
                    }],
                },
            );
        }
        provenance.insert(
            current,
            SceneSourceProvenance::Author {
                project_revision: revision,
                document_revision: 4,
                fingerprint: BlobId::for_bytes(&current_bytes),
                dirty: true,
                saved_revision: None,
                author_cursor: None,
            },
        );
        provenance.insert(
            old,
            SceneSourceProvenance::Published {
                revision: old.revision,
                content_hash: BlobId::for_bytes(&old_bytes),
            },
        );
        Self {
            project,
            revision,
            root,
            root_bytes,
            catalog: SceneProjectionCatalog {
                records,
                provenance,
            },
            bodies: BTreeMap::from([(current, current_bytes), (old, old_bytes)]),
            current,
            old,
            deny: Cell::new(false),
            generation: Cell::new(7),
            corrupt: Cell::new(false),
            reads: Default::default(),
        }
    }
    fn load<'a>(&'a self) -> ProjectSessionFuture<'a, crate::SceneLoadPlan> {
        Box::pin(crate::SceneLoadPlan::describe_with_reader(
            self,
            self.root,
            crate::SceneSnapshotRequest {
                project: self.project,
                revision: self.revision,
                limits: Default::default(),
                context: OperationContext::default(),
            },
            ResourceDemand::FULL,
            None,
        ))
    }
}
impl SceneSnapshotReadPort for FrozenReader {
    fn check_generation(&self, project: ProjectId, revision: ProjectRevision) -> Result<(), Error> {
        if self.deny.get() {
            return Err(Error::new(
                Code::PermissionDenied,
                "test frozen read",
                "revoked",
            ));
        }
        if project != self.project || revision.value() != self.generation.get() {
            return Err(Error::new(
                Code::RevisionConflict,
                "test frozen read",
                "stale",
            ));
        }
        Ok(())
    }
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            self.check_generation(project, revision)?;
            context
                .check(0)
                .map_err(|e| Error::new(Code::Cancelled, "test frozen read", e.to_string()))?;
            if asset != self.root || self.root_bytes.len() as u64 > max_bytes {
                return Err(Error::new(
                    Code::BudgetExceeded,
                    "test frozen read",
                    "root limit",
                ));
            }
            Ok(SceneAuthorInput {
                document: ProjectAuthorDocument {
                    project,
                    project_revision: revision,
                    asset,
                    saved_revision: None,
                    document: cell_project::ProjectWorkingCopy {
                        domain: "cell.scene".into(),
                        revision: 3,
                        bytes: self.root_bytes.clone(),
                        dirty: true,
                    },
                    references: vec![],
                },
                provenance: SceneSourceProvenance::Author {
                    project_revision: revision,
                    document_revision: 3,
                    fingerprint: BlobId::for_bytes(&self.root_bytes),
                    dirty: true,
                    saved_revision: None,
                    author_cursor: None,
                },
            })
        })
    }
    fn catalog(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<SceneProjectionCatalog, Error> {
        self.check_generation(project, revision)?;
        Ok(self.catalog.clone())
    }
    fn read<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        role: &'a str,
        max_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            self.check_generation(project, revision)?;
            context
                .check(0)
                .map_err(|e| Error::new(Code::Cancelled, "test frozen read", e.to_string()))?;
            self.reads.borrow_mut().push((view, role.into()));
            let mut bytes = self
                .bodies
                .get(&view)
                .ok_or_else(|| invalid("unknown view"))?
                .clone();
            let blob = BlobId::for_bytes(&bytes);
            if self.corrupt.get() {
                bytes.push(b'!');
            }
            if bytes.len() as u64 > max_bytes {
                return Err(Error::new(
                    Code::BudgetExceeded,
                    "test frozen read",
                    "resource limit",
                ));
            }
            Ok(SceneReadBlob {
                view,
                role: role.into(),
                blob,
                bytes,
            })
        })
    }
}
#[test]
fn unsaved_author_root_and_prefab_keep_private_view_and_source_without_claiming_publication() {
    pollster::block_on(async {
        let reader = FrozenReader::new();
        let plan = reader.load().await.unwrap();
        let snapshot = plan.into_complete_snapshot().unwrap();
        assert!(snapshot.author_dirty);
        assert_eq!(
            snapshot.provenance.as_ref().unwrap().root_domain,
            "cell.scene"
        );
        assert!(matches!(
            snapshot.author_provenance(),
            Some(SceneSourceProvenance::Author {
                saved_revision: None,
                dirty: true,
                ..
            })
        ));
        assert_eq!(
            snapshot.current_versions[&reader.current.asset],
            reader.current
        );
        assert_eq!(
            snapshot.resources.prefabs[&reader.current.asset]
                .document
                .scene
                .name,
            "Unpublished prefab"
        );
        assert!(matches!(
            snapshot.resource_provenance(reader.current),
            Some(SceneSourceProvenance::Author {
                saved_revision: None,
                ..
            })
        ));
        assert!(
            snapshot.resource_provenance(reader.old).is_none(),
            "unused/unauthorized Catalog versions cannot leak through provenance"
        );
        assert_eq!(
            reader
                .reads
                .borrow()
                .iter()
                .filter(|(v, _)| *v == reader.current)
                .count(),
            1
        );
    });
}
#[test]
fn exact_pin_and_private_current_coexist_without_order_substitution() {
    let reader = FrozenReader::new();
    let mut pending = crate::resource_snapshot::Pending::new(&reader.catalog, 8);
    pending
        .push(
            AssetRef {
                asset: reader.old.asset,
                revision: Some(reader.old.revision),
            },
            db::AssetKind::Prefab,
        )
        .unwrap();
    pending
        .push(
            AssetRef {
                asset: reader.current.asset,
                revision: None,
            },
            db::AssetKind::Prefab,
        )
        .unwrap();
    assert_eq!(pending.next().unwrap().0, reader.old);
    assert_eq!(pending.next().unwrap().0, reader.current);
    assert_eq!(
        pending.into_current_versions()[&reader.current.asset],
        reader.current
    );
}
#[test]
fn malformed_provenance_stale_rev_revoked_permissions_and_corrupt_bytes_are_rejected() {
    pollster::block_on(async {
        let mut reader = FrozenReader::new();
        reader.catalog.provenance.insert(
            reader.current,
            SceneSourceProvenance::Published {
                revision: reader.old.revision,
                content_hash: BlobId::for_bytes(&reader.bodies[&reader.current]),
            },
        );
        assert!(reader.load().await.is_err());
        let reader = FrozenReader::new();
        reader.generation.set(8);
        assert_eq!(
            reader.load().await.unwrap_err().code(),
            Code::RevisionConflict
        );
        let reader = FrozenReader::new();
        reader.deny.set(true);
        assert_eq!(
            reader.load().await.unwrap_err().code(),
            Code::PermissionDenied
        );
        let reader = FrozenReader::new();
        reader.corrupt.set(true);
        assert!(reader.load().await.is_err());
        let reader = FrozenReader::new();
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert_eq!(
            crate::SceneLoadPlan::describe_with_reader(
                &reader,
                reader.root,
                crate::SceneSnapshotRequest {
                    project: reader.project,
                    revision: reader.revision,
                    limits: Default::default(),
                    context: context
                },
                ResourceDemand::FULL,
                None,
            )
            .await
            .unwrap_err()
            .code(),
            Code::Cancelled
        );
        let reader = FrozenReader::new();
        let limits = crate::SceneSnapshotLimits {
            max_author_bytes: 1,
            ..Default::default()
        };
        assert_eq!(
            crate::SceneLoadPlan::describe_with_reader(
                &reader,
                reader.root,
                crate::SceneSnapshotRequest {
                    project: reader.project,
                    revision: reader.revision,
                    limits: limits,
                    context: OperationContext::default()
                },
                ResourceDemand::FULL,
                None,
            )
            .await
            .unwrap_err()
            .code(),
            Code::BudgetExceeded
        );
    });
}
