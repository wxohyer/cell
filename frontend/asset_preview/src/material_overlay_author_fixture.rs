//! 上游查询端口的精确素材夹具。预览 proof 仍由正式资格工厂验证并构造。
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevision, BlobId, ProjectId, ProjectManifest, ResourceCatalog};
use scene_editor::{
    SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob, SceneSnapshotReadPort,
    SceneSourceProvenance,
};
use std::collections::BTreeMap;

type Error = ProjectSessionPortError;
type Code = ProjectSessionErrorCode;

pub(crate) struct Port {
    manifest: ProjectManifest,
    revision: ProjectRevision,
    records: ResourceCatalog,
    authors: BTreeMap<AssetId, ProjectAuthorDocument>,
    blobs: BTreeMap<(ResourceVersion, String), Vec<u8>>,
    catalog: SceneProjectionCatalog,
    headers: BTreeMap<ResourceVersion, Vec<u8>>,
    published: BTreeMap<ResourceVersion, db::AssetRevisionId>,
}

fn fixture_error(code: Code, detail: &str) -> Error {
    Error::new(code, "material fixture", detail)
}

fn check_bytes(bytes: &[u8], max: u64, context: &OperationContext) -> Result<(), Error> {
    if bytes.len() as u64 > max || context.check(bytes.len() as u64).is_err() {
        return Err(fixture_error(
            Code::BudgetExceeded,
            "material fixture byte budget",
        ));
    }
    Ok(())
}

impl ProjectSessionQueryPort for Port {
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Ok(self.records.clone())
    }

    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(ProjectHistoryState::default())
    }

    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        Ok(ProjectExplorerSnapshot {
            project_id: self.manifest.project_id,
            generation: self.revision.value(),
            entries: vec![],
        })
    }

    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<(), Error> {
        if project != self.manifest.project_id
            || !assets.iter().all(|id| self.records.assets.contains_key(id))
        {
            return Err(fixture_error(Code::InvalidTarget, "project or asset"));
        }
        if revision != self.revision {
            return Err(fixture_error(Code::RevisionConflict, "project revision"));
        }
        Ok(())
    }

    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            self.authorize_asset_views(project, &[asset], revision)?;
            let entry = &self.records.assets[&asset];
            Ok(AuthorizedAssetEntry {
                asset,
                kind: entry.kind.clone(),
                display_name: entry.display_name.clone(),
                relative_path: entry.path.clone(),
                saved_revision: entry.current_revision,
            })
        })
    }

    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.authorize_asset_views(
                request.project,
                &[request.asset],
                request.expected_project_revision,
            )?;
            let author = &self.authors[&request.asset];
            check_bytes(&author.document.bytes, request.max_bytes, &context)?;
            Ok(author.clone())
        })
    }

    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            let expected = request.expected_project_revision.unwrap_or(self.revision);
            self.authorize_asset_views(request.project, &[request.asset], expected)?;
            let version = ResourceVersion {
                asset: request.asset,
                revision: request.revision,
            };
            let bytes = self
                .blobs
                .get(&(version, request.role.clone()))
                .ok_or_else(|| fixture_error(Code::InvalidTarget, "resource version or role"))?;
            check_bytes(bytes, request.max_bytes, &context)?;
            Ok(ProjectResourceBlob {
                project: request.project,
                project_revision: self.revision,
                asset: request.asset,
                revision: request.revision,
                role: request.role,
                blob: BlobId::for_bytes(bytes),
                bytes: bytes.clone(),
            })
        })
    }
}

