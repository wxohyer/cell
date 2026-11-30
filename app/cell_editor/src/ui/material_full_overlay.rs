//! Full typed Draft display on the existing material document. No author writes.
use super::*;
use asset_preview::material_data::{MaterialPreviewInput, MaterialPreviewSource};
use asset_preview::material_inspector::MaterialDefinitionBaseline;
use asset_preview::material_overlay::{
    MaterialDefinitionPreviewCandidate, MaterialPreviewLease, MaterialPreviewSourceKind,
    QualifiedMaterialDraft,
};
use scene_editor::AuthorMaterialSourceKey;
use std::sync::Arc;

pub(super) struct FullDraftBasis {
    baseline: MaterialDefinitionBaseline,
    options_generation: u64,
    source_key: Option<AuthorMaterialSourceKey>,
    input: Option<Arc<MaterialPreviewInput>>,
}
impl FullDraftBasis {
    pub(super) fn capture(
        candidate: &MaterialDefinitionPreviewCandidate,
        input: Option<Arc<MaterialPreviewInput>>,
    ) -> Result<Self, String> {
        let input = match (&candidate.source_key, input) {
            (None, _) => None,
            (Some(key), Some(input)) if matches!(&input.source, MaterialPreviewSource::Author(proof) if proof.key() == key) => {
                Some(input)
            }
            _ => return Err("草稿开始时的完整作者来源不可用，请取消后重新编辑".into()),
        };
        Ok(Self {
            baseline: candidate.baseline.clone(),
            options_generation: candidate.options_generation,
            source_key: candidate.source_key.clone(),
            input,
        })
    }
    fn matches(&self, candidate: &MaterialDefinitionPreviewCandidate) -> bool {
        self.baseline == candidate.baseline
            && self.options_generation == candidate.options_generation
            && self.source_key == candidate.source_key
    }
}

impl CellEditor {
    /// Preserve Begin source identity for form comparison during its disposable read.
    /// This does not qualify an image or replace current author/write permissions.
    pub(super) fn full_material_form_source(
        &self,
        baseline: &MaterialDefinitionBaseline,
        options_generation: u64,
    ) -> Option<Option<Arc<MaterialPreviewInput>>> {
        let basis = self.material_overlay.full_basis.as_ref()?.as_ref().ok()?;
        (basis.baseline == *baseline && basis.options_generation == options_generation)
            .then(|| basis.input.clone())
    }

    // Shared Begin latch for both existing scalar reuse and full Draft reads.
    // An unavailable Begin owner remains unavailable until Cancel/Author.
    pub(super) fn retain_full_material_draft_begin(
        &mut self,
        asset: db::AssetId,
        candidate: &MaterialDefinitionPreviewCandidate,
        lease: MaterialPreviewLease,
    ) -> Result<(), String> {
        if self.material_overlay.full_basis.is_none() {
            let original = self.project_controller.author_material_preview_input(asset);
            self.material_overlay.full_basis = Some(FullDraftBasis::capture(candidate, original));
        }
        let basis = self
            .material_overlay
            .full_basis
            .as_ref()
            .unwrap()
            .as_ref()
            .map_err(Clone::clone)?;
        if candidate.baseline.lease != lease || !basis.matches(candidate) {
            return Err("完整材质草稿的基线、候选列表或视图已变化".into());
        }
        Ok(())
    }

    /// Returns true once a full Draft owns the disposable display request.
    pub(super) fn sync_full_material_overlay(
        &mut self,
        asset: db::AssetId,
        lease: MaterialPreviewLease,
    ) -> bool {
        let candidate = self.inspector_host.material.definition_preview_candidate();
        let Some(candidate) = candidate.filter(|candidate| {
            matches!(
                candidate.kind,
                MaterialPreviewSourceKind::Draft | MaterialPreviewSourceKind::Submitted
            )
        }) else {
            self.material_overlay.full_basis = None;
            self.project_controller.clear_material_draft_preview();
            return false;
        };
        let qualification: Result<
            (
                MaterialPreviewInput,
                asset_preview::material_overlay::MaterialPreviewOverlay,
            ),
            String,
        > = (|| {
            self.retain_full_material_draft_begin(asset, &candidate, lease)?;
            let basis = self
                .material_overlay
                .full_basis
                .as_ref()
                .unwrap()
                .as_ref()
                .map_err(Clone::clone)?;
            self.project_controller
                .request_material_draft_preview(candidate.clone(), basis.input.clone());
            let ready = self
                .project_controller
                .material_draft_preview_input(asset)
                .ok_or_else(|| {
                    self.project_controller
                        .material_draft_preview_error(asset)
                        .unwrap_or("正在验证完整材质草稿与纹理来源…")
                        .to_owned()
                })?;
            if ready.candidate() != &candidate {
                return Err("等待当前完整材质候选；旧结果不再授权显示".into());
            }
            let frozen = ready.frozen();
            let author = match ready.begin_input().map(|input| &input.source) {
                Some(MaterialPreviewSource::Author(proof)) => Some(proof),
                None => None,
                _ => return Err("完整草稿的开始来源不是已确认作者".into()),
            };
            let overlay = QualifiedMaterialDraft::new(
                frozen.anchor(),
                frozen.dependencies(),
                &candidate,
                author,
            )?
            .overlay();
            let input = MaterialPreviewInput {
                source: MaterialPreviewSource::Draft {
                    anchor: frozen.anchor().clone(),
                    dependencies: frozen.dependencies().clone(),
                },
                model: ready.model().cloned(),
            };
            Ok((input, overlay))
        })();
        match qualification {
            Ok((input, overlay)) => {
                self.editor_documents.set_material_source(
                    &mut self.declarative,
                    asset,
                    lease,
                    Ok(input),
                );
                self.editor_documents.set_material_overlay(
                    &mut self.declarative,
                    asset,
                    lease,
                    Ok(Some(overlay)),
                );
            }
            Err(reason) => {
                self.editor_documents.set_material_source(
                    &mut self.declarative,
                    asset,
                    lease,
                    Err(reason.clone()),
                );
                self.editor_documents.set_material_overlay(
                    &mut self.declarative,
                    asset,
                    lease,
                    Err(reason),
                );
            }
        }
        true
    }
}
