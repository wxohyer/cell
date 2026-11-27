//! Shared test authority is a real ProjectResourceSession. Reads delegate to Core.
#![allow(dead_code)]
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::*;
use scene_editor::{AuthorMaterialRootKey, ThreeDResourceAdapter};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};
pub type Authority = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
pub type Error = ProjectSessionPortError;
/// Await with the one real Core temporarily owned, never with a RefCell guard.
/// Drop restores that same authority even if a read future is cancelled.
pub struct AuthorityCell(RefCell<Option<Authority>>);
impl AuthorityCell {
    pub fn new(core: Authority) -> Self {
        Self(RefCell::new(Some(core)))
    }
    pub fn borrow(&self) -> std::cell::Ref<'_, Authority> {
        std::cell::Ref::map(self.0.borrow(), |core| {
            core.as_ref().expect("authority is in use")
        })
    }
    fn lease(&self) -> AuthorityLease<'_> {
        let core = { self.0.borrow_mut().take().expect("authority is in use") };
        AuthorityLease {
            slot: &self.0,
            core: Some(core),
        }
    }
}
struct AuthorityLease<'a> {
    slot: &'a RefCell<Option<Authority>>,
    core: Option<Authority>,
}
impl std::ops::Deref for AuthorityLease<'_> {
    type Target = Authority;
    fn deref(&self) -> &Authority {
        self.core.as_ref().unwrap()
    }
}
impl std::ops::DerefMut for AuthorityLease<'_> {
    fn deref_mut(&mut self) -> &mut Authority {
        self.core.as_mut().unwrap()
    }
}
impl Drop for AuthorityLease<'_> {
    fn drop(&mut self) {
        let previous = self.slot.replace(self.core.take());
        assert!(
            previous.is_none(),
            "the same authority must be restored exactly once"
        );
    }
}
pub struct Port {
    pub core: AuthorityCell,
    pub principal: PrincipalContext,
    pub denied: PrincipalContext,
    pub use_denied: Cell<bool>,
    pub root: AssetId,
    pub manifest: ProjectManifest,
    pub author_reads: Cell<usize>,
    pub payload_reads: Cell<usize>,
    pub change_after_read: Cell<bool>,
    pub deny_after_read: Cell<bool>,
    pub corrupt_response: Cell<bool>,
}
pub fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}
pub fn store(storage: &MemoryStorage, bytes: &[u8]) -> BlobId {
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
pub fn material(bad_texture: Option<AssetId>) -> MaterialAsset {
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.2, 0.3, 0.5, 1.],
            metallic: 0.1,
            roughness: 0.6,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: bad_texture
            .map(|asset| TextureBinding {
                id: LocalId::new("old-inaccessible").unwrap(),
                texture: AssetRef {
                    asset,
                    revision: None,
                },
                usage: TextureUsage::BaseColor,
                color_space: ColorSpace::Srgb,
                channels: TextureChannels::Rgba,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::Repeat,
                    wrap_v: WrapMode::Repeat,
                    min: FilterMode::Linear,
                    mag: FilterMode::Linear,
                    mip: None,
                },
            })
            .into_iter()
            .collect(),
    }
}
pub fn add_saved(
    catalog: &mut ResourceCatalog,
    storage: &MemoryStorage,
    principal: &PrincipalContext,
    version: ResourceVersion,
    asset: (AssetKind, &str),
    bytes: &[u8],
    payload: Option<(&str, &[u8])>,
) {
    let (kind, name) = asset;
    let now = chrono::Utc::now();
    let mut blobs = vec![BlobReference {
        role: "content".into(),
        blob: store(storage, bytes),
        len: bytes.len() as u64,
    }];
    if let Some((role, bytes)) = payload {
        blobs.push(BlobReference {
            role: role.into(),
            blob: store(storage, bytes),
            len: bytes.len() as u64,
        });
    }
    catalog.assets.insert(
        version.asset,
        AssetRecord {
            id: version.asset,
            kind,
            path: AssetPath::new(name).unwrap(),
            display_name: name.into(),
            tags: Default::default(),
            current_revision: Some(version.revision),
            created_at: now,
            updated_at: now,
        },
    );
    catalog.revisions.insert(
        version.revision,
        AssetRevision {
            id: version.revision,
            asset_id: version.asset,
            parent: None,
            author: principal.principal(),
            created_at: now,
            message: "proof fixture".into(),
            blobs,
        },
    );
    storage
        .write_atomic(
            &path(&format!("Content/{name}")),
            bytes,
            &OperationContext::default(),
        )
        .unwrap();
}
impl Port {
    pub async fn new(broken_old_texture: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(if broken_old_texture { 998872 } else { 998873 });
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let denied = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Material proof");
        let storage = MemoryStorage::default();
        for capability in ["project.view", "asset.view", "project.domain.edit"] {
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
        let root = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let old_texture = broken_old_texture.then(|| ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        });
        if let Some(texture) = old_texture {
            // Valid, active Texture metadata with intentionally unavailable old
            // pixels. Core still validates the Material's resource identities.
            let hash = BlobId::for_bytes(&[255; 4]);
            let descriptor = AssetDocument::new(AssetData::Texture(TextureAsset {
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
            }))
            .encode()
            .unwrap();
            add_saved(
                &mut catalog,
                &storage,
                &principal,
                texture,
                (AssetKind::Texture, "Unavailable.texture"),
                &descriptor,
                None,
            );
        }
        let bytes = AssetDocument::new(AssetData::Material(material(
            old_texture.map(|view| view.asset),
        )))
        .encode()
        .unwrap();
        add_saved(
            &mut catalog,
            &storage,
            &principal,
            root,
            (AssetKind::Material, "Root.material"),
            &bytes,
            None,
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            root.asset,
            ProjectWorkingCopy {
                domain: "cell.resource3d".into(),
                revision: 7,
                bytes: bytes.into(),
                dirty: false,
            },
        );
        let mut core = Authority::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        core.register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        Self {
            core: AuthorityCell::new(core),
            principal,
            denied,
            use_denied: Cell::new(false),
            root: root.asset,
            manifest: ProjectManifest::new(project, "Material proof"),
            author_reads: Cell::new(0),
            payload_reads: Cell::new(0),
            change_after_read: Cell::new(false),
            deny_after_read: Cell::new(false),
            corrupt_response: Cell::new(false),
        }
    }
    pub fn bound(&self) -> &PrincipalContext {
        if self.use_denied.get() {
            &self.denied
        } else {
            &self.principal
        }
    }
    pub async fn root_key(&self) -> AuthorMaterialRootKey {
        let core = self.core.lease();
        let author = core
            .read_author_document(
                &self.principal,
                &ProjectAuthorDocumentRequest {
                    project: self.manifest.project_id,
                    asset: self.root,
                    expected_project_revision: core.revision(),
                    max_bytes: 1024 * 1024,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        AuthorMaterialRootKey {
            project: author.project,
            project_revision: author.project_revision,
            author_cursor: Some(core.edit_cursor()),
            asset: author.asset,
            author_revision: author.document.revision,
            author_fingerprint: BlobId::for_bytes(&author.document.bytes),
            saved_revision: author.saved_revision,
            dirty: author.document.dirty,
        }
    }
    pub async fn change_root(&self) {
        let mut core = self.core.lease();
        let before = &core.state().working_copies[&self.root];
        let AssetData::Material(material) = AssetDocument::decode(&before.bytes).unwrap().data
        else {
            panic!()
        };
        let mut edit = scene_editor::MaterialDefinitionEdit::from_material(&material).unwrap();
        edit.double_sided = !edit.double_sided;
        let mut ids = SequenceIdGenerator::new(918721);
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: core.revision(),
            principal: self.principal.clone(),
            label: "Author changes while reading".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ApplySemanticAction {
                asset: self.root,
                request: edit
                    .semantic_request(self.root, before.revision, ids.generate())
                    .unwrap(),
            },
        };
        let result = core.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    }
}
impl ProjectSessionQueryPort for Port {
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Ok(self.core.borrow().state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(self.core.borrow().history_state())
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, Error> {
        Ok(Some(self.core.borrow().edit_cursor()))
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        let core = self.core.borrow();
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            core.state(),
            core.revision(),
            false,
        ))
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), Error> {
        self.core
            .borrow()
            .authorize_asset_views(self.bound(), p, a, r)
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            let core = self.core.lease();
            core.read_asset_metadata(self.bound(), p, a, r)
                .await
                .map_err(|e| Error::from_command("fixture metadata", e.code, e.message))
        })
    }
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.author_reads.set(self.author_reads.get() + 1);
            let mut result = {
                let core = self.core.lease();
                core.read_author_document(self.bound(), &r, &c).await
            }?;
            if self.change_after_read.replace(false) {
                self.change_root().await;
            }
            if self.deny_after_read.replace(false) {
                self.use_denied.set(true);
            }
            if self.corrupt_response.get() {
                result.document.bytes = AssetDocument::new(AssetData::Material(material(None)))
                    .encode()
                    .unwrap()
                    .into();
                result.document.revision += 1;
            }
            Ok(result)
        })
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            if r.role != "content" {
                self.payload_reads.set(self.payload_reads.get() + 1);
            }
            let core = self.core.lease();
            core.read_resource_blob(self.bound(), &r, &c).await
        })
    }
}
