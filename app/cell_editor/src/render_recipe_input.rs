//! Read-only frozen Recipe candidate input on the Host's existing session.
//! No author JSON, path, Session, write/history or rendering authority is created.
use cell_3d::{
    asset::*,
    projection::{PrimitiveKey, ResourceVersion},
    render_recipe::*,
};
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectEditCursor, ProjectRevision,
    ProjectSessionErrorCode as Code, ProjectSessionHandle, ProjectSessionPortError as Error,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId, ResourceCatalog};
use editor_resources::managed_source_admission::ManagedSourceReceipt;
use render::three_d::{EnvironmentPrepareLimits, PreparedEnvironment, environment_texture::*};
use scene_editor::resource_cache::ManagedCacheScope;
use scene_editor::{
    AssetResourceSnapshot, SceneSnapshotLimits, SceneSnapshotRequest, TextureSnapshotDemand,
    resource_cache::ResourceCache,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::size_of,
    sync::{Arc, Weak},
};
#[cfg(not(target_arch = "wasm32"))]
type SessionWeak = std::sync::Weak<dyn cell_project::ProjectSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type SessionWeak = std::rc::Weak<dyn cell_project::ProjectSessionPort>;

const DESCRIPTORS: u64 = 8 * 1024 * 1024;
const PAYLOADS: u64 = 64 * 1024 * 1024;
const ARC: u64 = 2 * size_of::<usize>() as u64;
fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, "freeze render recipe preview", message)
}
fn invalid(message: impl std::fmt::Display) -> Error {
    error(Code::InvalidRequest, message.to_string())
}
fn check(context: &OperationContext) -> Result<(), Error> {
    context
        .check(0)
        .map_err(|e| error(Code::Cancelled, e.to_string()))
}
fn add(a: u64, b: u64) -> Result<u64, Error> {
    a.checked_add(b)
        .ok_or_else(|| error(Code::BudgetExceeded, "配方输入布局溢出"))
}
#[cfg(not(target_arch = "wasm32"))]
fn weak_session(s: &ProjectSessionHandle) -> SessionWeak {
    Arc::downgrade(s)
}
#[cfg(target_arch = "wasm32")]
fn weak_session(s: &ProjectSessionHandle) -> SessionWeak {
    std::rc::Rc::downgrade(s)
}
#[cfg(not(target_arch = "wasm32"))]
fn session_matches(w: &SessionWeak, s: &ProjectSessionHandle) -> bool {
    w.upgrade().is_some_and(|p| Arc::ptr_eq(&p, s))
}
#[cfg(target_arch = "wasm32")]
fn session_matches(w: &SessionWeak, s: &ProjectSessionHandle) -> bool {
    w.upgrade().is_some_and(|p| std::rc::Rc::ptr_eq(&p, s))
}

