//! Disposable Material preview qualification. ProjectSession remains the only author.
//! A scalar edit reuses one source qualification; it never reparses author bytes.
use super::*;
use asset_preview::material_data::MaterialPreviewData;
use asset_preview::material_inspector::MaterialAuthorVersion;
use asset_preview::material_overlay::{MaterialPreviewLease, QualifiedMaterialAuthor};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct MaterialOverlayUi {
    owner: Option<(db::ProjectId, db::AssetId, Option<WidgetId>)>,
    view_generation: u64,
    qualified: Option<Qualification>,
    #[cfg(test)]
    pub(super) qualification_builds: u64,
}
struct Qualification {
    lease: MaterialPreviewLease,
    version: MaterialAuthorVersion,
    author_bytes: Weak<Vec<u8>>,
    saved: Weak<MaterialPreviewData>,
    result: Result<QualifiedMaterialAuthor, String>,
}
impl CellEditor {
    pub(super) fn sync_material_overlay(&mut self) {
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
            self.material_overlay.owner = owner;
            self.material_overlay.view_generation = self
                .material_overlay
                .view_generation
                .checked_add(1)
                .expect("Material preview view generation exhausted");
            self.material_overlay.qualified = None;
        }
        let lease = MaterialPreviewLease {
            session_generation: self.project_controller.application_session_generation(),
            view_generation: self.material_overlay.view_generation,
        };
        if changed {
            self.editor_documents
                .retire_material_overlays(&mut self.declarative, lease);
        }
        let Some((_, asset, _)) = owner else {
            return;
        };
        let candidate = self.material_inspector.preview_candidate();
        let saved = self.project_controller.material_preview_data(asset);
        let author = self.project_controller.cached_material_author(asset);
        let overlay = match (candidate, saved, author) {
            (Some(candidate), Some(saved), Some(author)) => {
                let version = MaterialAuthorVersion {
                    project: author.project,
                    asset: author.asset,
                    project_revision: author.project_revision,
                    author_revision: author.document.revision,
                };
                let author_bytes = Arc::downgrade(&author.document.bytes);
                let saved_weak = Arc::downgrade(&saved);
                let reuse = self
                    .material_overlay
                    .qualified
                    .as_ref()
                    .is_some_and(|cached| {
                        cached.lease == lease
                            && cached.version == version
                            && cached.author_bytes.ptr_eq(&author_bytes)
                            && cached.saved.ptr_eq(&saved_weak)
                    });
                if !reuse {
                    #[cfg(test)]
                    {
                        self.material_overlay.qualification_builds += 1;
                    }
                    self.material_overlay.qualified = Some(Qualification {
                        lease,
                        version,
                        author_bytes,
                        saved: saved_weak,
                        result: QualifiedMaterialAuthor::new(&saved.material, author, lease)
                            .map_err(|error| error.to_string()),
                    });
                }
                match &self
                    .material_overlay
                    .qualified
                    .as_ref()
                    .expect("qualification installed")
                    .result
                {
                    Ok(qualified) => qualified
                        .overlay(&candidate)
                        .map(Some)
                        .map_err(|error| error.to_string()),
                    Err(error) => Err(error.clone()),
                }
            }
            (None, Some(saved), Some(author))
                if !author.document.dirty
                    && author.saved_revision == Some(saved.material.root.revision)
                    && author.project == saved.material.project
                    && author.asset == saved.material.root.asset
                    && author.project_revision == saved.material.project_revision
                    && author.document.domain == "cell.resource3d" =>
            {
                Ok(None)
            }
            (_, _, None) => Err("正在读取当前材质作者状态；作者预览尚未就绪".into()),
            (_, None, _) => Err("正在读取当前项目版本的完整材质与纹理闭包".into()),
            (None, _, _) => Err("当前作者材质无法生成基础 PBR 预览候选".into()),
        };
        self.editor_documents
            .set_material_overlay(&mut self.declarative, asset, lease, overlay);
    }
}
