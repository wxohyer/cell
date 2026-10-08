//! Recipe document chrome. Author state and actual render inputs remain Host-owned.
use crate::{
    project_port::PreviewProjectPort,
    render_recipe_inspector::{
        RecipeAuthorVersion, RecipeCandidateKind, RecipePreviewCandidate, RecipeViewLease,
    },
};
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{DeclarativeUi, UiAction, UiActionKind, Widget, WidgetId, WidgetRef};
use eui_components::{EditToolbar, ImageViewport, ViewportTools};
use math::Vec2;

pub struct RenderRecipeDocument {
    pub viewport: WidgetId,
    pub toolbar: WidgetId,
    image: ExternalImageId,
    status: WidgetId,
    retry: WidgetId,
    identity: Option<(RecipeAuthorVersion, RecipeViewLease)>,
    active: bool,
    message: String,
    capability: String,
    preview: crate::render_recipe_preview::RenderRecipePreview,
    expected_candidate: Option<(
        RecipeAuthorVersion,
        RecipeViewLease,
        u64,
        RecipeCandidateKind,
    )>,
    preview_feedback_pending: bool,
    baseline: Option<crate::render_recipe_data::RecipePreviewBaseline>,
    // Retained only to compare a future fresh Ready; never used by preview_matches.
    comparison_baseline: Option<crate::render_recipe_data::RecipePreviewBaseline>,
    #[cfg(test)]
    demand_override: Option<eui_winit::FrameDemand>,
    retired_candidate: Option<(
        RecipeAuthorVersion,
        RecipeViewLease,
        u64,
        RecipeCandidateKind,
    )>,
}
impl RenderRecipeDocument {
    pub fn new() -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_alt("渲染配方预览");
        let viewport_id = viewport.id();
        let retry = eui_components::edit_toolbar_button("重新读取", "cell/navigation/refresh");
        let retry_id = retry.id();
        let mut row = eui::WrapBox::new();
        row.set_padding(Vec2::new(6., 4.));
        row.push(retry);
        let toolbar = EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let tools =
            ViewportTools::new(Box::new(viewport), Box::new(toolbar)).expect("recipe tools");
        let mut status = eui::Label::new("请选择渲染配方；在右侧修改参数");
        status.style_mut().font_size = 11.;
        let status_id = status.id();
        let mut dock = eui::DockPanel::new();
        dock.set_center(tools);
        dock.set_bottom(eui::DockItem::new(status, eui::DockSize::Pixels(56.)));
        (
            Box::new(dock),
            Self {
                viewport: viewport_id,
                toolbar: toolbar_id,
                image,
                status: status_id,
                retry: retry_id,
                identity: None,
                active: false,
                message: String::new(),
                capability: String::new(),
                preview: Default::default(),
                expected_candidate: None,
                preview_feedback_pending: false,
                baseline: None,
                comparison_baseline: None,
                #[cfg(test)]
                demand_override: None,
                retired_candidate: None,
            },
        )
    }
    pub fn image(&self) -> ExternalImageId {
        self.image
    }
    pub fn status_text(&self) -> &str {
        &self.message
    }
    pub fn author_identity(&self) -> Option<(RecipeAuthorVersion, RecipeViewLease)> {
        self.identity
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        active: bool,
    ) {
        self.active = active;
        if !active {
            self.identity = None;
            self.expected_candidate = None;
            self.preview.invalidate("配方视图已隐藏");
            return;
        }
        let _ = port.request_render_recipe_author(asset);
        use crate::render_recipe_data::RecipePreviewBaselineState as BaselineState;
        match port.render_recipe_preview_baseline_state(asset) {
            BaselineState::PendingBusy => {
                self.baseline = None;
                self.identity = None;
                self.preview.invalidate("正在等待配方读取锁");
                self.message = "正在核对当前配方，请稍候…".into();
                self.refresh(ui);
                return;
            }
            BaselineState::Unavailable => {
                self.baseline = None;
                self.comparison_baseline = None;
                self.identity = None;
                if let Some(stamp) = self.expected_candidate.take() {
                    self.retired_candidate = Some(stamp);
                }
                self.preview.invalidate("配方来源或完整作者资格已失效");
                self.message = "配方预览资格不可用，等待重新读取".into();
                self.refresh(ui);
                return;
            }
            BaselineState::Ready(baseline) => {
                if self.comparison_baseline.as_ref() != Some(&baseline) {
                    if let Some(stamp) = self.expected_candidate.take() {
                        self.retired_candidate = Some(stamp);
                    }
                    self.preview.invalidate("配方完整作者基线已改变");
                }
                self.comparison_baseline = Some(baseline.clone());
                self.baseline = Some(baseline);
            }
        }
        match port.render_recipe_author_frame(asset) {
            Err(_) => {
                self.identity = None;
                self.message = "配方编辑尚未就绪".into();
            }
            Ok(None) => {
                self.identity = None;
                self.message = "正在读取配方…".into();
            }
            Ok(Some(f)) => {
                self.capability = f.capability.into();
                if let Some(error) = f.error {
                    self.identity = None;
                    self.message = format!("配方暂不可用：{error}");
                    if let Some(stamp) = self.expected_candidate.take() {
                        self.retired_candidate = Some(stamp);
                    }
                    self.preview.invalidate(error);
                    self.refresh(ui);
                    return;
                }
                if let Some(a) = f.author.filter(|a| {
                    a.asset == asset
                        && a.asset == f.asset
                        && a.project == f.project
                        && a.project_revision == f.project_revision
                        && a.document.domain == cell_3d::render_recipe::RENDER_RECIPE_SCHEMA
                }) {
                    self.identity = Some((
                        RecipeAuthorVersion {
                            project: f.project,
                            asset: f.asset,
                            project_revision: f.project_revision,
                            author_revision: a.document.revision,
                        },
                        f.lease,
                    ));
                    self.message = if let Some(e) = f.error {
                        format!("配方暂不可用：{e}")
                    } else if f.pending {
                        "正在确认配方…".into()
                    } else if a.document.dirty {
                        "配方有已确认修改，保存后写入项目".into()
                    } else {
                        "在右侧编辑模型、环境和输出参数".into()
                    };
                    if !f.capability.is_empty() {
                        self.message.push('\n');
                        self.message.push_str(f.capability);
                    }
                } else {
                    self.identity = None;
                    self.message = "配方来源或版本已改变，等待重新读取".into();
                }
            }
        }
        if self
            .expected_candidate
            .is_some_and(|(v, l, _, _)| self.identity != Some((v, l)))
        {
            self.expected_candidate = None;
        }
        if self.identity.is_none() || self.baseline.is_none() {
            self.preview.invalidate("配方来源或完整作者资格已失效");
        } else {
            port.request_render_recipe_preview(asset);
            if let Some(error) = port.render_recipe_preview_error(asset) {
                self.preview.invalidate(error);
                self.message = format!("配方预览不可用：{error}");
            } else if let Some(data) = port.render_recipe_preview_data(asset) {
                if self.preview_matches(&data) {
                    self.capability = data.capability().text();
                    self.preview.set_data(Some(data));
                } else {
                    self.preview.invalidate("配方预览版本或候选已过期");
                }
            } else {
                self.preview.invalidate("正在准备模型与环境");
            }
        }
        self.refresh(ui);
    }
    /// Read-only derived feedback. A stale document never accepts another lease's candidate.
    pub fn set_candidate(
        &mut self,
        ui: &mut DeclarativeUi,
        candidate: &RecipePreviewCandidate<'_>,
    ) -> bool {
        if !self.active || self.identity != Some((candidate.version, candidate.lease)) {
            return false;
        }
        let stamp = (
            candidate.version,
            candidate.lease,
            candidate.generation,
            candidate.kind,
        );
        if self.retired_candidate == Some(stamp) && candidate.kind != RecipeCandidateKind::Author {
            return false;
        }
        if self.expected_candidate != Some(stamp) {
            self.expected_candidate = Some(stamp);
            if self
                .preview
                .key()
                .is_some_and(|k| (k.version, k.lease, k.candidate_generation, k.kind) != stamp)
            {
                self.preview.invalidate("等待当前配方候选预览");
            }
        }
        let source = match candidate.definition.source {
            cell_3d::render_recipe::RecipeSource::None => "来源未绑定",
            _ => "已选择模型",
        };
        let phase = match candidate.kind {
            RecipeCandidateKind::Author => "当前配方",
            RecipeCandidateKind::Draft => "未确认草稿",
            RecipeCandidateKind::Submitted => "正在确认",
        };
        let o = &candidate.definition.settings.output;
        self.message = format!(
            "{phase} · {source} · {}×{} · {} 采样 · 曝光 {}",
            o.size[0], o.size[1], o.samples_per_pixel, o.exposure_ev
        );
        self.message.push('\n');
        self.message.push_str(if self.capability.is_empty() {
            "预览暂不可用，参数可编辑并保存"
        } else {
            &self.capability
        });
        self.refresh(ui);
        true
    }
    fn preview_matches(&self, data: &crate::render_recipe_data::RecipePreviewData) -> bool {
        let k = data.key();
        if self.identity != Some((k.version, k.lease))
            || self.baseline.as_ref() != Some(&k.baseline)
        {
            return false;
        }
        self.expected_candidate
            .map_or(k.kind == RecipeCandidateKind::Author, |stamp| {
                stamp == (k.version, k.lease, k.candidate_generation, k.kind)
            })
    }
    pub fn rendered_key(&self) -> Option<&crate::render_recipe_data::RecipePreviewKey> {
        self.preview.rendered_key()
    }
    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        if !self.active || self.identity.is_none() {
            self.preview.invalidate("配方视图未获授权");
        }
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or_else(|| math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        if let Err(error) = self.preview.encode(frame, self.image, bounds) {
            self.message = error;
            self.preview_feedback_pending = true;
        }
    }
    pub fn suspend_gpu_preparation(&mut self) {
        self.preview.suspend_gpu_preparation();
    }
    #[cfg(test)]
    pub(crate) fn set_frame_demand_for_test(
        &mut self,
        active: bool,
        pending: bool,
        deferred: bool,
    ) {
        self.active = active;
        self.demand_override = Some(eui_winit::FrameDemand {
            cpu_preparation_pending: pending,
            budget_deferred: deferred,
            ..Default::default()
        });
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        if !self.active {
            return Default::default();
        }
        #[cfg(test)]
        if let Some(demand) = self.demand_override {
            return demand;
        }
        eui_winit::FrameDemand {
            cpu_preparation_pending: self.preview.cpu_preparation_pending(),
            budget_deferred: self.preview.budget_deferred(),
            ..Default::default()
        }
    }
    pub fn feedback_pending(&self) -> bool {
        self.preview_feedback_pending
    }
    pub fn flush_feedback(&mut self, ui: &mut DeclarativeUi) {
        if self.preview_feedback_pending {
            self.preview_feedback_pending = false;
            self.refresh(ui);
        }
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        a: &UiAction,
    ) -> bool {
        if !self.active || a.source != self.retry || a.kind != UiActionKind::Activated {
            return false;
        }
        self.identity = None;
        let _ = port.retry_render_recipe_author(asset);
        self.sync(ui, port, asset, true);
        true
    }
    fn refresh(&self, ui: &mut DeclarativeUi) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(self.message.clone())
            });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_recipe_inspector::*;
    use crate::{
        image_decode::ImagePreview, material_data::MaterialPreviewData,
        model_data::ModelPreviewData,
    };
    use cell_3d::render_recipe::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectAuthorDocument, ProjectRevision, ProjectWorkingCopy};
    use std::{collections::BTreeMap, sync::Arc};
    struct Port {
        author: ProjectAuthorDocument,
        lease: RecipeViewLease,
        error: bool,
        requests: usize,
        retries: usize,
        busy: bool,
        unavailable: bool,
    }
    impl PreviewProjectPort for Port {
        fn render_recipe_preview_baseline(
            &self,
            _: AssetId,
        ) -> Option<crate::render_recipe_data::RecipePreviewBaseline> {
            Some(crate::render_recipe_data::RecipePreviewBaseline {
                author_cursor: None,
                saved_revision: self.author.saved_revision,
                dirty: self.author.document.dirty,
                content_hash: db::BlobId::for_bytes(&self.author.document.bytes),
            })
        }
        fn render_recipe_preview_baseline_state(
            &self,
            asset: AssetId,
        ) -> crate::render_recipe_data::RecipePreviewBaselineState {
            use crate::render_recipe_data::RecipePreviewBaselineState as State;
            if self.busy {
                State::PendingBusy
            } else if self.unavailable {
                State::Unavailable
            } else {
                State::Ready(self.render_recipe_preview_baseline(asset).unwrap())
            }
        }
        fn request_render_recipe_author(
            &mut self,
            _: AssetId,
        ) -> Result<bool, cell_project::ProjectSessionPortError> {
            self.requests += 1;
            Ok(true)
        }
        fn retry_render_recipe_author(
            &mut self,
            _: AssetId,
        ) -> Result<bool, cell_project::ProjectSessionPortError> {
            self.retries += 1;
            self.error = false;
            Ok(true)
        }
        fn render_recipe_author_frame(
            &self,
            asset: AssetId,
        ) -> Result<Option<RecipeInspectorFrame<'_>>, cell_project::ProjectSessionPortError>
        {
            Ok(Some(RecipeInspectorFrame {
                project: self.author.project,
                asset,
                project_revision: self.author.project_revision,
                lease: self.lease,
                author: Some(&self.author),
                writable: true,
                pending: false,
                error: if self.error {
                    Some("来源已失效")
                } else {
                    None
                },
                models: &[],
                environments: &[],
                options_generation: 1,
                capability: "预览尚未提供",
            }))
        }
        fn image_preview(&self, _: AssetId) -> Option<&ImagePreview> {
            None
        }
        fn image_preview_error(&self, _: AssetId) -> Option<&str> {
            None
        }
        fn request_model_preview(&mut self, _: AssetId) -> bool {
            false
        }
        fn retry_model_preview(&mut self, _: AssetId) -> bool {
            false
        }
        fn model_preview_data(&self, _: AssetId) -> Option<Arc<ModelPreviewData>> {
            None
        }
        fn model_preview_error(&self, _: AssetId) -> Option<&str> {
            None
        }
        fn request_material_preview(&mut self, _: AssetId, _: Option<AssetId>) -> bool {
            false
        }
        fn retry_material_preview(&mut self, _: AssetId, _: Option<AssetId>) -> bool {
            false
        }
        fn material_preview_data(&self, _: AssetId) -> Option<Arc<MaterialPreviewData>> {
            None
        }
        fn material_preview_error(&self, _: AssetId) -> Option<&str> {
            None
        }
        fn material_preview_models(&self) -> Vec<(AssetId, String)> {
            vec![]
        }
        fn can_modify_project(&self) -> bool {
            false
        }
        fn has_pending_operation(&self) -> bool {
            false
        }
    }
    struct Unsupported;
    impl PreviewProjectPort for Unsupported {
        fn image_preview(&self, _: AssetId) -> Option<&ImagePreview> {
            None
        }
        fn image_preview_error(&self, _: AssetId) -> Option<&str> {
            None
        }
        fn request_model_preview(&mut self, _: AssetId) -> bool {
            false
        }
        fn retry_model_preview(&mut self, _: AssetId) -> bool {
            false
        }
        fn model_preview_data(&self, _: AssetId) -> Option<Arc<ModelPreviewData>> {
            None
        }
        fn model_preview_error(&self, _: AssetId) -> Option<&str> {
            None
        }
        fn request_material_preview(&mut self, _: AssetId, _: Option<AssetId>) -> bool {
            false
        }
        fn retry_material_preview(&mut self, _: AssetId, _: Option<AssetId>) -> bool {
            false
        }
        fn material_preview_data(&self, _: AssetId) -> Option<Arc<MaterialPreviewData>> {
            None
        }
        fn material_preview_error(&self, _: AssetId) -> Option<&str> {
            None
        }
        fn material_preview_models(&self) -> Vec<(AssetId, String)> {
            vec![]
        }
        fn can_modify_project(&self) -> bool {
            false
        }
        fn has_pending_operation(&self) -> bool {
            false
        }
    }
    #[test]
    fn default_host_port_is_explicitly_unsupported_and_keeps_document_unqualified() {
        let mut p = Unsupported;
        let asset = SequenceIdGenerator::new(881).generate();
        assert_eq!(
            p.request_render_recipe_author(asset).unwrap_err().code(),
            cell_project::ProjectSessionErrorCode::Unsupported
        );
        assert_eq!(
            p.render_recipe_author_frame(asset).err().unwrap().code(),
            cell_project::ProjectSessionErrorCode::Unsupported
        );
        let mut ui = DeclarativeUi::new_with_theme(
            "<VBox/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let (_, mut view) = RenderRecipeDocument::new();
        view.sync(&mut ui, &mut p, asset, true);
        assert!(view.author_identity().is_none());
        assert!(view.status_text().contains("不可用"));
    }
    #[test]
    fn document_candidate_feedback_binds_identity_and_retires_on_read_error_or_hide() {
        let mut ids = SequenceIdGenerator::new(871);
        let a = RenderRecipeAsset::new();
        let mut port = Port {
            author: ProjectAuthorDocument {
                project: ids.generate(),
                asset: ids.generate(),
                project_revision: ProjectRevision::new(1),
                saved_revision: None,
                document: ProjectWorkingCopy {
                    domain: RENDER_RECIPE_SCHEMA.into(),
                    revision: 0,
                    bytes: Arc::new(a.encode().unwrap()),
                    dirty: false,
                },
                references: vec![],
            },
            lease: RecipeViewLease {
                session_generation: 1,
                view_generation: 2,
            },
            error: false,
            requests: 0,
            retries: 0,
            busy: false,
            unavailable: false,
        };
        let mut ui = DeclarativeUi::new_with_theme(
            "<VBox/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let (_, mut view) = RenderRecipeDocument::new();
        let asset = port.author.asset;
        view.sync(&mut ui, &mut port, asset, true);
        let definition = a.definition();
        let (version, lease) = view.author_identity().unwrap();
        let candidate = RecipePreviewCandidate {
            version,
            lease,
            generation: 1,
            kind: RecipeCandidateKind::Draft,
            definition: &definition,
        };
        assert!(view.set_candidate(&mut ui, &candidate));
        assert!(view.status_text().contains("未确认草稿"));
        assert!(view.status_text().contains("未绑定"));
        assert_eq!(port.requests, 1);
        let wrong = RecipePreviewCandidate {
            lease: RecipeViewLease {
                view_generation: 3,
                ..lease
            },
            ..candidate
        };
        assert!(!view.set_candidate(&mut ui, &wrong));
        port.busy = true;
        view.sync(&mut ui, &mut port, asset, true);
        assert!(view.author_identity().is_none());
        assert!(view.preview.key().is_none());
        assert_eq!(
            view.expected_candidate,
            Some((
                candidate.version,
                candidate.lease,
                candidate.generation,
                candidate.kind
            ))
        );
        assert!(!view.set_candidate(&mut ui, &candidate));
        port.busy = false;
        view.sync(&mut ui, &mut port, asset, true);
        assert!(
            view.set_candidate(&mut ui, &candidate),
            "Busy recovery accepts the exact same desired Draft generation only after fresh Ready"
        );
        port.unavailable = true;
        view.sync(&mut ui, &mut port, asset, true);
        assert!(view.expected_candidate.is_none());
        port.unavailable = false;
        view.sync(&mut ui, &mut port, asset, true);
        assert!(
            !view.set_candidate(&mut ui, &candidate),
            "true revocation retires the old Draft even when a later Ready looks equal"
        );
        port.error = true;
        view.sync(&mut ui, &mut port, asset, true);
        assert!(view.author_identity().is_none());
        assert!(!view.set_candidate(&mut ui, &candidate));
        let before_requests = port.requests;
        assert!(view.action(
            &mut ui,
            &mut port,
            asset,
            &UiAction::new(view.retry, UiActionKind::Activated)
        ));
        assert_eq!(port.retries, 1);
        assert_eq!(port.requests, before_requests + 1);
        assert!(view.author_identity().is_some());
        // Same visible version/lease with changed true author baseline cannot reuse a Draft.
        port.author.document.dirty = true;
        port.author.document.bytes = std::sync::Arc::new(
            cell_3d::render_recipe::RenderRecipeAsset::new()
                .encode()
                .unwrap(),
        );
        view.sync(&mut ui, &mut port, asset, true);
        assert!(!view.set_candidate(&mut ui, &candidate));
        port.error = false;
        view.sync(&mut ui, &mut port, asset, true);
        view.sync(&mut ui, &mut port, asset, false);
        assert!(view.author_identity().is_none());
        assert!(!view.set_candidate(&mut ui, &candidate));
        assert!(!view.action(
            &mut ui,
            &mut port,
            asset,
            &UiAction::new(view.retry, UiActionKind::Activated)
        ));
    }
    #[test]
    fn registration_and_facade_have_distinct_recipe_chrome() {
        assert!((crate::registration::RENDER_RECIPE.accepts)(
            &db::AssetKind::Custom(RENDER_RECIPE_SCHEMA.into()),
            "Studio.cellrenderrecipe"
        ));
        assert!(!(crate::registration::RENDER_RECIPE.accepts)(
            &db::AssetKind::Material,
            "Studio.cellrenderrecipe"
        ));
        assert!(crate::registration::RENDER_RECIPE.inspector.is_some());
        let (root, view) =
            crate::document::PreviewDocument::create(editor_ui_shared::EditorKind::RenderRecipe)
                .unwrap();
        assert!(view.image().is_some());
        assert!(!view.is_playing());
        assert_ne!(root.id(), view.toolbar());
    }
}