/// Candidate kind, view lease and generation belong to Host installation guards.
/// This request's identity must match the true Recipe author baseline.
pub struct RecipeInputRequest {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author_revision: u64,
    pub author_cursor: Option<ProjectEditCursor>,
    pub definition: AuthorRecipeDefinition,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeInputAuthorKey {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub author_revision: u64,
    pub author_cursor: Option<ProjectEditCursor>,
    pub saved_revision: Option<AssetRevisionId>,
    pub dirty: bool,
    pub content_hash: BlobId,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipeEnvironmentProvenance {
    Black,
    BuiltinNeutral,
    Texture {
        version: ResourceVersion,
        content_hash: BlobId,
        mip_fingerprint: BlobId,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecipeInputStatistics {
    pub descriptor_bytes: u64,
    pub payload_bytes_read: u64,
    pub retained_payload_bytes: u64,
    pub retained_decoded_bytes: u64,
    /// Direct capacities plus conservative map/header allowances; not allocator/RSS.
    pub retained_layout_upper_bytes: u64,
    pub environment_preparation_peak_bytes: u64,
    pub prefilter_runs: u64,
    pub reused_prepared_environment: bool,
}
/// Only the resolver constructs this. Existing session/cache are held weakly;
/// the snapshots retain their normal cache owners. Installation remains Host-owned.
pub struct FrozenRecipeInput {
    session: SessionWeak,
    cache: Weak<ResourceCache>,
    key: RecipeInputAuthorKey,
    definition: Arc<AuthorRecipeDefinition>,
    model: Arc<AssetResourceSnapshot>,
    environment: Option<Arc<AssetResourceSnapshot>>,
    provenance: RecipeEnvironmentProvenance,
    sources: Arc<BTreeMap<ResourceVersion, BlobId>>,
    authorized_assets: Arc<[AssetId]>,
    prepared: Arc<PreparedEnvironment>,
    stats: RecipeInputStatistics,
    owned_layout_upper_bytes: u64,
    front_overlap_upper_bytes: u64,
    // Disposable node pose, distinct from the immutable author/saved identity.
    model_pose: Option<(ResourceVersion, u64)>,
    // Exact raster owner used for pointer-based payload/proof overlap accounting.
    raster_keepalive: Option<Arc<AssetResourceSnapshot>>,
    // Private strict CLI scope; bare exported payload Arcs remain outside this contract.
    managed_scope: Option<ManagedCacheScope>,
}
impl FrozenRecipeInput {
    #[cfg(feature = "pathtrace")]
    pub(crate) fn managed_scope(&self) -> Option<&ManagedCacheScope> {
        self.managed_scope.as_ref()
    }
    pub fn author_key(&self) -> &RecipeInputAuthorKey {
        &self.key
    }
    pub fn definition(&self) -> &AuthorRecipeDefinition {
        &self.definition
    }
    pub fn definition_owner(&self) -> &Arc<AuthorRecipeDefinition> {
        &self.definition
    }
    pub fn model(&self) -> &Arc<AssetResourceSnapshot> {
        &self.model
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn model_preview_rest(&self) -> &AssetResourceSnapshot {
        self.raster_keepalive.as_deref().unwrap_or(&self.model)
    }
    pub fn environment_snapshot(&self) -> Option<&Arc<AssetResourceSnapshot>> {
        self.environment.as_ref()
    }
    pub fn environment_provenance(&self) -> &RecipeEnvironmentProvenance {
        &self.provenance
    }
    pub fn published_sources(&self) -> &BTreeMap<ResourceVersion, BlobId> {
        &self.sources
    }
    /// Frozen, deduplicated Recipe and dependency view set. This is not current authorization;
    /// the Host reauthorizes it against the original/current Session before installation/display.
    pub fn view_asset_ids(&self) -> &[AssetId] {
        &self.authorized_assets
    }
    pub fn prepared_environment(&self) -> &Arc<PreparedEnvironment> {
        &self.prepared
    }
    pub fn statistics(&self) -> RecipeInputStatistics {
        self.stats
    }
    pub fn belongs_to_session(&self, session: &ProjectSessionHandle) -> bool {
        session_matches(&self.session, session)
    }
    /// Capability only; never edits legal author data to fit the Raster backend.
    pub fn raster_capability(&self) -> Result<(), render::three_d::StaticRenderError> {
        if self.definition.settings.trace.environment_intensity > 16. {
            return Err(render::three_d::StaticRenderError::Unsupported(
                "Raster Recipe environment intensity exceeds original view range (16)",
            ));
        }
        let size = self.definition.settings.output.size;
        render::three_d::fixed_camera_from_recipe(
            &self.definition.settings.camera,
            math::Vec2::new(size[0] as f32, size[1] as f32),
        )
        .map(|_| ())
    }
}

struct ReadBudget {
    descriptors: u64,
    payloads: u64,
    used_descriptors: u64,
    used_payloads: u64,
    read_payloads: u64,
}
impl ReadBudget {
    fn new(context: &OperationContext) -> Self {
        Self {
            descriptors: DESCRIPTORS.min(context.byte_budget.unwrap_or(DESCRIPTORS)),
            payloads: PAYLOADS.min(context.byte_budget.unwrap_or(PAYLOADS)),
            used_descriptors: 0,
            used_payloads: 0,
            read_payloads: 0,
        }
    }
    fn descriptor(&mut self, n: u64) -> Result<(), Error> {
        self.used_descriptors = add(self.used_descriptors, n)?;
        if self.used_descriptors > self.descriptors {
            Err(error(
                Code::BudgetExceeded,
                "配方与模型/环境描述读取超过8MiB合计预算",
            ))
        } else {
            Ok(())
        }
    }
    fn snapshot(&mut self, s: &AssetResourceSnapshot) -> Result<(), Error> {
        self.descriptor(s.stats.descriptor_bytes_read)?;
        self.used_payloads = add(self.used_payloads, s.stats.unique_resource_bytes)?;
        self.read_payloads = add(self.read_payloads, s.stats.resource_bytes_read)?;
        if self.used_payloads > self.payloads {
            Err(error(
                Code::BudgetExceeded,
                "配方模型/环境载荷读取超过64MiB合计预算",
            ))
        } else {
            Ok(())
        }
    }
    fn limits(&self) -> SceneSnapshotLimits {
        SceneSnapshotLimits {
            max_author_bytes: self.descriptors.saturating_sub(self.used_descriptors),
            max_descriptor_bytes: self.descriptors.saturating_sub(self.used_descriptors),
            max_resource_bytes: self.payloads.saturating_sub(self.used_payloads),
            ..Default::default()
        }
    }
}
fn current(
    session: &ProjectSessionHandle,
    r: &RecipeInputRequest,
    context: &OperationContext,
    model_preview: bool,
) -> Result<ResourceCatalog, Error> {
    check(context)?;
    let e = session.current_explorer_snapshot()?;
    if session.manifest().project_id != r.project || e.project_id != r.project {
        return Err(error(Code::InvalidTarget, "配方项目/会话身份不匹配"));
    }
    if e.generation != r.project_revision.value() || session.author_cursor()? != r.author_cursor {
        return Err(error(Code::RevisionConflict, "配方PR或作者cursor已改变"));
    }
    session.authorize_asset_views(r.project, &[r.asset], r.project_revision)?;
    let catalog = session.current_catalog()?;
    if catalog.project_id != r.project
        || catalog.assets.get(&r.asset).is_none_or(|a| {
            a.kind
                != if model_preview {
                    AssetKind::Model
                } else {
                    scene_editor::render_recipe_asset_kind()
                }
        })
    {
        return Err(error(Code::InvalidTarget, "真实Recipe资源类型/项目不匹配"));
    }
    Ok(catalog)
}
async fn author(
    session: &ProjectSessionHandle,
    r: &RecipeInputRequest,
    budget: &mut ReadBudget,
    context: &OperationContext,
    model_preview: bool,
) -> Result<ProjectAuthorDocument, Error> {
    check(context)?;
    let a = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: r.project,
                asset: r.asset,
                expected_project_revision: r.project_revision,
                max_bytes: (if model_preview {
                    DESCRIPTORS
                } else {
                    MAX_RENDER_RECIPE_BYTES as u64
                })
                .min(budget.descriptors.saturating_sub(budget.used_descriptors)),
            },
            context.clone(),
        )
        .await?;
    budget.descriptor(a.document.bytes.len() as u64)?;
    if a.project != r.project
        || a.asset != r.asset
        || a.project_revision != r.project_revision
        || a.document.revision != r.author_revision
        || (!model_preview && a.document.domain != RENDER_RECIPE_SCHEMA)
    {
        return Err(error(
            Code::RevisionConflict,
            "Recipe完整作者身份/版本已改变",
        ));
    }
    if model_preview {
        let asset = AssetDocument::decode(&a.document.bytes).map_err(invalid)?;
        let AssetData::Model(model) = asset.data else {
            return Err(error(
                Code::Unsupported,
                "光追仅支持 Mesh 模型的静止或暂停节点姿态",
            ));
        };
        if a.document.dirty {
            return Err(error(
                Code::Unsupported,
                "光追仅消费已保存模型，未保存作者修改保持原样",
            ));
        }
        if model.skinning.is_some() {
            return Err(error(
                Code::Unsupported,
                "当前光追尚不支持蒙皮冻结几何；节点动画暂停帧可光追",
            ));
        }
    } else {
        RenderRecipeAsset::decode(&a.document.bytes).map_err(invalid)?;
    }
    Ok(a)
}
fn resolve(
    catalog: &ResourceCatalog,
    reference: AssetRef,
    kind: AssetKind,
) -> Result<ResourceVersion, Error> {
    let a = catalog
        .assets
        .get(&reference.asset)
        .filter(|a| a.id == reference.asset && a.kind == kind)
        .ok_or_else(|| error(Code::InvalidTarget, "配方依赖不存在或类型不匹配"))?;
    let revision = reference.revision.or(a.current_revision).ok_or_else(|| {
        error(
            Code::Unsupported,
            "配方预览首切片不消费未发布依赖；请先保存",
        )
    })?;
    if catalog
        .revisions
        .get(&revision)
        .is_none_or(|v| v.id != revision || v.asset_id != reference.asset)
    {
        return Err(error(
            Code::InvalidTarget,
            "配方依赖精确pin owner不匹配；不会回退current",
        ));
    }
    Ok(ResourceVersion {
        asset: reference.asset,
        revision,
    })
}
fn content(catalog: &ResourceCatalog, v: ResourceVersion) -> Result<BlobId, Error> {
    let record = catalog
        .revisions
        .get(&v.revision)
        .filter(|r| r.asset_id == v.asset)
        .ok_or_else(|| error(Code::InvalidTarget, "依赖版本owner不匹配"))?;
    let mut content = record.blobs.iter().filter(|b| b.role == "content");
    let hash = content
        .next()
        .ok_or_else(|| invalid("依赖没有真实content manifest"))?
        .blob;
    if content.next().is_some() {
        return Err(invalid("依赖有多个content manifest"));
    }
    Ok(hash)
}
async fn floating_clean(
    session: &ProjectSessionHandle,
    r: &RecipeInputRequest,
    v: ResourceVersion,
    budget: &mut ReadBudget,
    context: &OperationContext,
) -> Result<(), Error> {
    check(context)?;
    let a = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: r.project,
                asset: v.asset,
                expected_project_revision: r.project_revision,
                max_bytes: budget.descriptors.saturating_sub(budget.used_descriptors),
            },
            context.clone(),
        )
        .await?;
    budget.descriptor(a.document.bytes.len() as u64)?;
    if a.project != r.project
        || a.asset != v.asset
        || a.project_revision != r.project_revision
        || a.saved_revision != Some(v.revision)
    {
        return Err(error(
            Code::RevisionConflict,
            "浮动依赖保存版/作者身份已改变",
        ));
    }
    if a.document.dirty {
        return Err(error(
            Code::Unsupported,
            "浮动模型/材质/纹理依赖有未保存作者修改；本预览仅消费保存版，作者状态保持",
        ));
    }
    Ok(())
}

fn cover_managed_source_phase(
    cache: &ResourceCache,
    managed: &mut Option<(&mut ManagedSourceReceipt, u64)>,
    source_phase_peak: u64,
) -> Result<Option<ManagedCacheScope>, Error> {
    let Some((entry, reserved)) = managed.as_mut() else {
        return Ok(None);
    };
    let cache_bytes = cache
        .settled_residency_upper_bytes()
        .map_err(editor_resources::into_project_error)?;
    let total = add(add(source_phase_peak, cache_bytes)?, *reserved)?;
    let scope = cache.managed_scope().ok_or_else(|| {
        error(
            Code::BudgetExceeded,
            "strict source cache lost its managed admission scope",
        )
    })?;
    let fixed = scope
        .snapshot()
        .map_err(|e| error(Code::BudgetExceeded, e.to_string()))?
        .control_reserve_bytes;
    let amount = total.checked_sub(fixed).ok_or_else(|| {
        error(
            Code::BudgetExceeded,
            "strict source total did not include domain control",
        )
    })?;
    if entry.is_active() {
        cache
            .cover_managed_with(entry, amount)
            .map(Some)
            .map_err(|e| error(Code::BudgetExceeded, e.to_string()))
    } else {
        scope
            .grow_cover(amount)
            .map_err(|e| error(Code::BudgetExceeded, e.to_string()))?;
        Ok(Some(scope))
    }
}

/// Freeze a derived candidate on the true author basis. Kind/lease/generation are
/// not permission inputs. Host must still check them before installing the result.
pub async fn freeze_recipe_input(
    session: &ProjectSessionHandle,
    request: RecipeInputRequest,
    context: OperationContext,
    cache: Arc<ResourceCache>,
    previous: Option<&FrozenRecipeInput>,
) -> Result<FrozenRecipeInput, Error> {
    freeze_recipe_input_impl(
        session, request, context, cache, previous, None, false, 0, None,
    )
    .await
}
/// Disposable model viewport candidate. The true author baseline is the Model itself;
/// no Recipe asset or author document is manufactured or persisted.
#[cfg(feature = "pathtrace")]
pub(crate) async fn freeze_model_preview_input(
    session: &ProjectSessionHandle,
    request: RecipeInputRequest,
    context: OperationContext,
    cache: Arc<ResourceCache>,
    additional_front_bytes: u64,
    raster_keepalive: Option<Arc<AssetResourceSnapshot>>,
) -> Result<FrozenRecipeInput, Error> {
    if !matches!(request.definition.source, RecipeSource::Model { model } if model.asset == request.asset)
    {
        return Err(error(
            Code::InvalidTarget,
            "模型光追来源与真实作者身份不匹配",
        ));
    }
    freeze_recipe_input_impl(
        session,
        request,
        context,
        cache,
        None,
        None,
        true,
        additional_front_bytes,
        raster_keepalive,
    )
    .await
}
/// Same resolver and authority path, with an existing private CLI admission owner.
/// Read/catalog/descriptor bounds remain explicitly incomplete; only known typed
/// cache/source preparation phases are covered before their producers allocate.
#[cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
pub(crate) async fn freeze_recipe_input_with_managed_source(
    session: &ProjectSessionHandle,
    request: RecipeInputRequest,
    context: OperationContext,
    cache: Arc<ResourceCache>,
    previous: Option<&FrozenRecipeInput>,
    entry: &mut ManagedSourceReceipt,
    phase_reserved_bytes: u64,
) -> Result<FrozenRecipeInput, Error> {
    freeze_recipe_input_impl(
        session,
        request,
        context,
        cache,
        previous,
        Some((entry, phase_reserved_bytes)),
        false,
        0,
        None,
    )
    .await
}
async fn freeze_recipe_input_impl(
    session: &ProjectSessionHandle,
    request: RecipeInputRequest,
    context: OperationContext,
    cache: Arc<ResourceCache>,
    previous: Option<&FrozenRecipeInput>,
    mut managed: Option<(&mut ManagedSourceReceipt, u64)>,
    model_preview: bool,
    additional_front_bytes: u64,
    raster_keepalive: Option<Arc<AssetResourceSnapshot>>,
) -> Result<FrozenRecipeInput, Error> {
    request.definition.validate().map_err(invalid)?;
    let initial = current(session, &request, &context, model_preview)?;
    let mut budget = ReadBudget::new(&context);
    let a = author(session, &request, &mut budget, &context, model_preview).await?;
    let key = RecipeInputAuthorKey {
        project: request.project,
        asset: request.asset,
        project_revision: request.project_revision,
        author_revision: request.author_revision,
        author_cursor: request.author_cursor,
        saved_revision: a.saved_revision,
        dirty: a.document.dirty,
        content_hash: BlobId::for_bytes(&a.document.bytes),
    };
    drop(a); // Do not keep author JSON throughout dependency/preparation work.
    let source = match request.definition.source {
        RecipeSource::Model { model } => model,
        RecipeSource::None => {
            return Err(error(
                Code::Unsupported,
                "配方来源未绑定：作者数据合法，预览不可运行",
            ));
        }
    };
    let root = resolve(&initial, source, AssetKind::Model)?;
    if raster_keepalive.as_ref().is_some_and(|snapshot| {
        snapshot.project != request.project
            || snapshot.project_revision != request.project_revision
            || snapshot.root != root
    }) {
        return Err(error(
            Code::RevisionConflict,
            "模型光追 raster 共存来源身份已改变",
        ));
    }
    let prior = previous.filter(|p| {
        session_matches(&p.session, session)
            && p.cache.upgrade().is_some_and(|c| Arc::ptr_eq(&c, &cache))
            && p.key.project == request.project
    });
    let mut floating = BTreeMap::new();
    if source.revision.is_none() {
        floating_clean(session, &request, root, &mut budget, &context).await?;
        floating.insert(root.asset, root);
    }
    let model_request = SceneSnapshotRequest {
        project: request.project,
        revision: request.project_revision,
        limits: budget.limits(),
        context: context.clone(),
    };
    let previous_model = prior
        .filter(|p| p.model.root == root)
        .map(|p| p.model.as_ref())
        .or_else(|| raster_keepalive.as_deref());
    let (model, frozen_hashes) = if session.document_session().is_some() {
        let (snapshot, hashes) =
            crate::project_controller::document_project::saved_asset_snapshot_with_hashes(
                session.as_ref(),
                root,
                AssetKind::Model,
                model_request,
                previous_model,
                cell_3d::display::ResourceDemand::FULL,
                Some(cache.clone()),
            )
            .await?;
        (Arc::new(snapshot), Some(hashes))
    } else {
        (
            Arc::new(
                AssetResourceSnapshot::load_with_cache(
                    session.as_ref(),
                    root,
                    AssetKind::Model,
                    model_request,
                    previous_model,
                    cell_3d::display::ResourceDemand::FULL,
                    Some(cache.clone()),
                )
                .await?,
            ),
            None,
        )
    };
    budget.snapshot(&model)?;
    floating.extend(model.current_versions.iter().map(|(a, v)| (*a, *v)));
    let mut env = None;
    let mut env_proof = None;
    let provenance = match request.definition.environment {
        RecipeEnvironment::None => RecipeEnvironmentProvenance::Black,
        RecipeEnvironment::Builtin {
            profile: RecipeBuiltinEnvironment::NeutralStudio,
        } => RecipeEnvironmentProvenance::BuiltinNeutral,
        RecipeEnvironment::Texture { texture, .. } => {
            let version = resolve(&initial, texture, AssetKind::Texture)?;
            if texture.revision.is_none() {
                floating.insert(version.asset, version);
            }
            let snapshot = Arc::new(
                AssetResourceSnapshot::load_texture(
                    session.as_ref(),
                    version,
                    SceneSnapshotRequest {
                        project: request.project,
                        revision: request.project_revision,
                        limits: budget.limits(),
                        context: context.clone(),
                    },
                    prior
                        .and_then(|p| p.environment.as_ref())
                        .filter(|p| p.root == version)
                        .map(AsRef::as_ref),
                    TextureSnapshotDemand::Pixels,
                    Some(cache.clone()),
                )
                .await?,
            );
            budget.snapshot(&snapshot)?;
            let t = snapshot
                .textures
                .get(&version)
                .ok_or_else(|| invalid("环境Texture根缺失"))?;
            let proof = snapshot
                .prepared
                .mips(version, t)
                .ok_or_else(|| invalid("环境缺少shared-cache sealed像素证明"))?;
            let signature = RecipeEnvironmentProvenance::Texture {
                version,
                content_hash: content(&initial, version)?,
                mip_fingerprint: proof.fingerprint(),
            };
            env = Some(snapshot);
            env_proof = Some(proof);
            signature
        }
    };
    // Every floating dependency, including Material/Texture children of a pinned
    // Model, must be clean. Never silently call a dirty author's saved body current.
    for v in floating.values() {
        if source.revision.is_none() && *v == root {
            continue;
        }
        floating_clean(session, &request, *v, &mut budget, &context).await?;
    }
    let mut sources = BTreeMap::new();
    for s in std::iter::once(model.as_ref()).chain(env.as_deref()) {
        for v in s
            .models
            .keys()
            .chain(s.materials.keys())
            .chain(s.textures.keys())
        {
            let hash = frozen_hashes
                .as_ref()
                .and_then(|hashes| hashes.get(v).copied())
                .map(Ok)
                .unwrap_or_else(|| content(&initial, *v))?;
            sources.insert(*v, hash);
        }
    }
    let assets: Vec<_> = std::iter::once(request.asset)
        .chain(sources.keys().map(|v| v.asset))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    session.authorize_asset_views(request.project, &assets, request.project_revision)?;
    let mut layout = Layout::default();
    layout.meta(
        size_of::<FrozenRecipeInput>() as u64 + definition_layout(&request.definition) + ARC,
    )?;
    layout.meta(
        sources.len() as u64
            * (16 * size_of::<(ResourceVersion, BlobId)>() as u64 + 32 * size_of::<usize>() as u64),
    )?;
    layout.meta(2 * ARC + assets.len() as u64 * size_of::<AssetId>() as u64)?;
    layout.snapshot(&model)?;
    if let Some(s) = &env {
        layout.snapshot(s)?;
    }
    if let Some(raster) = &raster_keepalive {
        // Exact Arc allocations only: different owners with equal hashes still
        // count separately. Keep this owner in the sealed input for its lifetime.
        layout.snapshot(raster)?;
    }
    let owned_before_prepared = layout.total()?;
    // Both previous front and fresh candidate can be alive during replacement.
    // Shared exact Arcs count once, different allocations never dedup by asset/hash.
    if let Some(p) = previous {
        layout
            .meta(size_of::<FrozenRecipeInput>() as u64 + definition_layout(&p.definition) + ARC)?;
        layout.meta(
            p.sources.len() as u64
                * (16 * size_of::<(ResourceVersion, BlobId)>() as u64
                    + 32 * size_of::<usize>() as u64),
        )?;
        layout.meta(2 * ARC + p.authorized_assets.len() as u64 * size_of::<AssetId>() as u64)?;
        layout.snapshot(&p.model)?;
        if let Some(s) = &p.environment {
            layout.snapshot(s)?;
        }
        layout.prepared(&p.prepared)?;
    }
    let mut stats = RecipeInputStatistics {
        descriptor_bytes: budget.used_descriptors,
        payload_bytes_read: budget.read_payloads,
        retained_payload_bytes: layout.payload,
        retained_decoded_bytes: layout.decoded,
        ..Default::default()
    };
    let total = add(layout.total()?, additional_front_bytes)?;
    let model_constant_environment = model_preview
        && matches!(
            &provenance,
            RecipeEnvironmentProvenance::Black | RecipeEnvironmentProvenance::BuiltinNeutral
        );
    let aggregate_limit = if model_constant_environment {
        #[cfg(feature = "pathtrace")]
        {
            crate::trace_recipe_input::MAX_MANAGED_CPU
        }
        #[cfg(not(feature = "pathtrace"))]
        {
            return Err(error(Code::Unsupported, "模型光追功能未包含在当前应用"));
        }
    } else {
        add(
            EnvironmentPrepareLimits::default().max_source_bytes,
            PreparedEnvironment::managed_peak_bytes() as u64,
        )?
    };
    let can_reuse = prior.filter(|p| p.provenance == provenance);
    let prepared = if let Some(p) = can_reuse {
        stats.reused_prepared_environment = true;
        p.prepared.clone()
    } else if let Some(proof) = &env_proof {
        let extras = total
            .checked_sub(proof.retained_bytes())
            .ok_or_else(|| invalid("环境proof驻留计账不一致"))?;
        let residency = EnvironmentTextureResidency {
            additional_host_bytes: extras,
        };
        let estimate = estimate_raster_environment_texture(proof, Default::default(), residency)
            .map_err(|e| {
                error(
                    Code::Unsupported,
                    format!("配方模型/环境共存准备不可用：{e}"),
                )
            })?;
        cover_managed_source_phase(&cache, &mut managed, estimate.managed_peak_bytes)?;
        stats.environment_preparation_peak_bytes = estimate.managed_peak_bytes;
        stats.prefilter_runs = 1;
        Arc::new(
            prepare_environment_from_texture(
                proof,
                Default::default(),
                residency,
                estimate.managed_peak_bytes,
                &|| context.cancellation.is_cancelled(),
            )
            .map_err(|e| {
                error(
                    if context.cancellation.is_cancelled() {
                        Code::Cancelled
                    } else {
                        Code::Unsupported
                    },
                    e.to_string(),
                )
            })?,
        )
    } else {
        let peak = add(total, PreparedEnvironment::managed_peak_bytes() as u64)?;
        if peak > aggregate_limit {
            return Err(error(
                if model_preview {
                    Code::BudgetExceeded
                } else {
                    Code::Unsupported
                },
                format!(
                    "模型/旧front与常量环境准备共存 {} bytes 超过 {} bytes（source={} caller={}）",
                    peak,
                    aggregate_limit,
                    layout.total()?,
                    additional_front_bytes
                ),
            ));
        }
        cover_managed_source_phase(&cache, &mut managed, peak)?;
        stats.environment_preparation_peak_bytes = peak;
        stats.prefilter_runs = 1;
        let color = if provenance == RecipeEnvironmentProvenance::Black {
            [0.; 3]
        } else {
            RecipeBuiltinEnvironment::NeutralStudio.constant_radiance()
        };
        Arc::new(
            PreparedEnvironment::prepare(1, 1, &[color], Default::default(), &|| {
                context.cancellation.is_cancelled()
            })
            .map_err(|e| {
                error(
                    if context.cancellation.is_cancelled() {
                        Code::Cancelled
                    } else {
                        Code::Unsupported
                    },
                    e.to_string(),
                )
            })?,
        )
    };
    layout.prepared(&prepared)?;
    stats.retained_layout_upper_bytes = layout.total()?;
    let owned_layout_upper_bytes = add(
        owned_before_prepared,
        prepared.retained_layout_bytes() as u64 + ARC,
    )?;
    let front_overlap_upper_bytes = stats
        .retained_layout_upper_bytes
        .saturating_sub(owned_layout_upper_bytes);
    if add(stats.retained_layout_upper_bytes, additional_front_bytes)? > aggregate_limit {
        return Err(error(
            Code::Unsupported,
            "配方完整输入/旧front驻留超过原Raster限额",
        ));
    }
    let final_catalog = current(session, &request, &context, model_preview)?;
    for (v, hash) in &sources {
        if frozen_hashes
            .as_ref()
            .is_some_and(|hashes| hashes.contains_key(v))
            && !final_catalog.revisions.contains_key(&v.revision)
        {
            if final_catalog
                .assets
                .get(&v.asset)
                .and_then(|a| a.current_revision)
                != Some(v.revision)
            {
                return Err(error(Code::RevisionConflict, "依赖完整保存版已改变"));
            }
        } else if content(&final_catalog, *v)? != *hash {
            return Err(error(Code::RevisionConflict, "依赖完整保存版content已改变"));
        }
    }
    for v in floating.values() {
        let Some(asset_entry) = final_catalog.assets.get(&v.asset) else {
            return Err(error(Code::RevisionConflict, "浮动依赖资产已不存在"));
        };
        if frozen_hashes
            .as_ref()
            .is_some_and(|hashes| hashes.contains_key(v))
            && !final_catalog.revisions.contains_key(&v.revision)
        {
            if asset_entry.current_revision != Some(v.revision) {
                return Err(error(Code::RevisionConflict, "浮动依赖current保存版已改变"));
            }
        } else if resolve(
            &final_catalog,
            AssetRef {
                asset: v.asset,
                revision: None,
            },
            asset_entry.kind.clone(),
        )? != *v
        {
            return Err(error(Code::RevisionConflict, "浮动依赖current保存版已改变"));
        }
    }
    session.authorize_asset_views(request.project, &assets, request.project_revision)?;
    let end = author(session, &request, &mut budget, &context, model_preview).await?;
    if end.saved_revision != key.saved_revision
        || end.document.dirty != key.dirty
        || BlobId::for_bytes(&end.document.bytes) != key.content_hash
    {
        return Err(error(
            Code::RevisionConflict,
            "Recipe作者正文/完整保存状态已改变",
        ));
    }
    current(session, &request, &context, model_preview)?;
    check(&context)?;
    stats.descriptor_bytes = budget.used_descriptors;
    let managed_scope =
        cover_managed_source_phase(&cache, &mut managed, stats.retained_layout_upper_bytes)?;
    Ok(FrozenRecipeInput {
        session: weak_session(session),
        cache: Arc::downgrade(&cache),
        key,
        definition: Arc::new(request.definition),
        model,
        environment: env,
        provenance,
        sources: Arc::new(sources),
        authorized_assets: Arc::from(assets),
        prepared,
        stats,
        owned_layout_upper_bytes,
        front_overlap_upper_bytes,
        model_pose: None,
        raster_keepalive,
        managed_scope,
    })
}

/// Small-definition fast path on the exact sealed baseline. Host must provide
/// its current cached author key, not infer it from last-good preview data.
/// Does synchronous bound authorization and PR/cursor checks only: no author
/// body/catalog/blob reads, payload hashes, decodes or prefilter work.
pub fn derive_recipe_input(
    session: &ProjectSessionHandle,
    current_author_key: &RecipeInputAuthorKey,
    definition: Arc<AuthorRecipeDefinition>,
    cache: &Arc<ResourceCache>,
    previous: &FrozenRecipeInput,
    context: &OperationContext,
) -> Result<FrozenRecipeInput, Error> {
    check(context)?;
    definition.validate().map_err(invalid)?;
    if !session_matches(&previous.session, session)
        || previous
            .cache
            .upgrade()
            .is_none_or(|c| !Arc::ptr_eq(&c, cache))
        || &previous.key != current_author_key
    {
        return Err(error(
            Code::RevisionConflict,
            "配方快速派生的完整作者/Session/Cache资格已改变",
        ));
    }
    if previous.definition.source != definition.source
        || previous.definition.environment != definition.environment
    {
        return Err(error(
            Code::Unsupported,
            "配方依赖引用已改变，必须重新冻结读取",
        ));
    }
    let current = session.current_explorer_snapshot()?;
    if current.project_id != previous.key.project
        || session.manifest().project_id != previous.key.project
        || current.generation != previous.key.project_revision.value()
        || session.author_cursor()? != previous.key.author_cursor
    {
        return Err(error(
            Code::RevisionConflict,
            "配方快速派生PR/cursor不再当前",
        ));
    }
    // Source identities are immutable published versions on this unchanged
    // PR/cursor. A fresh bound permission check is still mandatory on every hit.
    session.authorize_asset_views(
        previous.key.project,
        &previous.authorized_assets,
        previous.key.project_revision,
    )?;
    let new_definition_bytes = add(definition_layout(&definition), ARC)?;
    context.check(new_definition_bytes).map_err(|e| {
        error(
            if context.cancellation.is_cancelled() {
                Code::Cancelled
            } else {
                Code::BudgetExceeded
            },
            e.to_string(),
        )
    })?;
    let owned_layout_upper_bytes = add(
        previous
            .owned_layout_upper_bytes
            .checked_sub(definition_layout(&previous.definition) + ARC)
            .ok_or_else(|| invalid("派生输入布局基数不一致"))?,
        new_definition_bytes,
    )?;
    let overlap = add(
        previous.front_overlap_upper_bytes,
        add(
            size_of::<FrozenRecipeInput>() as u64,
            definition_layout(&previous.definition) + ARC,
        )?,
    )?;
    let peak = add(owned_layout_upper_bytes, overlap)?;
    let ceiling = add(
        EnvironmentPrepareLimits::default().max_source_bytes,
        PreparedEnvironment::managed_peak_bytes() as u64,
    )?;
    if peak > ceiling {
        return Err(error(
            Code::Unsupported,
            "配方小候选/旧front共存超过原Raster输入预算",
        ));
    }
    check(context)?;
    if session.author_cursor()? != previous.key.author_cursor
        || session.current_explorer_snapshot()?.generation != previous.key.project_revision.value()
    {
        return Err(error(
            Code::RevisionConflict,
            "快速派生授权期间作者资格改变",
        ));
    }
    let stats = RecipeInputStatistics {
        retained_layout_upper_bytes: peak,
        retained_payload_bytes: previous.stats.retained_payload_bytes,
        retained_decoded_bytes: previous.stats.retained_decoded_bytes,
        reused_prepared_environment: true,
        ..Default::default()
    };
    Ok(FrozenRecipeInput {
        session: weak_session(session),
        cache: Arc::downgrade(cache),
        key: previous.key.clone(),
        definition,
        model: previous.model.clone(),
        environment: previous.environment.clone(),
        provenance: previous.provenance.clone(),
        sources: previous.sources.clone(),
        authorized_assets: previous.authorized_assets.clone(),
        prepared: previous.prepared.clone(),
        stats,
        managed_scope: previous.managed_scope.clone(),
        owned_layout_upper_bytes,
        front_overlap_upper_bytes: previous.front_overlap_upper_bytes,
        model_pose: previous.model_pose,
        raster_keepalive: previous.raster_keepalive.clone(),
    })
}

/// Retained imported clips are additional raster source owners outside the Trace input.
#[cfg(feature = "pathtrace")]
pub(crate) fn model_preview_animations_upper_bytes(
    animations: &Vec<asset_preview::model_data::ModelPreviewAnimation>,
) -> Result<u64, Error> {
    let mut n = vec_bytes(animations);
    let mut seen = BTreeSet::new();
    for animation in animations {
        if !seen.insert(Arc::as_ptr(&animation.clip) as usize) {
            continue;
        }
        let clip = &animation.clip.clip;
        n = add(
            n,
            size_of::<cell_3d::animation::AnimationAsset>() as u64
                + ARC
                + clip.name.capacity() as u64
                + vec_bytes(&clip.tracks),
        )?;
        for track in &clip.tracks {
            n = add(n, track.node.heap_capacity_bytes() as u64)?;
            for channel in [&track.translation, &track.rotation, &track.scale]
                .into_iter()
                .flatten()
            {
                n = add(
                    n,
                    vec_bytes(&channel.times)
                        + vec_bytes(&channel.values)
                        + channel.in_tangents.as_ref().map_or(0, vec_bytes)
                        + channel.out_tangents.as_ref().map_or(0, vec_bytes),
                )?;
            }
        }
    }
    Ok(n)
}

/// Host-only pose derivation from the already authorized imported clip. This replaces
/// only a private snapshot owner; it never inserts the sampled descriptor into a cache.
#[cfg(feature = "pathtrace")]
pub(crate) fn derive_model_preview_pose(
    mut source: FrozenRecipeInput,
    animation: Option<&asset_preview::model_data::ModelPreviewAnimation>,
    pose: &asset_preview::model_data::ModelTracePose,
    session: &ProjectSessionHandle,
    context: &OperationContext,
    additional_front_bytes: u64,
) -> Result<FrozenRecipeInput, Error> {
    check(context)?;
    if animation.is_none() && pose.hidden_nodes.is_empty() {
        return Ok(source);
    }
    if !source.belongs_to_session(session) || session.author_cursor()? != source.key.author_cursor {
        return Err(error(
            Code::RevisionConflict,
            "暂停姿态所属会话或作者状态已改变",
        ));
    }
    let animation_source = if let Some(animation) = animation {
        if !pose.time.is_finite() || pose.time < 0. || pose.time > animation.clip.clip.duration {
            return Err(error(
                Code::InvalidRequest,
                "动画暂停时刻必须在当前片段范围内",
            ));
        }
        let catalog = session.current_catalog()?;
        if catalog.project_id != source.key.project
            || catalog
                .assets
                .get(&animation.version.asset)
                .is_none_or(|a| a.kind != AssetKind::Animation)
        {
            return Err(error(
                Code::InvalidTarget,
                "暂停姿态动画来源类型或项目不匹配",
            ));
        }
        session.authorize_asset_views(
            source.key.project,
            &[animation.version.asset],
            source.key.project_revision,
        )?;
        Some((animation.version, content(&catalog, animation.version)?))
    } else {
        None
    };
    let root = source.model.root;
    let model = source
        .model
        .models
        .get(&root)
        .ok_or_else(|| invalid("暂停姿态缺模型来源"))?;
    if model.skinning.is_some() {
        return Err(error(
            Code::Unsupported,
            "当前光追尚不支持蒙皮冻结几何；节点动画暂停帧可光追",
        ));
    }
    let mut layout = Layout::default();
    layout.snapshot(&source.model)?;
    // Snapshot map/control metadata plus a cloned descriptor are conservative;
    // sealed geometry and texture payloads remain exact shared owners.
    let derived_upper = add(
        layout.metadata,
        add(
            4096,
            (source.sources.len() as u64 + source.authorized_assets.len() as u64 + 1) * 512,
        )?,
    )?;
    let scratch = add(
        model.nodes.len() as u64 * 256,
        animation
            .into_iter()
            .flat_map(|a| a.clip.clip.tracks.iter())
            .map(|track| 512 + track.node.heap_capacity_bytes() as u64)
            .sum(),
    )?;
    let peak = add(
        add(
            add(
                source.stats.retained_layout_upper_bytes,
                additional_front_bytes,
            )?,
            derived_upper,
        )?,
        scratch,
    )?;
    if peak > crate::trace_recipe_input::MAX_MANAGED_CPU {
        return Err(error(
            Code::BudgetExceeded,
            "暂停姿态副本与取样超过模型光追 CPU 预算",
        ));
    }
    check(context)?;
    let mut posed = model.as_ref().clone();
    if let Some(animation) = animation {
        animation
            .clip
            .clip
            .apply_model_pose(&mut posed, pose.time)
            .map_err(invalid)?;
    }
    if !pose.hidden_nodes.is_empty() {
        asset_preview::model_data::apply_model_visibility(&mut posed, model, &pose.hidden_nodes);
    }
    check(context)?;
    let mut snapshot = source.model.as_ref().clone();
    snapshot.models.insert(root, Arc::new(posed));
    source.model = Arc::new(snapshot);
    if let Some((version, hash)) = animation_source {
        let mut sources = source.sources.as_ref().clone();
        sources.insert(version, hash);
        source.sources = Arc::new(sources);
        let mut assets = source.authorized_assets.to_vec();
        if !assets.contains(&version.asset) {
            assets.push(version.asset);
        }
        source.authorized_assets = Arc::from(assets);
        source.model_pose = Some((version, pose.time.to_bits()));
    }
    source.stats.retained_layout_upper_bytes =
        add(source.stats.retained_layout_upper_bytes, derived_upper)?;
    source.owned_layout_upper_bytes = add(source.owned_layout_upper_bytes, derived_upper)?;
    if session.author_cursor()? != source.key.author_cursor {
        return Err(error(Code::RevisionConflict, "暂停姿态期间作者状态已改变"));
    }
    session.authorize_asset_views(
        source.key.project,
        source.view_asset_ids(),
        source.key.project_revision,
    )?;
    check(context)?;
    Ok(source)
}

#[cfg(feature = "pathtrace")]
pub(crate) fn model_preview_control_upper_bytes(
    animations: &Vec<asset_preview::model_data::ModelPreviewAnimation>,
    pose: &asset_preview::model_data::ModelTracePose,
    environment: Option<&asset_preview::model_lighting::ModelEnvironment>,
) -> Result<u64, Error> {
    let base = add(
        model_preview_animations_upper_bytes(animations)?,
        size_of::<asset_preview::model_data::ModelPreviewData>() as u64 + ARC,
    )?;
    let base = if let Some(env) = environment {
        add(base, env.retained_bytes() as u64)?
    } else {
        base
    };
    // The tab and reader share the visibility set; allow for B-tree node slack
    // as well as each stable ID's heap-owned text.
    pose.hidden_nodes.iter().try_fold(base, |bytes, node| {
        add(bytes, 256 + node.heap_capacity_bytes() as u64)
    })
}

// Direct public capacities plus conservative metadata allowances. Cache itself,
// allocator/RSS and provider/catalog scratch are separately bounded services;
// this is candidate+previous retained layout and the subsequent prefilter phase.
#[derive(Default)]
struct Layout {
    seen: BTreeSet<(u8, usize)>,
    payload: u64,
    decoded: u64,
    metadata: u64,
}
impl Layout {
    fn total(&self) -> Result<u64, Error> {
        add(add(self.payload, self.decoded)?, self.metadata)
    }
    fn meta(&mut self, n: u64) -> Result<(), Error> {
        self.metadata = add(self.metadata, n)?;
        Ok(())
    }
    fn snapshot(&mut self, s: &Arc<AssetResourceSnapshot>) -> Result<(), Error> {
        if !self.seen.insert((0, Arc::as_ptr(s) as usize)) {
            return Ok(());
        }
        self.meta(size_of::<AssetResourceSnapshot>() as u64 + ARC)?;
        let entries = s.models.len()
            + s.materials.len()
            + s.textures.len()
            + s.blocks.len()
            + s.current_versions.len();
        // Conservative map spare/control allowance, not a std allocator claim.
        self.meta(
            entries as u64
                * (16 * size_of::<(ResourceVersion, usize)>() as u64
                    + 32 * size_of::<usize>() as u64),
        )?;
        for b in s.blocks.values() {
            if self.seen.insert((1, Arc::as_ptr(b) as *const u8 as usize)) {
                self.payload = add(self.payload, b.len() as u64)?;
                self.meta(ARC)?;
            }
        }
        for (version, m) in &s.models {
            if self.seen.insert((2, Arc::as_ptr(m) as usize)) {
                self.meta(model_layout(m)? + ARC)?;
            }
            for p in m.meshes.iter().flat_map(|m| &m.primitives) {
                self.meta(
                    16 * size_of::<(PrimitiveKey, usize)>() as u64
                        + 32 * size_of::<usize>() as u64
                        + p.id.heap_capacity_bytes() as u64,
                )?;
                let key = PrimitiveKey {
                    model: *version,
                    primitive: p.id.clone(),
                };
                let proof = s
                    .prepared
                    .primitive(&key, m)
                    .ok_or_else(|| invalid("Model缺shared-cache sealed geometry"))?;
                if self.seen.insert((5, Arc::as_ptr(&proof) as usize)) {
                    self.decoded = add(self.decoded, proof.retained_bytes())?;
                    self.meta(2 * ARC)?;
                }
            }
        }
        for m in s.materials.values() {
            if self.seen.insert((3, Arc::as_ptr(m) as usize)) {
                self.meta(
                    size_of::<MaterialAsset>() as u64
                        + ARC
                        + vec_bytes(&m.textures)
                        + m.textures
                            .iter()
                            .map(|t| t.id.heap_capacity_bytes() as u64)
                            .sum::<u64>(),
                )?;
            }
        }
        for (version, t) in &s.textures {
            self.meta(
                16 * size_of::<(ResourceVersion, usize)>() as u64 + 32 * size_of::<usize>() as u64,
            )?;
            if self.seen.insert((4, Arc::as_ptr(t) as usize)) {
                self.meta(texture_layout(t) + ARC)?;
            }
            let proof = s
                .prepared
                .mips(*version, t)
                .ok_or_else(|| invalid("Texture缺shared-cache sealed mips"))?;
            if self.seen.insert((6, Arc::as_ptr(&proof) as usize)) {
                self.decoded = add(self.decoded, proof.retained_bytes())?;
                self.meta(ARC * (proof.len() as u64 + 1))?;
            }
        }
        Ok(())
    }
    fn prepared(&mut self, p: &Arc<PreparedEnvironment>) -> Result<(), Error> {
        if self.seen.insert((7, Arc::as_ptr(p) as usize)) {
            self.meta(p.retained_layout_bytes() as u64 + ARC)?;
        }
        Ok(())
    }
}
fn vec_bytes<T>(v: &Vec<T>) -> u64 {
    v.capacity() as u64 * size_of::<T>() as u64
}
fn blocks(v: &Vec<DataBlock>) -> u64 {
    vec_bytes(v) + v.iter().map(|b| b.role.capacity() as u64).sum::<u64>()
}
fn stream(s: &TypedStream) -> u64 {
    vec_bytes(&s.chunks)
        + s.chunks
            .iter()
            .map(|c| c.role.capacity() as u64)
            .sum::<u64>()
}
fn texture_layout(t: &TextureAsset) -> u64 {
    size_of::<TextureAsset>() as u64
        + blocks(&t.blocks)
        + vec_bytes(&t.mips)
        + t.mips
            .iter()
            .map(|m| {
                vec_bytes(&m.chunks)
                    + m.chunks
                        .iter()
                        .map(|c| c.role.capacity() as u64)
                        .sum::<u64>()
            })
            .sum::<u64>()
}
fn model_layout(m: &ModelAsset) -> Result<u64, Error> {
    let mut n = size_of::<ModelAsset>() as u64
        + blocks(&m.blocks)
        + vec_bytes(&m.nodes)
        + vec_bytes(&m.meshes)
        + vec_bytes(&m.material_slots);
    for node in &m.nodes {
        n = add(
            n,
            node.id.heap_capacity_bytes() as u64
                + node.name.capacity() as u64
                + node
                    .parent
                    .as_ref()
                    .map_or(0, |i| i.heap_capacity_bytes() as u64)
                + node
                    .mesh
                    .as_ref()
                    .map_or(0, |i| i.heap_capacity_bytes() as u64),
        )?;
    }
    for mesh in &m.meshes {
        n = add(
            n,
            mesh.id.heap_capacity_bytes() as u64 + vec_bytes(&mesh.primitives),
        )?;
        for p in &mesh.primitives {
            n = add(
                n,
                p.id.heap_capacity_bytes() as u64
                    + p.material_slot
                        .as_ref()
                        .map_or(0, |i| i.heap_capacity_bytes() as u64)
                    + vec_bytes(&p.texcoords),
            )?;
            for s in std::iter::once(&p.positions)
                .chain(p.normals.iter())
                .chain(p.tangents.iter())
                .chain(p.colors.iter())
                .chain(p.joints.iter())
                .chain(p.weights.iter())
                .chain(p.texcoords.iter())
                .chain(std::iter::once(&p.indices))
            {
                n = add(n, stream(s))?;
            }
        }
    }
    for slot in &m.material_slots {
        n = add(n, slot.id.heap_capacity_bytes() as u64)?;
    }
    if let Some(l) = &m.lighting {
        n = add(n, vec_bytes(&l.lights) + vec_bytes(&l.bindings))?;
        for v in &l.lights {
            n = add(
                n,
                v.id.heap_capacity_bytes() as u64 + v.name.capacity() as u64,
            )?;
        }
        for v in &l.bindings {
            n = add(
                n,
                v.node.heap_capacity_bytes() as u64 + v.light.heap_capacity_bytes() as u64,
            )?;
        }
    }
    if let Some(s) = &m.skinning {
        n = add(
            n,
            s.skeleton.id.heap_capacity_bytes() as u64
                + vec_bytes(&s.skeleton.joints)
                + vec_bytes(&s.skeleton.parents)
                + vec_bytes(&s.skeleton.rest_pose)
                + vec_bytes(&s.bindings),
        )?;
        for j in &s.skeleton.joints {
            n = add(n, j.heap_capacity_bytes() as u64)?;
        }
        for b in &s.bindings {
            n = add(
                n,
                b.skeleton.heap_capacity_bytes() as u64
                    + vec_bytes(&b.joint_nodes)
                    + vec_bytes(&b.inverse_bind),
            )?;
            for j in &b.joint_nodes {
                n = add(n, j.heap_capacity_bytes() as u64)?;
            }
        }
    }
    Ok(n)
}
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "render_recipe_input_tests.rs"]
mod tests;

fn definition_layout(d: &AuthorRecipeDefinition) -> u64 {
    let mut n = size_of::<AuthorRecipeDefinition>() as u64;
    if let RecipeStage::Parts { recipe } = &d.settings.stage {
        n += vec_bytes(&recipe.parts);
    }
    if let RecipeLighting::Lights { recipe } = &d.settings.lighting {
        n += vec_bytes(&recipe.lights);
    }
    n
}
