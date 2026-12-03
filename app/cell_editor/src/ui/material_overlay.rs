//! Disposable Material preview qualification. ProjectSession remains the only author.
//! Scalar updates reuse a sealed source and freeze its full key at Draft Begin.
use super::*;
use asset_preview::material_data::{MaterialPreviewInput, MaterialPreviewSource};
use asset_preview::material_inspector::MaterialAuthorVersion;
use asset_preview::material_overlay::{
    MaterialPreviewCandidate, MaterialPreviewLease, MaterialPreviewSourceKind,
    QualifiedMaterialAuthor,
};
use scene_editor::AuthorMaterialSourceKey;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct MaterialOverlayUi {
    owner: Option<(db::ProjectId, db::AssetId, Option<WidgetId>)>,
    view_generation: u64,
    pub(super) inspector_pending: bool,
    pub(super) frame_index: u64,
    pub(super) preview_ready_frame: Option<u64>,
    pub(super) inspector_wait_started: Option<web_time::Instant>,
    qualified: Option<Qualification>,
    draft_basis: Option<DraftBasis>,
    pub(super) full_basis: Option<Result<super::material_full_overlay::FullDraftBasis, String>>,
    #[cfg(test)]
    pub(super) qualification_builds: u64,
}
struct Qualification {
    lease: MaterialPreviewLease,
    input: Weak<MaterialPreviewInput>,
    result: Result<QualifiedMaterialAuthor, String>,
}
struct DraftBasis {
    version: MaterialAuthorVersion,
    lease: MaterialPreviewLease,
    // None is an observed unavailable source at Begin, not permission to capture later.
    key: Option<AuthorMaterialSourceKey>,
    input: Option<Weak<MaterialPreviewInput>>,
}
impl MaterialOverlayUi {
    pub(super) fn candidate_source_key(
        &mut self,
        candidate: &MaterialPreviewCandidate,
        lease: MaterialPreviewLease,
        current: Option<&AuthorMaterialSourceKey>,
        input: Option<&Arc<MaterialPreviewInput>>,
    ) -> Result<AuthorMaterialSourceKey, String> {
        if candidate.kind == MaterialPreviewSourceKind::Author {
            self.draft_basis = None;
            return current
                .cloned()
                .ok_or_else(|| "作者预览来源尚未就绪".into());
        }
        if !matches!(
            candidate.kind,
            MaterialPreviewSourceKind::Draft | MaterialPreviewSourceKind::Submitted
        ) {
            return Err("当前候选没有有效作者来源".into());
        }
        let basis = self.draft_basis.get_or_insert_with(|| DraftBasis {
            version: candidate.version,
            lease,
            key: current.cloned(),
            input: input.map(Arc::downgrade),
        });
        if basis.version != candidate.version || basis.lease != lease {
            return Err("草稿的材质版本或视图已变化，请取消草稿后重新编辑".into());
        }
        match (&basis.key, current) {
            (Some(key), Some(current))
                if key == current
                    && basis
                        .input
                        .as_ref()
                        .zip(input)
                        .is_some_and(|(old, input)| old.ptr_eq(&Arc::downgrade(input))) =>
            {
                Ok(key.clone())
            }
            _ => Err("草稿开始时的完整来源已不可用，请取消草稿后重新编辑".into()),
        }
    }
}
impl CellEditor {
    pub(super) fn bind_material_preview_lease(&mut self) -> MaterialPreviewLease {
        let owner = self
            .project_controller
            .current_project_id()
            .zip(
                self.project_controller
                    .active_document()
                    .filter(|(_, kind)| *kind == EditorKind::Material),
            )
            .map(|(project, (asset, _))| {
                (
                    project,
                    asset,
                    self.editor_documents.material_view_identity(asset),
                )
            });
        let changed = self.material_overlay.owner != owner;
        if changed {
            let same_asset = self
                .material_overlay
                .owner
                .as_ref()
                .zip(owner.as_ref())
                .is_some_and(|(a, b)| a.0 == b.0 && a.1 == b.1);
            if !same_asset {
                self.material_overlay.inspector_pending =
                    owner.as_ref().is_some_and(|(_, asset, _)| {
                        self.project_controller
                            .cached_material_author(*asset)
                            .is_none()
                    });
                self.material_overlay.preview_ready_frame = None;
                self.material_overlay.inspector_wait_started = None;
            }
            self.material_overlay.owner = owner;
            self.material_overlay.view_generation = self
                .material_overlay
                .view_generation
                .checked_add(1)
                .expect("Material preview view generation exhausted");
            self.material_overlay.qualified = None;
            self.material_overlay.draft_basis = None;
            self.material_overlay.full_basis = None;
        }
        let lease = MaterialPreviewLease {
            session_generation: self.project_controller.application_session_generation(),
            view_generation: self.material_overlay.view_generation,
        };
        if changed {
            self.editor_documents
                .retire_material_overlays(&mut self.declarative, lease);
        }
        lease
    }
    pub(super) fn sync_material_overlay(&mut self) {
        let lease = self.bind_material_preview_lease();
        let Some((_, asset, _)) = self.material_overlay.owner else {
            self.project_controller.clear_material_draft_preview();
            return;
        };
        // The facade's existing same_nonbase check reports the full kind only
        // when the scalar projection preserves every other accepted field.
        // Reuse its sealed Author closure for those base-only updates; mixed
        // candidates still require the complete asynchronous Draft pipeline.
        let scalar = self.inspector_host.material.preview_candidate();
        let full = self.inspector_host.material.definition_preview_candidate();
        let scalar_reuse = scalar.as_ref().zip(full.as_ref()).is_some_and(|(s, f)| {
            matches!(
                s.kind,
                MaterialPreviewSourceKind::Draft | MaterialPreviewSourceKind::Submitted
            ) && s.kind == f.kind
                && s.version == f.baseline.version
                && s.generation == f.generation
        });
        if scalar_reuse {
            if let Err(reason) =
                self.retain_full_material_draft_begin(asset, full.as_ref().unwrap(), lease)
            {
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
                return;
            }
            // This cancels only disposable preview reads, never a submitted
            // Project command or its Unknown outcome ticket.
            self.project_controller.clear_material_draft_preview();
        } else if self.sync_full_material_overlay(asset, lease) {
            return;
        }
        self.project_controller
            .request_author_material_preview(asset);
        let candidate = self.inspector_host.material.preview_candidate();
        let input = self.project_controller.author_material_preview_input(asset);
        if input.is_none()
            && let Some(parameters) = self
                .project_controller
                .material_parameters_preview_input(asset)
        {
            self.material_overlay.qualified = None;
            self.editor_documents.set_material_source(
                &mut self.declarative,
                asset,
                lease,
                Ok((*parameters).clone()),
            );
            // A previous full-source Busy error must not cover an authorized
            // same-lease root-only image. This is not a Saved fallback.
            self.editor_documents.set_material_overlay(
                &mut self.declarative,
                asset,
                lease,
                Ok(None),
            );
            return;
        }
        let current_key = input.as_ref().and_then(|input| match &input.source {
            MaterialPreviewSource::Author(proof) => Some(proof.key()),
            MaterialPreviewSource::Saved(_)
            | MaterialPreviewSource::ModelBinding { .. }
            | MaterialPreviewSource::AuthorParameters(_)
            | MaterialPreviewSource::Draft { .. } => None,
        });
        let frozen = candidate.as_ref().map(|candidate| {
            self.material_overlay.candidate_source_key(
                candidate,
                lease,
                current_key,
                input.as_ref(),
            )
        });
        if candidate.is_none() {
            self.material_overlay.draft_basis = None;
        }
        let Some(input) = input else {
            let reason = self
                .project_controller
                .author_material_preview_error(asset)
                .unwrap_or("正在读取完整作者材质与纹理…")
                .to_owned();
            self.material_overlay.qualified = None;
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
            return;
        };
        self.editor_documents.set_material_source(
            &mut self.declarative,
            asset,
            lease,
            Ok((*input).clone()),
        );
        let weak = Arc::downgrade(&input);
        if self
            .material_overlay
            .qualified
            .as_ref()
            .is_none_or(|q| q.lease != lease || !q.input.ptr_eq(&weak))
        {
            #[cfg(test)]
            {
                self.material_overlay.qualification_builds += 1;
            }
            let result = match &input.source {
                MaterialPreviewSource::Author(proof) => {
                    QualifiedMaterialAuthor::from_author_snapshot(proof, lease)
                }
                MaterialPreviewSource::Saved(_)
                | MaterialPreviewSource::ModelBinding { .. }
                | MaterialPreviewSource::AuthorParameters(_)
                | MaterialPreviewSource::Draft { .. } => {
                    Err("旧作者标量入口不能借用其它来源".into())
                }
            };
            self.material_overlay.qualified = Some(Qualification {
                lease,
                input: weak,
                result,
            });
        }
        let overlay = match (candidate, frozen) {
            (Some(candidate), Some(Ok(key))) => self
                .material_overlay
                .qualified
                .as_ref()
                .unwrap()
                .result
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|q| q.overlay_author(&candidate, &key))
                .map(Some),
            (_, Some(Err(reason))) => Err(reason),
            // The sealed Author input already carries the entire confirmed
            // material. A cold Inspector need not exist to render that source.
            (None, _) => Ok(None),
            _ => Err("正在读取当前材质作者参数…".into()),
        };
        self.editor_documents
            .set_material_overlay(&mut self.declarative, asset, lease, overlay);
    }
}
