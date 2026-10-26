//! 由 sealed 根/依赖 owner 校验资格的完整可丢弃材质候选。
use super::*;
use crate::material_inspector::MaterialDefinitionBaseline;
use scene_editor::{
    AuthorMaterialAnchor, AuthorMaterialRootKey, MaterialDefinitionEdit, MaterialDraftDependencies,
};

#[derive(Clone, Debug, PartialEq)]
/// 完整材质草稿的只读候选，保存原基线、来源键、选项和候选代际。
pub struct MaterialDefinitionPreviewCandidate {
    pub baseline: MaterialDefinitionBaseline,
    pub definition: MaterialDefinitionEdit,
    pub source_key: Option<AuthorMaterialSourceKey>,
    pub options_generation: u64,
    pub generation: u64,
    pub kind: MaterialPreviewSourceKind,
}
#[derive(Clone, Debug)]
/// 将完整候选绑定到 sealed 作者根及依赖 owner 的临时渲染资格，不拥有写入权。
pub struct QualifiedMaterialDraft {
    anchor: Weak<AuthorMaterialAnchor>,
    dependencies: Weak<MaterialDraftDependencies>,
    author: Option<Weak<AuthorMaterialResourceSnapshot>>,
    root: AuthorMaterialRootKey,
    candidate: MaterialDefinitionPreviewCandidate,
    metadata: Arc<MaterialAsset>,
}
impl QualifiedMaterialDraft {
    /// 不执行 Project I/O 或正文/模型/像素哈希即可校验类型化候选。
    /// Begin 捕获 SourceKey 时，`baseline_author` 必须是原完整 owner；
    /// Begin 键为 None 时不能在此补用后来 Author proof。
    pub fn new(
        anchor: &Arc<AuthorMaterialAnchor>,
        dependencies: &Arc<MaterialDraftDependencies>,
        candidate: &MaterialDefinitionPreviewCandidate,
        baseline_author: Option<&Arc<AuthorMaterialResourceSnapshot>>,
    ) -> Result<Self, String> {
        let baseline = &candidate.baseline;
        let version = baseline.version;
        let root = AuthorMaterialRootKey {
            project: version.project,
            project_revision: version.project_revision,
            author_cursor: baseline.author_cursor,
            asset: version.asset,
            author_revision: version.author_revision,
            author_fingerprint: baseline.author_fingerprint,
            saved_revision: baseline.saved_revision,
            dirty: baseline.dirty,
        };
        if root != *anchor.key() {
            return Err("完整材质候选的作者根基线已变化".into());
        }
        dependencies
            .validate_owner(anchor)
            .map_err(|e| e.to_string())?;
        match (&candidate.source_key, baseline_author) {
            (Some(key), Some(owner)) if key == owner.key() && key.root_key() == root => {}
            (None, None) => {}
            _ => return Err("完整材质候选没有原始 Author whole owner / SourceKey".into()),
        }
        if !matches!(
            candidate.kind,
            MaterialPreviewSourceKind::Author
                | MaterialPreviewSourceKind::Draft
                | MaterialPreviewSourceKind::Submitted
        ) {
            return Err("无有效的完整材质候选来源".into());
        }
        candidate
            .definition
            .validate_against_material(anchor.material())
            .map_err(|e| e.to_string())?;
        if candidate.kind == MaterialPreviewSourceKind::Author
            && candidate.definition
                != MaterialDefinitionEdit::from_material(anchor.material())
                    .map_err(|e| e.to_string())?
        {
            return Err("Author 显示必须等于真实作者根".into());
        }
        validate_parameters(&candidate.definition.base)?;
        let ext = candidate.definition.extensions;
        let values = [
            ext.ior,
            ext.specular_weight,
            ext.specular_color[0],
            ext.specular_color[1],
            ext.specular_color[2],
        ];
        gpu_values(values)?;
        if let AlphaMode::Mask { cutoff } = candidate.definition.alpha {
            gpu_values([cutoff])?;
        }
        let mut metadata = anchor.material().as_ref().clone();
        metadata
            .model
            .apply_base_parameters(candidate.definition.base)
            .map_err(|e| e.to_string())?;
        let MaterialModel::Pbr { extensions, .. } = &mut metadata.model else {
            return Err("完整预览需要 PBR 材质".into());
        };
        *extensions = ext;
        metadata.alpha = candidate.definition.alpha.clone();
        metadata.double_sided = candidate.definition.double_sided;
        metadata.textures.clear();
        let refs = candidate
            .definition
            .textures
            .iter()
            .map(|binding| (binding.texture.asset, binding.texture.revision))
            .collect::<std::collections::BTreeSet<_>>();
        let proven = dependencies
            .sources()
            .map(|source| (source.reference.asset, source.reference.revision))
            .collect::<std::collections::BTreeSet<_>>();
        if refs != proven {
            return Err("完整材质候选与已授权 Texture 依赖集合不一致".into());
        }
        for (ordinal, binding) in candidate.definition.textures.iter().enumerate() {
            let view = dependencies
                .resolve_texture(binding.texture)
                .ok_or("候选纹理未在完整依赖中解析")?;
            if dependencies.texture(view).is_none() || dependencies.decoded_mips(view).is_none() {
                return Err("候选纹理未有封闭像素资格".into());
            }
            gpu_values(
                binding
                    .transform
                    .offset
                    .into_iter()
                    .chain(binding.transform.scale)
                    .chain([binding.transform.rotation]),
            )?;
            let id = binding.existing_id.clone().unwrap_or_else(|| {
                // 仅供渲染器内部使用的槽位，不能作为命令/作者身份返回。
                (0..=7)
                    .map(|suffix| {
                        LocalId::new(format!("draft-display-{ordinal}-{suffix}"))
                            .expect("bounded private display id")
                    })
                    .find(|id| {
                        !candidate
                            .definition
                            .textures
                            .iter()
                            .any(|old| old.existing_id.as_ref() == Some(id))
                    })
                    .expect("bounded candidates")
            });
            metadata.textures.push(TextureBinding {
                id,
                texture: binding.texture,
                usage: binding.usage,
                color_space: binding.color_space,
                channels: binding.channels,
                uv_set: binding.uv_set,
                transform: binding.transform,
                sampler: binding.sampler,
            });
        }
        Ok(Self {
            anchor: Arc::downgrade(anchor),
            dependencies: Arc::downgrade(dependencies),
            author: baseline_author.map(Arc::downgrade),
            root,
            candidate: candidate.clone(),
            metadata: Arc::new(metadata),
        })
    }
    pub fn overlay(self) -> MaterialPreviewOverlay {
        MaterialPreviewOverlay {
            data: OverlayData::Definition(Arc::new(self)),
        }
    }
    pub(super) fn validate(
        &self,
        source: &MaterialPreviewSource,
        lease: MaterialPreviewLease,
    ) -> Result<(), String> {
        let MaterialPreviewSource::Draft {
            anchor,
            dependencies,
        } = source
        else {
            return Err("完整 Draft 不能借用 Saved/Author 来源".into());
        };
        if lease != self.candidate.baseline.lease
            || self.root != *anchor.key()
            || !self.anchor.ptr_eq(&Arc::downgrade(anchor))
            || !self.dependencies.ptr_eq(&Arc::downgrade(dependencies))
            || self
                .author
                .as_ref()
                .is_some_and(|owner| owner.upgrade().is_none())
        {
            return Err("完整材质 Draft 的来源 owner 或视图租约已失效".into());
        }
        dependencies
            .validate_owner(anchor)
            .map_err(|e| e.to_string())
    }
    pub(super) fn candidate(&self) -> &MaterialDefinitionPreviewCandidate {
        &self.candidate
    }
    pub(super) fn metadata(&self) -> &Arc<MaterialAsset> {
        &self.metadata
    }
    pub(super) fn same_update(&self, other: &Self) -> bool {
        self.anchor.ptr_eq(&other.anchor)
            && self.dependencies.ptr_eq(&other.dependencies)
            && self.candidate == other.candidate
            && match (&self.author, &other.author) {
                (None, None) => true,
                (Some(a), Some(b)) => a.ptr_eq(b),
                _ => false,
            }
    }
}
fn gpu_values(values: impl IntoIterator<Item = f64>) -> Result<(), String> {
    if values
        .into_iter()
        .any(|value| !(value as f32).is_finite() || (value != 0. && value as f32 == 0.))
    {
        return Err("材质参数超出 GPU f32 表示范围；作者 f64 值保留且不夹取".into());
    }
    Ok(())
}