impl SceneSnapshotReadPort for Port {
    fn author<'a>(
        &'a self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
        max: u64,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            let document = ProjectSessionQueryPort::read_author_document(
                self,
                ProjectAuthorDocumentRequest {
                    project: p,
                    asset: a,
                    expected_project_revision: r,
                    max_bytes: max,
                },
                c,
            )
            .await?;
            let version = ResourceVersion {
                asset: a,
                revision: self.catalog.assets[&a].current_revision.unwrap(),
            };
            Ok(SceneAuthorInput {
                document,
                provenance: self.catalog.provenance[&version].clone(),
            })
        })
    }
    fn catalog(&self, _: ProjectId, _: ProjectRevision) -> Result<SceneProjectionCatalog, Error> {
        Ok(self.catalog.clone())
    }
    fn check_generation(&self, p: ProjectId, r: ProjectRevision) -> Result<(), Error> {
        self.authorize_asset_views(
            p,
            &self.catalog.assets.keys().copied().collect::<Vec<_>>(),
            r,
        )
    }
    fn read<'a>(
        &'a self,
        p: ProjectId,
        v: ResourceVersion,
        role: &'a str,
        max: u64,
        r: ProjectRevision,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            self.check_generation(p, r)?;
            if role == "content" {
                let bytes = self.headers[&v].clone();
                assert!(bytes.len() as u64 <= max);
                return Ok(SceneReadBlob {
                    view: v,
                    role: role.into(),
                    blob: BlobId::for_bytes(&bytes),
                    bytes,
                });
            }
            let blob = ProjectSessionQueryPort::read_resource_blob(
                self,
                ProjectResourceBlobRequest {
                    project: p,
                    asset: v.asset,
                    revision: self.published[&v],
                    role: role.into(),
                    max_bytes: max,
                    expected_project_revision: Some(r),
                },
                c,
            )
            .await?;
            Ok(SceneReadBlob {
                view: v,
                role: role.into(),
                blob: blob.blob,
                bytes: blob.bytes,
            })
        })
    }
}
pub(crate) fn fixture(
    new_binding: bool,
) -> (
    Arc<AssetResourceSnapshot>,
    Arc<AuthorMaterialResourceSnapshot>,
    MaterialPreviewLease,
) {
    let (saved, proof, lease, _) = fixture_with_pattern(new_binding, false);
    (saved, proof, lease)
}
pub(crate) fn fixture_with_pattern(
    new_binding: bool,
    patterned_saved: bool,
) -> (
    Arc<AssetResourceSnapshot>,
    Arc<AuthorMaterialResourceSnapshot>,
    MaterialPreviewLease,
    Port,
) {
    pollster::block_on(async {
        let (base, _, lease) = super::tests::fixture();
        let mut saved = (*base).clone();
        if patterned_saved {
            let version = *saved.textures.keys().next().unwrap();
            let pixels: Arc<[u8]> = Arc::from([
                255, 128, 32, 255, 16, 220, 40, 255, 24, 32, 255, 255, 240, 240, 240, 255,
            ]);
            let hash = BlobId::for_bytes(&pixels);
            let mut texture = saved.textures[&version].as_ref().clone();
            texture.blocks[0].blob = hash;
            texture.blocks[0].len = 16;
            texture.mips[0].width = 2;
            texture.mips[0].height = 2;
            texture.mips[0].chunks[0].len = 16;
            saved.textures.insert(version, Arc::new(texture));
            saved.blocks.clear();
            saved.blocks.insert(hash, pixels);
            saved.prepared = scene_editor::PreparedResources::prepare(
                Some(Arc::new(
                    editor_resources::resource_cache::ResourceCache::default(),
                )),
                &BTreeMap::new(),
                &saved.textures,
                &std::collections::BTreeSet::from([version]),
                &saved.blocks,
                &OperationContext::default(),
            )
            .await
            .unwrap();
        }
        let mut saved_material = (*saved.materials[&saved.root]).clone();
        let mut params = saved_material.model.base_parameters().unwrap();
        params.base_color = [1.; 4];
        params.emissive = [0.; 3];
        saved_material.model.apply_base_parameters(params).unwrap();
        saved_material.alpha = AlphaMode::Opaque;
        saved_material.double_sided = false;
        saved
            .materials
            .insert(saved.root, Arc::new(saved_material.clone()));
        let old_ref = saved_material.textures[0].texture;
        let old_version = ResourceVersion {
            asset: old_ref.asset,
            revision: old_ref.revision.unwrap(),
        };
        let mut ids = SequenceIdGenerator::new(8814000);
        let principal: cell_permission::PrincipalId = ids.generate();
        let new_tex: AssetId = ids.generate();
        let new_rev = ids.generate();
        let root_view = ResourceVersion {
            asset: saved.root.asset,
            revision: ids.generate(),
        };
        let new_view = ResourceVersion {
            asset: new_tex,
            revision: ids.generate(),
        };
        let pixels = vec![16, 40, 255, 255];
        let hash = BlobId::for_bytes(&pixels);
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: hash,
                len: 4,
            }],
            mips: vec![TextureMip {
                width: 1,
                height: 1,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: 4,
                }],
            }],
        };
        let mut material = saved_material.clone();
        if new_binding {
            material.textures[0].texture = AssetRef {
                asset: new_tex,
                revision: None,
            };
            material.alpha = AlphaMode::Mask { cutoff: 0.25 };
            material.double_sided = true;
        }
        let author_bytes = AssetDocument::new(AssetData::Material(material))
            .encode()
            .unwrap();
        let root_bytes = AssetDocument::new(AssetData::Material(saved_material))
            .encode()
            .unwrap();
        let old_texture =
            AssetDocument::new(AssetData::Texture((*saved.textures[&old_version]).clone()))
                .encode()
                .unwrap();
        let new_texture = AssetDocument::new(AssetData::Texture(texture))
            .encode()
            .unwrap();
        let mut catalog = ResourceCatalog::new(saved.project, "Author preview fixture");
        let mut blobs = BTreeMap::new();
        let data = [
            (saved.root, AssetKind::Material, "Root.material", root_bytes),
            (old_version, AssetKind::Texture, "Old.texture", old_texture),
            (
                ResourceVersion {
                    asset: new_tex,
                    revision: new_rev,
                },
                AssetKind::Texture,
                "New.texture",
                new_texture,
            ),
        ];
        for (version, kind, name, bytes) in &data {
            let mut references = vec![db::BlobReference {
                role: "content".into(),
                blob: BlobId::for_bytes(bytes),
                len: bytes.len() as u64,
            }];
            blobs.insert((*version, "content".into()), bytes.clone());
            if kind == &AssetKind::Texture {
                let raw = if version.asset == new_tex {
                    pixels.as_slice()
                } else {
                    saved.blocks.values().next().unwrap().as_ref()
                };
                references.push(db::BlobReference {
                    role: "pixels".into(),
                    blob: BlobId::for_bytes(raw),
                    len: raw.len() as u64,
                });
                blobs.insert((*version, "pixels".into()), raw.to_vec());
            }
            catalog.assets.insert(
                version.asset,
                serde_json::from_value(serde_json::json!({"id":version.asset,"kind":kind,
                "path":name,"display_name":name,"tags":[],"current_revision":version.revision,
                "created_at":"2026-10-08T00:00:00Z","updated_at":"2026-10-08T00:00:00Z"}))
                .unwrap(),
            );
            catalog.revisions.insert(
                version.revision,
                serde_json::from_value::<AssetRevision>(serde_json::json!({
                "id":version.revision,"asset_id":version.asset,"parent":null,"author":principal,
                "created_at":"2026-10-08T00:00:00Z","message":"fixture saved","blobs":references}))
                .unwrap(),
            );
        }
        let revision = saved.project_revision;
        let authors: BTreeMap<_, _> = data
            .iter()
            .map(|(version, _, _, saved_bytes)| {
                let is_root = version.asset == saved.root.asset;
                let bytes = if is_root { &author_bytes } else { saved_bytes };
                let references = AssetDocument::decode(bytes)
                    .unwrap()
                    .references()
                    .into_iter()
                    .map(|(reference, kind)| ProjectDomainAssetReference {
                        asset: reference.asset,
                        pinned_revision: reference.revision,
                        expected_kind: Some(kind),
                    })
                    .collect();
                (
                    version.asset,
                    ProjectAuthorDocument {
                        project: saved.project,
                        asset: version.asset,
                        project_revision: revision,
                        saved_revision: Some(version.revision),
                        document: ProjectWorkingCopy {
                            domain: "cell.resource3d".into(),
                            revision: if is_root && new_binding { 2 } else { 1 },
                            bytes: Arc::new(bytes.clone()).into(),
                            dirty: is_root,
                        },
                        references,
                    },
                )
            })
            .collect();
        let selected = if new_binding { new_view } else { old_version };
        let mut projection = catalog.clone();
        projection
            .assets
            .retain(|id, _| *id == saved.root.asset || *id == selected.asset);
        projection.revisions.clear();
        let mut sources = BTreeMap::new();
        let mut headers = BTreeMap::new();
        let mut published = BTreeMap::new();
        for (view, saved_version, author) in [
            (
                root_view,
                saved.root.revision,
                authors.get(&root_view.asset),
            ),
            (
                selected,
                if new_binding {
                    new_rev
                } else {
                    old_version.revision
                },
                new_binding.then(|| &authors[&new_tex]),
            ),
        ] {
            let mut record = catalog.revisions[&saved_version].clone();
            record.id = view.revision;
            let bytes = if let Some(author) = author {
                let bytes = author.document.bytes.as_ref().clone();
                let hash = BlobId::for_bytes(&bytes);
                sources.insert(
                    view,
                    SceneSourceProvenance::Author {
                        project_revision: revision,
                        document_revision: author.document.revision,
                        fingerprint: hash,
                        dirty: author.document.dirty,
                        saved_revision: author.saved_revision,
                        author_cursor: None,
                    },
                );
                let content = record
                    .blobs
                    .iter_mut()
                    .find(|b| b.role == "content")
                    .unwrap();
                content.blob = hash;
                content.len = bytes.len() as u64;
                bytes
            } else {
                let bytes = data
                    .iter()
                    .find(|(v, _, _, _)| v.asset == view.asset)
                    .unwrap()
                    .3
                    .clone();
                sources.insert(
                    view,
                    SceneSourceProvenance::Published {
                        revision: saved_version,
                        content_hash: BlobId::for_bytes(&bytes),
                    },
                );
                bytes
            };
            projection
                .assets
                .get_mut(&view.asset)
                .unwrap()
                .current_revision = Some(view.revision);
            projection.revisions.insert(view.revision, record);
            headers.insert(view, bytes);
            published.insert(view, saved_version);
        }
        let port = Port {
            manifest: ProjectManifest::new(saved.project, "Author preview fixture"),
            revision,
            records: catalog,
            authors,
            blobs,
            catalog: SceneProjectionCatalog {
                records: projection,
                provenance: sources,
            },
            headers,
            published,
        };
        let proof = AuthorMaterialResourceSnapshot::load_with_reader(
            &port,
            &port,
            saved.root.asset,
            scene_editor::SceneSnapshotRequest {
                project: saved.project,
                revision,
                limits: scene_editor::SceneSnapshotLimits {
                    max_author_bytes: 8 * 1024 * 1024,
                    max_descriptor_bytes: 8 * 1024 * 1024,
                    max_resource_bytes: 64 * 1024 * 1024,
                    max_resources: 128,
                    max_blocks: 256,
                    projection: Default::default(),
                },
                context: Default::default(),
            },
            Some(Arc::new(
                editor_resources::resource_cache::ResourceCache::default(),
            )),
        )
        .await
        .unwrap();
        (Arc::new(saved), proof, lease, port)
    })
}
pub(crate) fn candidate(proof: &AuthorMaterialResourceSnapshot) -> MaterialPreviewCandidate {
    let key = proof.key();
    MaterialPreviewCandidate {
        version: MaterialAuthorVersion {
            project: key.project,
            asset: key.asset,
            project_revision: key.project_revision,
            author_revision: key.author_revision,
        },
        saved_revision: key.saved_revision,
        kind: MaterialPreviewSourceKind::Author,
        generation: 1,
        parameters: proof.material().model.base_parameters().unwrap(),
    }
}
