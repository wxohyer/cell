//! UI 会话投影、游标推进、嵌套内容/属性/字体回执与快照查询。

use super::*;

impl ProjectController {
    pub(in crate::project_controller) fn install_open_document_ui(
        &mut self,
        baseline: cell_project::ProjectDocumentBaseline,
        layout: LayoutDocument,
    ) -> Result<(), ProjectSessionPortError> {
        let source = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
            .ok_or_else(|| failure(ProjectSessionErrorCode::InvalidTarget, "主 UI 会话未安装"))?;
        source.authorize_document_view(baseline)?;
        let author = source.current_open_document(baseline.asset())?;
        if author.baseline != baseline || author.dirty {
            return Err(failure(
                ProjectSessionErrorCode::RevisionConflict,
                "主 UI 作者来源已变化",
            ));
        }
        let snapshot = Arc::new(UiAuthorSnapshot {
            project: baseline.project(),
            asset: baseline.asset(),
            project_revision: baseline.project_revision(),
            document_revision: baseline.document_revision(),
            document: Some(layout),
            dirty: author.dirty,
        });
        self.authoring.ui_author.asset = Some(baseline.asset());
        self.authoring.ui_author.sync_layout_selection(&snapshot);
        self.authoring.ui_author.snapshot = Some(snapshot);
        Ok(())
    }




    /// Resume only the retired lease of this active owner. A scalar receipt keeps
    /// its old host body for display, never as a current author/save authority.
    pub(crate) fn resume_deferred_ui_projection(&mut self) -> Option<ProjectControllerOutcome> {
        None
    }




    pub fn ui_editor_active(&self) -> bool {
        !self.workbench.author_surface_suspended && self.workbench.active_editor == EditorKind::Ui
    }
    pub fn active_ui_asset(&self) -> Option<AssetId> {
        self.ui_editor_active()
            .then_some(self.authoring.ui_author.asset)
            .flatten()
    }
    pub fn ui_snapshot(&self) -> Option<&UiAuthorSnapshot> {
        self.authoring.ui_author
            .snapshot
            .as_deref()
            .filter(|s| Some(s.asset) == self.active_ui_asset())
    }
    #[cfg(test)]
    pub(in crate::project_controller) fn ui_view_generation_for_test(&self) -> u64 {
        self.authoring.ui_author.generation.load(Ordering::Acquire)
    }
    /// Return to a retained UI document after a proven unrelated Blueprint/Scene
    /// author edit. The document revision and retained preview stay unchanged;
    /// only the ProjectSession-verified project baseline advances.
    pub(in crate::project_controller) fn try_rebase_retained_ui(
        &mut self,
        asset: AssetId,
        current: &ProjectExplorerSnapshot,
    ) -> bool {
        let Some(snapshot) = self.authoring.ui_author.snapshot.as_ref() else {
            return false;
        };
        if self.authoring.ui_author.pending.is_some()
            || self.authoring.ui_author.error.is_some()
            || self.authoring.ui_author.refresh_requested
        {
            return false;
        }
        let target_revision = ProjectRevision::new(current.generation);
        if snapshot.project_revision == target_revision {
            return snapshot.project == current.project_id && snapshot.asset == asset;
        }
        if snapshot.project != current.project_id
            || snapshot.asset != asset
            || snapshot.project_revision.value() > target_revision.value()
        {
            return false;
        }
        let Some(changed_assets) = self.verified_changed_assets(
            current.project_id,
            snapshot.project_revision,
            target_revision,
        ) else {
            return false;
        };
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Ok(catalog) = session.current_catalog() else {
            return false;
        };
        if catalog.project_id != current.project_id
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == current.project_id && latest.generation == current.generation
            })
            || catalog.assets.get(&asset).is_none_or(|record| {
                record.id != asset || record.kind != AssetKind::Custom("ui".into())
            })
            || changed_assets.iter().any(|changed| {
                catalog.assets.get(changed).is_none_or(|record| {
                    record.id != *changed
                        || !matches!(record.kind, AssetKind::Blueprint | AssetKind::Scene)
                })
            })
            || super::scoped_invalidation::dependent_closure(changed_assets, &catalog.dependencies)
                .contains(&asset)
        {
            return false;
        }
        let old_revision = snapshot.project_revision;
        Arc::make_mut(self.authoring.ui_author.snapshot.as_mut().expect("checked snapshot"))
            .project_revision = target_revision;
        self.authoring.ui_author.font_receipt = self.authoring.ui_author.font_receipt.take().and_then(|mut receipt| {
            if receipt.project == current.project_id
                && receipt.asset == asset
                && receipt.project_revision == old_revision
            {
                receipt.project_revision = target_revision;
                Some(receipt)
            } else {
                None
            }
        });
        true
    }
    pub(crate) fn ui_font_receipt(&self) -> Option<&UiFontReceipt> {
        self.authoring.ui_author.font_receipt.as_ref()
    }
    pub fn ui_selected_node(&self) -> Option<UiNodeId> {
        self.active_ui_asset().and(self.authoring.ui_author.selected)
    }
    pub fn ui_error(&self) -> Option<&str> {
        self.authoring.ui_author.error.as_deref()
    }
    pub fn ui_status(&self) -> String {
        if let Some(error) = self.ui_error() {
            return error.into();
        }
        match self.ui_snapshot() {
            Some(s) => format!(
                "UI · Revision {}{}",
                s.project_revision.value(),
                if s.dirty {
                    " · 未保存"
                } else {
                    " · 已保存"
                }
            ),
            None => "请从 Project 打开 UI 资源".into(),
        }
    }
    pub(super) fn current_ui_snapshot(&self) -> Result<&UiAuthorSnapshot, ProjectControllerOutcome> {
        if self.authoring.ui_author.error.is_some() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                self.ui_status(),
            ));
        }
        let s = self.ui_snapshot().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "UI 快照尚未加载")
        })?;
        let session = self.session.as_ref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "未打开项目")
        })?;
        let current = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        if s.project != session.manifest().project_id
            || current.project_id != s.project
            || current.generation != s.project_revision.value()
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "UI 快照已过期，请刷新",
            ));
        }
        Ok(s)
    }
}
