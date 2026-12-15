//! 配方文档外壳；作者状态与真实渲染输入仍归 Host。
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

/// 渲染配方文档外壳，协调作者候选、光栅/光追视图与来源反馈。
pub struct RenderRecipeDocument {
    pub viewport: WidgetId,
    pub toolbar: WidgetId,
    image: ExternalImageId,
    status: WidgetId,
    status_scroll: WidgetId,
    #[cfg(feature = "pathtrace")]
    trace: RecipeTraceView,
    #[cfg(feature = "pathtrace")]
    trace_buttons: [WidgetId; 4],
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
    // 仅保留用于比较未来 fresh Ready，不能作为 preview_matches 的资格来源。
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
        #[cfg(feature = "pathtrace")]
        let trace_buttons = {
            let raster = eui_components::edit_toolbar_button("光栅", "cell/resources/mesh-box");
            let trace = eui_components::edit_toolbar_button("光追", "cell/resources/camera");
            let pause = eui_components::edit_toolbar_button("暂停", "cell/actions/pause");
            let cancel = eui_components::edit_toolbar_button("取消", "cell/actions/stop");
            let ids = [raster.id(), trace.id(), pause.id(), cancel.id()];
            row.push(raster);
            row.push(trace);
            row.push(pause);
            row.push(cancel);
            ids
        };
        let toolbar = EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let tools =
            ViewportTools::new(Box::new(viewport), Box::new(toolbar)).expect("recipe tools");
        let mut status = eui::Label::new("请选择渲染配方；在右侧修改参数");
        status.set_theme_style(|_, style| style.font_size = 11.);
        let status_id = status.id();
        let mut status_scroll = eui::widgets::ScrollView::with_content(Box::new(status));
        status_scroll.set_padding(Vec2::ZERO);
        let status_scroll_id = status_scroll.id();
        let mut dock = eui::DockPanel::new();
        dock.set_center(tools);
        dock.set_bottom(eui::DockItem::new(
            status_scroll,
            eui::DockSize::Pixels(112.),
        ));
        (
            Box::new(dock),
            Self {
                viewport: viewport_id,
                toolbar: toolbar_id,
                image,
                status: status_id,
                status_scroll: status_scroll_id,
                #[cfg(feature = "pathtrace")]
                trace: RecipeTraceView::new(),
                #[cfg(feature = "pathtrace")]
                trace_buttons,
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
            #[cfg(feature = "pathtrace")]
            {
                self.trace.invalidate("配方视图已隐藏");
                port.clear_render_recipe_trace_preview(asset);
            }
            return;
        }
        let _ = port.request_render_recipe_author(asset);
        use crate::render_recipe_data::RecipePreviewBaselineState as BaselineState;
        match port.render_recipe_preview_baseline_state(asset) {
            BaselineState::PendingBusy => {
                self.baseline = None;
                self.identity = None;
                self.preview.invalidate("正在等待配方读取锁");
                #[cfg(feature = "pathtrace")]
                self.trace.hold_for_qualification();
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
                #[cfg(feature = "pathtrace")]
                {
                    self.trace.invalidate("配方来源或完整作者资格已失效");
                    port.clear_render_recipe_trace_preview(asset);
                }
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
                    #[cfg(feature = "pathtrace")]
                    self.trace.invalidate("配方完整作者基线已改变");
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
                    #[cfg(feature = "pathtrace")]
                    {
                        self.trace.invalidate(error);
                        port.clear_render_recipe_trace_preview(asset);
                    }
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
        #[cfg(feature = "pathtrace")]
        if self.trace.enabled {
            self.sync_trace(port, asset);
            self.refresh(ui);
            return;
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
                    self.capability = data.raster_capability_text();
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
    /// 只读派生反馈；过期文档不能接受其它租约的候选。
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
            #[cfg(feature = "pathtrace")]
            if self.trace.enabled {
                self.trace.hold_for_qualification();
            }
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
        // 同帧内 Host 候选反馈晚于来源同步。保留当前光栅失败/准备原因；
        // 仅有作者身份不代表引用的已保存依赖闭包已可渲染。
        #[cfg(feature = "pathtrace")]
        let raster = !self.trace.enabled;
        #[cfg(not(feature = "pathtrace"))]
        let raster = true;
        if raster && let Some(error) = self.preview.error() {
            self.message.push_str("\n光栅预览状态：");
            self.message.push_str(error);
        }
        self.refresh(ui);
        true
    }
    fn preview_matches(&self, data: &crate::render_recipe_data::RecipePreviewData) -> bool {
        self.preview_key_matches(data.key())
    }
    fn preview_key_matches(&self, k: &crate::render_recipe_data::RecipePreviewKey) -> bool {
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
        #[cfg(feature = "pathtrace")]
        if self.trace.enabled {
            return self
                .trace
                .qualified
                .then(|| self.trace.producer.presented_source_key())
                .flatten();
        }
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
        #[cfg(feature = "pathtrace")]
        {
            if let Err(error) = self.trace.retire_after_host_poll() {
                self.set_feedback_message(error);
            }
            if self.trace.enabled {
                let eligible = self.active
                    && self.identity.is_some()
                    && self.baseline.is_some()
                    && self.trace.qualified;
                let next = match self.trace.encode(frame, self.image, bounds, eligible) {
                    Err(error) => error,
                    Ok(_) => self.trace.status_text(),
                };
                self.set_feedback_message(next);
                return;
            }
        }
        if let Err(error) = self.preview.encode(frame, self.image, bounds) {
            self.message = error;
            self.preview_feedback_pending = true;
        }
    }
    pub fn suspend_gpu_preparation(&mut self) {
        self.preview.suspend_gpu_preparation();
        #[cfg(feature = "pathtrace")]
        self.trace.withdraw();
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
        #[cfg(feature = "pathtrace")]
        if self.trace.enabled || self.trace.producer.has_retiring_work() {
            return self.trace.frame_demand(self.active);
        }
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
    #[cfg(feature = "pathtrace")]
    fn set_feedback_message(&mut self, next: String) {
        if self.message != next {
            self.message = next;
            self.preview_feedback_pending = true;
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
    ) -> Result<bool, String> {
        if !self.active || a.kind != UiActionKind::Activated {
            return Ok(false);
        }
        #[cfg(feature = "pathtrace")]
        if self.trace_action(ui, port, asset, a.source) {
            return Ok(true);
        }
        if a.source != self.retry {
            return Ok(false);
        }
        self.identity = None;
        let retry = port.retry_render_recipe_author(asset);
        self.sync(ui, port, asset, true);
        retry
            .map(|_| true)
            .map_err(|error| format!("重新读取配方失败：{}", error.provider_message()))
    }
    #[cfg(feature = "pathtrace")]
    pub fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.trace.set_host_waker(wake);
    }
    /// Host 正常设备轮询后调用，隐藏/退休视图也须执行。
    #[cfg(feature = "pathtrace")]
    pub fn retire_trace_after_host_poll(&mut self) -> Result<bool, String> {
        let result = self.trace.retire_after_host_poll();
        if result.as_ref().is_ok_and(|changed| *changed) || result.is_err() {
            if self.trace.enabled {
                self.set_feedback_message(
                    result
                        .as_ref()
                        .err()
                        .cloned()
                        .unwrap_or_else(|| self.trace.status_text()),
                );
            }
        }
        result
    }
    #[cfg(feature = "pathtrace")]
    pub fn trace_external_cpu_upper_bytes(&self) -> u64 {
        self.trace.external_cpu_upper_bytes()
    }
    /// Host 合计其它所有保留配方文档；该数值不计入本视图 getter。
    #[cfg(feature = "pathtrace")]
    pub fn set_trace_other_document_cpu_upper_bytes(&mut self, bytes: u64) {
        self.trace.other_document_cpu = bytes;
    }
    #[cfg(feature = "pathtrace")]
    fn sync_trace(&mut self, port: &mut impl PreviewProjectPort, asset: AssetId) {
        self.preview.invalidate("正在使用光追预览");
        if self.identity.is_none() || self.baseline.is_none() {
            self.trace.invalidate("配方来源或完整作者资格已失效");
            port.clear_render_recipe_trace_preview(asset);
        } else if !self.trace.cancelled {
            port.request_render_recipe_trace_preview(asset);
            if let Some(error) = port.render_recipe_trace_preview_error(asset) {
                self.trace.invalidate(error);
                self.message = format!("光追不可用：{error}");
            } else if let Some(data) = port.render_recipe_trace_preview_data(asset) {
                if self.preview_key_matches(data.key()) {
                    match self.trace.producer.set_data(Some(data)) {
                        Ok(()) => {
                            self.trace.qualified = true;
                            self.trace.producer.set_paused(self.trace.paused);
                            self.capability = "光追原始采样 · 降噪 Off".into();
                            self.message = self.trace.status_text();
                        }
                        Err(error) => {
                            self.trace.qualified = false;
                            self.message = error;
                        }
                    }
                } else {
                    self.trace
                        .invalidate("Trace 配方基线、身份、租约或候选已过期");
                    self.message = "等待当前配方候选的光追输入".into();
                }
            } else {
                self.trace.hold_for_qualification();
                self.message = "正在准备光追 模型与环境…".into();
            }
        } else {
            self.message = "光追已取消；点击光追 重新开始".into();
        }
    }
    #[cfg(feature = "pathtrace")]
    fn trace_action(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        source: WidgetId,
    ) -> bool {
        let [raster, trace, pause, cancel] = self.trace_buttons;
        if source == raster {
            self.trace.enabled = false;
            self.trace.invalidate("已切换光栅预览");
            port.clear_render_recipe_trace_preview(asset);
        } else if source == trace {
            if !self.trace.enabled
                || self.trace.cancelled
                || self.trace.producer.status().state
                    == crate::trace_recipe_preview::TraceRecipeState::Failed
            {
                self.trace.enabled = true;
                self.trace.paused = false;
                self.trace.cancelled = false;
                let _ = self.trace.producer.set_data(None);
                self.trace.qualified = false;
            }
        } else if source == pause && self.trace.enabled && !self.trace.cancelled {
            self.trace.paused = !self.trace.paused;
            self.trace
                .producer
                .set_paused(self.trace.paused || !self.trace.qualified);
            if self.trace.paused {
                self.trace.withdraw();
            }
        } else if source == cancel && self.trace.enabled {
            self.trace.cancelled = true;
            self.trace.qualified = false;
            self.trace.producer.cancel();
            let _ = self.trace.producer.set_data(None);
            self.trace.withdraw();
            port.clear_render_recipe_trace_preview(asset);
        } else {
            return false;
        }
        self.sync(ui, port, asset, true);
        true
    }
    fn refresh(&self, ui: &mut DeclarativeUi) {
        #[cfg(feature = "pathtrace")]
        {
            self.refresh_trace_buttons(ui);
        }
        let changed = ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |w| {
                let label = w.as_any_mut().downcast_mut::<eui::Label>().unwrap();
                if label.text() == self.message {
                    return false;
                }
                label.set_text(self.message.clone());
                true
            })
            .unwrap_or(false);
        if changed {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.status_scroll, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::widgets::ScrollView>()
                        .unwrap()
                        .invalidate_content_layout();
                });
        }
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

    #[cfg(feature = "pathtrace")]
    #[test]
    fn continuing_snapshot_does_not_reserve_its_image_twice() {
        let mib = 1024 * 1024;
        let image = 87 * mib;
        let readback = image + TRACE_ARC_HEADER;
        let before = TraceCpuSnapshot::new([350 * mib], 0, 1, readback).unwrap();
        let allocated = TraceCpuSnapshot::new([350 * mib], image, 1, readback).unwrap();
        assert!(before.can_start_or_encode());
        assert!(!allocated.can_start_or_encode());

        let continuing = allocated.continuing_snapshot().unwrap();
        assert_eq!(continuing.peak, before.peak);
        assert_eq!(continuing.readback, before.readback);
        assert!(continuing.can_start_or_encode());
        // 其它文档及 retiring 图像仍是存量，不能随续块预留一起扣除。
        assert!(
            !continuing
                .with_other_documents(100 * mib)
                .unwrap()
                .can_start_or_encode()
        );
    }

    /// 配方文档测试 Host，提供作者正文、租约及读取/重试状态。
    struct Port {
        author: ProjectAuthorDocument,
        lease: RecipeViewLease,
        error: bool,
        requests: usize,
        retries: usize,
        busy: bool,
        unavailable: bool,
        #[cfg(feature = "pathtrace")]
        trace_data: Option<Arc<crate::trace_recipe_data::TraceRecipePreviewData>>,
        #[cfg(feature = "pathtrace")]
        trace_requests: usize,
        #[cfg(feature = "pathtrace")]
        trace_clears: usize,
        #[cfg(feature = "pathtrace")]
        trace_wanted: Option<AssetId>,
        #[cfg(feature = "pathtrace")]
        external_cpu: Vec<u64>,
    }
    impl PreviewProjectPort for Port {
        #[cfg(feature = "pathtrace")]
        fn request_render_recipe_trace_preview(&mut self, asset: AssetId) -> bool {
            self.trace_requests += 1;
            self.trace_wanted = Some(asset);
            true
        }
        #[cfg(feature = "pathtrace")]
        fn clear_render_recipe_trace_preview(&mut self, asset: AssetId) {
            if self.trace_wanted == Some(asset) {
                self.trace_clears += 1;
                self.trace_data = None;
                self.trace_wanted = None;
            }
        }
        #[cfg(feature = "pathtrace")]
        fn render_recipe_trace_preview_data(
            &self,
            _: AssetId,
        ) -> Option<Arc<crate::trace_recipe_data::TraceRecipePreviewData>> {
            self.trace_data.clone()
        }
        #[cfg(feature = "pathtrace")]
        fn set_render_recipe_trace_external_cpu_bytes(&mut self, bytes: u64) {
            self.external_cpu.push(bytes);
        }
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
    #[cfg(feature = "pathtrace")]
    include!("render_recipe_document_trace_tests.rs");
    /// 测试中未实现额外能力的 Host，用于核验默认 Unsupported 边界。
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
        let status = view.status_text().to_owned();
        let retry = UiAction::new(view.retry, UiActionKind::Activated);
        let error = view.action(&mut ui, &mut p, asset, &retry).unwrap_err();
        assert!(error.contains("recipe author read is unavailable"));
        assert_eq!(view.status_text(), status);
        assert!(view.author_identity().is_none());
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
                    bytes: Arc::new(a.encode().unwrap()).into(),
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
            #[cfg(feature = "pathtrace")]
            trace_data: None,
            #[cfg(feature = "pathtrace")]
            trace_requests: 0,
            #[cfg(feature = "pathtrace")]
            trace_clears: 0,
            #[cfg(feature = "pathtrace")]
            trace_wanted: None,
            #[cfg(feature = "pathtrace")]
            external_cpu: vec![],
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
        // 已消费读取可能拒绝 dirty 浮动依赖，而配方作者本身仍有效。
        // 同帧候选反馈不能掩盖这一错误。
        let dependency_error =
            "浮动模型/材质/纹理依赖有未保存作者修改；本预览仅消费保存版，作者状态保持";
        view.preview.invalidate(dependency_error);
        assert!(view.set_candidate(&mut ui, &candidate));
        assert!(view.status_text().contains(dependency_error));
        assert!(view.status_text().contains("未确认草稿"));
        assert!(view.preview.key().is_none());
        // 后续合格来源可以清除旧错误，不残留错误横幅。
        view.preview.set_data(None);
        assert!(view.set_candidate(&mut ui, &candidate));
        assert!(!view.status_text().contains(dependency_error));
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
        let retry = UiAction::new(view.retry, UiActionKind::Activated);
        assert_eq!(view.action(&mut ui, &mut port, asset, &retry), Ok(true));
        assert_eq!(port.retries, 1);
        assert_eq!(port.requests, before_requests + 1);
        assert!(view.author_identity().is_some());
        // 即使可见版本/租约相同，真实作者基线变化也不能复用旧 Draft。
        port.author.document.dirty = true;
        port.author.document.bytes = std::sync::Arc::new(
            cell_3d::render_recipe::RenderRecipeAsset::new()
                .encode()
                .unwrap(),
        )
        .into();
        view.sync(&mut ui, &mut port, asset, true);
        assert!(!view.set_candidate(&mut ui, &candidate));
        port.error = false;
        view.sync(&mut ui, &mut port, asset, true);
        view.sync(&mut ui, &mut port, asset, false);
        assert!(view.author_identity().is_none());
        assert!(!view.set_candidate(&mut ui, &candidate));
        assert_eq!(view.action(&mut ui, &mut port, asset, &retry), Ok(false));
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
        assert_ne!(root.id(), view.toolbar().expect("recipe toolbar"));
    }
}

#[cfg(feature = "pathtrace")]
const TRACE_CPU_CAP: u64 = 512 * 1024 * 1024;
#[cfg(feature = "pathtrace")]
const TRACE_FRAME_CPU_RESERVE: u64 = 16 * 1024 * 1024;
#[cfg(feature = "pathtrace")]
const TRACE_ARC_HEADER: u64 = 4 * std::mem::size_of::<usize>() as u64;
#[cfg(feature = "pathtrace")]
#[derive(Clone, Copy, Debug)]
/// 配方视图保留输入、回读及本地峰值的有界 CPU 记账快照。
struct TraceCpuSnapshot {
    retained: u64,
    readback: u64,
    peak: u64,
}
#[cfg(feature = "pathtrace")]
impl TraceCpuSnapshot {
    fn new(
        inputs: impl IntoIterator<Item = u64>,
        images: u64,
        jobs: usize,
        readback: u64,
    ) -> Result<Self, String> {
        use crate::trace_recipe_preview::TraceRecipePreview;
        if jobs > 2 {
            return Err("Trace job ownership exceeds two slots".into());
        }
        let input = inputs.into_iter().try_fold(0u64, |a, b| {
            a.checked_add(b).ok_or("Trace input CPU sum overflow")
        })?;
        let add = |a: u64, b: u64| {
            a.checked_add(b)
                .ok_or_else(|| "Trace CPU budget overflow".to_string())
        };
        let retained = add(
            add(input, images)?,
            TraceRecipePreview::new_job_cpu_upper_bytes() * jobs as u64,
        )?;
        if retained == 0 {
            return Ok(Self {
                retained: 0,
                readback: 0,
                peak: 0,
            });
        }
        let controls = TraceRecipePreview::new_job_cpu_upper_bytes() * (2 - jobs) as u64;
        let peak = add(
            add(add(retained, controls)?, readback)?,
            TRACE_FRAME_CPU_RESERVE,
        )?;
        Ok(Self {
            retained,
            readback,
            peak,
        })
    }
    fn continuing_snapshot(mut self) -> Result<Self, String> {
        // 完整私有数组已计入 retained；续块复用它，只预留最终 Arc 的开销。
        // 保留 readback 上界供新图像准入使用，不把已准入快照视为第二张图像。
        self.peak = self
            .peak
            .checked_sub(self.readback)
            .and_then(|bytes| bytes.checked_add(TRACE_ARC_HEADER))
            .ok_or("Trace snapshot continuation peak overflow")?;
        Ok(self)
    }
    fn with_other_documents(mut self, bytes: u64) -> Result<Self, String> {
        self.retained = self
            .retained
            .checked_add(bytes)
            .ok_or("Trace global CPU residency overflow")?;
        self.peak = self
            .peak
            .checked_add(bytes)
            .ok_or("Trace global CPU peak overflow")?;
        Ok(self)
    }
    fn can_start_or_encode(self) -> bool {
        self.peak > 0 && self.peak <= TRACE_CPU_CAP
    }
    fn admit_image(self, bytes: usize) -> Result<u64, String> {
        let bytes = (bytes as u64)
            .checked_add(TRACE_ARC_HEADER)
            .ok_or("Trace image bytes overflow")?;
        let peak = self
            .retained
            .checked_add(bytes)
            .and_then(|n| n.checked_add(TRACE_FRAME_CPU_RESERVE))
            .ok_or("Trace image peak overflow")?;
        if bytes > self.readback || peak > TRACE_CPU_CAP {
            return Err("Trace CPU 图像与旧输入共存超过 512 MiB 预算".into());
        }
        Ok(bytes)
    }
}
#[cfg(feature = "pathtrace")]
fn trace_batch_permission(
    client: &render::core::gpu_work::GpuWorkClient,
    wants: bool,
    cpu_admitted: bool,
) -> Option<render::core::gpu_work::GpuWorkPermit> {
    if wants && cpu_admitted {
        client.try_acquire()
    } else {
        client.withdraw();
        None
    }
}
#[cfg(feature = "pathtrace")]
fn hold_trace_batch_permit(
    permit: Option<render::core::gpu_work::GpuWorkPermit>,
    encoded: bool,
    register: impl FnOnce(render::core::gpu_work::GpuWorkPermit),
) {
    if encoded {
        if let Some(permit) = permit {
            register(permit);
        }
    }
}
/// 配方与模型文档共享可丢弃光追控制；
/// 两种视图沿同一路径进行 GPU 调度与 CPU 准入。
#[cfg(feature = "pathtrace")]
pub(crate) struct RecipeTraceView {
    pub(crate) enabled: bool,
    pub(crate) paused: bool,
    pub(crate) cancelled: bool,
    pub(crate) qualified: bool,
    pub(crate) producer: crate::trace_recipe_preview::TraceRecipePreview,
    admission: Option<(u64, render::core::gpu_work::GpuWorkClient)>,
    pub(crate) wake: Option<eui_winit::HostWaker>,
    pub(crate) other_document_cpu: u64,
    deferred: bool,
    actual_batch: Option<u32>,
}
#[cfg(feature = "pathtrace")]
impl RecipeTraceView {
    pub(crate) fn new() -> Self {
        Self {
            enabled: false,
            paused: false,
            cancelled: false,
            qualified: false,
            producer: Default::default(),
            admission: None,
            wake: None,
            other_document_cpu: 0,
            deferred: false,
            actual_batch: None,
        }
    }
    /// 保守本地峰值，不计其它文档，避免重复累计。
    pub(crate) fn external_cpu_upper_bytes(&self) -> u64 {
        self.cpu_snapshot().map_or(u64::MAX, |budget| budget.peak)
    }
    pub(crate) fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.producer.set_waker(Some(wake.clone()));
        if let Some((_, admission)) = &self.admission {
            admission.set_waker(Some(wake.clone()));
        }
        self.wake = Some(wake);
    }
    pub(crate) fn withdraw(&mut self) {
        #[cfg(all(feature = "pathtrace-denoise-oidn", target_os = "macos"))]
        self.producer.withdraw_metal_warmup();
        if let Some((_, client)) = &self.admission {
            client.withdraw();
        }
        self.deferred = false;
    }
    pub(crate) fn hold_for_qualification(&mut self) {
        self.qualified = false;
        self.producer.set_paused(true);
        self.withdraw();
    }
    pub(crate) fn invalidate(&mut self, reason: impl Into<String>) {
        self.qualified = false;
        self.producer.invalidate(reason);
        self.withdraw();
    }
    fn cpu_snapshot(&self) -> Result<TraceCpuSnapshot, String> {
        use render::pathtrace::tracer::TraceImage;
        let owners = self.producer.retained_inputs();
        let mut max_readback = 0u64;
        // GPU-only model fronts never need an export snapshot. While the
        // optional pass owns a frame it is charged exactly once in images.
        if self.producer.model_sample_size().is_none() {
            for data in &owners {
                let bytes = TraceImage::readback_layout_bytes_with_catcher(
                    data.output().size[0],
                    data.output().size[1],
                    data.settings().debug_mode,
                    data.settings().shadow_catcher.is_some(),
                )? as u64;
                max_readback = max_readback.max(
                    bytes
                        .checked_add(TRACE_ARC_HEADER)
                        .ok_or("Trace image upper overflow")?,
                );
            }
        }
        #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
        if let Some([w, h]) = self.producer.final_readback_size() {
            // Viewport snapshots use device pixels, not the bounded logical
            // dimensions of the host qualification request.
            max_readback = TraceImage::readback_layout_bytes_with_catcher(
                w,
                h,
                0,
                owners
                    .iter()
                    .any(|data| data.settings().shadow_catcher.is_some()),
            )? as u64
                + TRACE_ARC_HEADER;
        }
        let budget = TraceCpuSnapshot::new(
            owners
                .iter()
                .map(|data| data.retained_owned_cpu_upper_bytes()),
            self.producer.retained_image_cpu_bytes()?,
            self.producer.retained_job_count(),
            max_readback,
        )?;
        if self.producer.has_admitted_snapshot() {
            budget.continuing_snapshot()
        } else {
            Ok(budget)
        }
    }
    pub(crate) fn retire_after_host_poll(&mut self) -> Result<bool, String> {
        // 即使准入快照不可用，也须允许旧回执不经解码排空；
        // 只有新图像分配需要此预算。
        let budget = self
            .cpu_snapshot()
            .and_then(|budget| budget.with_other_documents(self.other_document_cpu));
        self.producer.retire_with_image_admission(
            |bytes| budget.as_ref().map_err(Clone::clone)?.admit_image(bytes),
            |image, admitted| {
                let actual = (image.retained_layout_bytes()? as u64)
                    .checked_add(TRACE_ARC_HEADER)
                    .ok_or("Trace image actual overflow")?;
                if actual > admitted {
                    return Err("Trace CPU 图像 capacity 超过事前准入".into());
                }
                Ok(std::sync::Arc::new(image))
            },
        )
    }
    pub(crate) fn encode(
        &mut self,
        frame: &mut eui_winit::UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: math::Rect,
        eligible: bool,
    ) -> Result<bool, String> {
        use crate::trace_recipe_preview::TraceRecipeAllowance;
        use render::core::gpu_work::{GpuWorkPriority, GpuWorkScheduler};
        let generation = frame.context.device_resources().budget().generation();
        if self
            .admission
            .as_ref()
            .is_none_or(|(old, _)| *old != generation)
        {
            self.withdraw();
            let client = frame
                .context
                .device_resources()
                .shared(GpuWorkScheduler::default)
                .register(GpuWorkPriority::Interactive);
            client.set_waker(self.wake.clone());
            self.admission = Some((generation, client));
        }
        if !eligible || self.cancelled {
            self.withdraw();
            frame.images.unregister(image);
            return Ok(false);
        }
        #[cfg(all(feature = "pathtrace-denoise-oidn", target_os = "macos"))]
        self.producer.prepare_metal();
        #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
        if self.producer.needs_final_admission()
            && let Ok(budget) = self.cpu_snapshot()
        {
            let free = TRACE_CPU_CAP
                .saturating_sub(budget.peak)
                .saturating_sub(self.other_document_cpu);
            self.producer.prepare_final(free);
        }
        // 暂停 Core 的 needs_encode 仅表示有界收尾，不是新采样。
        let wants_work =
            self.producer.needs_encode() || (!self.paused && self.producer.waiting_for_admission());
        let budget = match self
            .cpu_snapshot()
            .and_then(|budget| budget.with_other_documents(self.other_document_cpu))
        {
            Ok(budget) => budget,
            Err(error) => {
                self.invalidate(error.clone());
                frame.images.unregister(image);
                return Err(error);
            }
        };
        if wants_work
            && (!budget.can_start_or_encode()
                || frame.resources.limits().cpu_prepare_bytes > TRACE_FRAME_CPU_RESERVE)
        {
            self.invalidate("Trace 输入、旧图像、新批次峰值超过 512 MiB CPU 预算");
            frame.images.unregister(image);
            return Err("Trace 输入、旧图像、新批次峰值超过 512 MiB CPU 预算".into());
        }
        let client = &self.admission.as_ref().unwrap().1;
        let quantum = client.priority().pixel_quantum();
        let permit = trace_batch_permission(client, wants_work, budget.can_start_or_encode());
        self.deferred = wants_work && permit.is_none();
        let admitted = permit.is_some() && budget.can_start_or_encode();
        let result = self.producer.encode_with_batch_cap(
            frame,
            image,
            bounds,
            TraceRecipeAllowance {
                start_job: admitted,
                encode_batch: admitted,
            },
            quantum,
        );
        // 包括真实批次编码后返回 Err 的情况。
        // 未提交 encoder 析构时释放捕获 permit，已提交批次则持有到完成。
        hold_trace_batch_permit(permit, self.producer.last_encode_had_batch(), |permit| {
            frame.encoder.on_submitted_work_done(move || drop(permit));
        });
        let work = result?;
        // Other producers can consume the dynamic upload allowance after the
        // scheduler grants a slot. No batch means no completion wake this frame.
        if admitted && !work.encoded_batch && self.producer.needs_encode() {
            self.deferred = true;
        }
        self.actual_batch = work.sampling_pixels.or(self.actual_batch);
        Ok(work.resolved)
    }
    pub(crate) fn frame_demand(&self, active: bool) -> eui_winit::FrameDemand {
        eui_winit::FrameDemand {
            cpu_preparation_pending: (active
                && self.enabled
                && self.qualified
                && !self.cancelled
                && (self.producer.needs_encode()
                    || (!self.paused && self.producer.waiting_for_admission())))
                || self.producer.has_retiring_work(),
            budget_deferred: active && self.qualified && self.deferred,
            ..Default::default()
        }
    }
    pub(crate) fn status_text(&self) -> String {
        use crate::trace_recipe_preview::TraceRecipeState as State;
        if self.cancelled {
            return "光追已取消；点击光追 重新开始".into();
        }
        let s = self.producer.status();
        if let Some(error) = s.error {
            return format!("光追不可用：{error}");
        }
        if !self.qualified {
            return "光追正在等待当前配方资格，采样已暂停".into();
        }
        let label = if self.paused {
            "已暂停"
        } else {
            match s.state {
                State::Empty => "等待输入",
                State::WaitingAdmission => "等待准入",
                State::Preparing => "准备中",
                State::Running => "采样中",
                State::Partial => "渐进预览",
                State::Paused => "已暂停",
                State::Complete => "采样完成",
                State::Cancelled => "已取消",
                State::Failed => "不可用",
            }
        };
        let front = s.presented.map_or_else(
            || "前台图像尚未完成".into(),
            |v| {
                let candidate = s
                    .presented_source
                    .as_ref()
                    .map_or(0, |key| key.candidate_generation);
                format!("前台候选 {candidate} / epoch {}", v.epoch)
            },
        );
        let requested = self
            .producer
            .retained_inputs()
            .into_iter()
            .find(|d| s.desired.as_ref() == Some(d.key()))
            .map_or(0, |d| d.output().batch_pixels);
        format!(
            "光追 · {label} · 工作 epoch {} · {}/{} SPP\n{front} · 批次请求 {requested} / 公平上限 {} / 最近实际 {} 像素 · 降噪 Off",
            s.working_epoch.unwrap_or(0),
            s.completed_spp,
            s.target_spp,
            requested.min(render::core::gpu_work::GpuWorkPriority::Interactive.pixel_quantum()),
            self.actual_batch.unwrap_or(0)
        )
    }
}

#[cfg(feature = "pathtrace")]
impl RenderRecipeDocument {
    fn refresh_trace_buttons(&self, ui: &mut DeclarativeUi) {
        let labels = [
            if self.trace.enabled {
                "光栅"
            } else {
                "光栅 · 当前"
            },
            if self.trace.enabled {
                "光追 · 当前"
            } else {
                "光追"
            },
            if self.trace.paused {
                "恢复"
            } else {
                "暂停"
            },
            "取消",
        ];
        for (i, id) in self.trace_buttons.iter().copied().enumerate() {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let button = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                    button.set_label(labels[i]);
                    button.set_enabled(
                        self.active && (i < 2 || self.trace.enabled && !self.trace.cancelled),
                    );
                });
        }
    }
}
