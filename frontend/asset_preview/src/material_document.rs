//! 可丢弃材质文档视图；资源读取归项目控制器。
use crate::material_overlay::{
    MaterialPreviewLease, MaterialPreviewOverlay, MaterialPreviewSourceKind,
    MaterialPreviewSourceStatus,
};
use crate::{
    material_data::{MaterialPreviewData, MaterialPreviewInput, MaterialPreviewSource},
    material_preview::{MaterialPreview, PreviewShape},
    project_port::PreviewProjectPort,
};
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId,
    WidgetRef,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportNavigationAction};
use math::{Rect, Vec2};
use std::sync::Arc;

/// 材质文档的展示台、工具和来源反馈，显式区分作者、草稿与不可用状态。
pub struct MaterialDocument {
    pub viewport: WidgetId,
    pub toolbar: WidgetId,
    image: ExternalImageId,
    model_select: WidgetId,
    ground: WidgetId,
    #[cfg(feature = "pathtrace")]
    trace: WidgetId,
    status: WidgetId,
    status_scroll: WidgetId,
    commands: Vec<(WidgetId, &'static str)>,
    models: Vec<(AssetId, String)>,
    selected_model: Option<AssetId>,
    preview: MaterialPreview,
    data: Option<Arc<MaterialPreviewData>>,
    source_update: Option<(MaterialPreviewLease, Result<MaterialPreviewInput, String>)>,
    target_asset: Option<AssetId>,
    active: bool,
    exposure_ev: f32,
    message: String,
    render_error: Option<String>,
    preview_read_error: Option<String>,
    feedback_pending: bool,
    author_feedback: String,
    overlay_update: Result<Option<MaterialPreviewOverlay>, String>,
    overlay_lease: Option<MaterialPreviewLease>,
}

impl MaterialDocument {
    pub fn new() -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_theme_background(Some(|theme| scene_view::viewport_palette(theme).studio));
        viewport.set_blender_navigation(true);
        viewport.set_alt("材质预览 · 中键环绕，Shift + 中键平移，滚轮缩放");
        let viewport_id = viewport.id();
        let mut models = eui::Select::from_options(shape_options(&[]));
        models.set_value(Some("sphere"));
        models.set_theme_style(|_, style| {
            style.size = Vec2::new(190., 28.);
            style.popup_width = 360.;
            style.font_size = 12.;
        });
        models.set_show_search(true);
        let model_select = models.id();
        let mut ground = eui::Checkbox::new("地面");
        ground.set_checked(true);
        let ground_id = ground.id();
        let mut row = eui::WrapBox::new();
        row.set_padding(Vec2::new(6., 4.));
        row.set_spacing(Vec2::new(5., 4.));
        row.push(models);
        let mut commands = Vec::new();
        for (label, key, icon) in [
            ("导入模型", "scene-import", "cell/resources/model"),
            ("适应", "fit", "cell/navigation/fit-view"),
            ("曝光 −", "darker", "cell/navigation/zoom-out"),
            ("曝光 +", "brighter", "cell/navigation/zoom-in"),
            ("重试", "retry", "cell/navigation/refresh"),
        ] {
            let button = eui_components::edit_toolbar_button(label, icon);
            commands.push((button.id(), key));
            row.push(button);
        }
        row.push(ground);
        #[cfg(feature = "pathtrace")]
        let trace = {
            let checkbox = eui::Checkbox::new("交互光追");
            let id = checkbox.id();
            row.push(checkbox);
            id
        };
        let toolbar = eui_components::EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let tools = eui_components::ViewportTools::new(Box::new(viewport), Box::new(toolbar))
            .expect("material preview toolbar");
        let mut status = eui::Label::new("正在读取材质…");
        status.set_theme_style(|_, style| style.font_size = 11.);
        let status_id = status.id();
        let mut status_scroll = eui::widgets::ScrollView::with_content(Box::new(status));
        status_scroll.set_padding(Vec2::ZERO);
        let status_scroll_id = status_scroll.id();
        let mut dock = eui::DockPanel::new();
        dock.set_center(tools);
        dock.set_bottom(eui::DockItem::new(
            status_scroll,
            eui::DockSize::Pixels(72.),
        ));
        (
            Box::new(dock),
            Self {
                viewport: viewport_id,
                toolbar: toolbar_id,
                image,
                model_select,
                ground: ground_id,
                #[cfg(feature = "pathtrace")]
                trace,
                status: status_id,
                status_scroll: status_scroll_id,
                commands,
                models: Vec::new(),
                selected_model: None,
                preview: MaterialPreview::for_viewport(),
                data: None,
                source_update: None,
                target_asset: None,
                active: false,
                exposure_ev: 0.,
                message: String::new(),
                render_error: None,
                preview_read_error: None,
                feedback_pending: false,
                author_feedback: String::new(),
                overlay_update: Ok(None),
                overlay_lease: None,
            },
        )
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        active: bool,
    ) {
        self.active = active;
        self.target_asset = Some(asset);
        if self
            .source_update
            .as_ref()
            .is_some_and(|(_, v)| v.as_ref().is_ok_and(|v| v.source.material_asset() != asset))
        {
            let lease = self.source_update.as_ref().unwrap().0;
            self.set_material_source(lease, Err("作者预览目标已切换，等待当前来源".into()));
        }
        if !active {
            return;
        }
        let models = controller.material_preview_models();
        if models != self.models {
            self.models = models;
            // 自定义模型移除后保留明确缺失选项，不擅自替换几何。
            let selected = self.shape_key();
            let mut options = shape_options(&self.models);
            if let Some(id) = self
                .selected_model
                .filter(|id| !self.models.iter().any(|(candidate, _)| candidate == id))
            {
                options.push(eui::SelectOption::new(
                    format!("model:{id}"),
                    "模型已不可用",
                ));
            }
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.model_select, |widget| {
                    let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                    select.set_option_items(options);
                    select.set_value(Some(&selected));
                });
        }
        controller.request_material_preview(asset, self.selected_model);
        let selected = self.shape_key();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.model_select, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Select>()
                    .unwrap()
                    .set_value(Some(&selected));
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ground, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Checkbox>()
                    .unwrap()
                    .set_checked(self.preview.ground());
            });
        if let Some((id, _)) = self
            .commands
            .iter()
            .find(|(_, command)| *command == "scene-import")
        {
            let enabled = controller.can_modify_project() && !controller.has_pending_operation();
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_enabled(enabled);
                });
        }
        let data = controller.material_preview_data(asset);
        if self.source_update.is_none()
            && self
                .data
                .as_ref()
                .zip(data.as_ref())
                .is_none_or(|(a, b)| !Arc::ptr_eq(a, b))
        {
            self.render_error = None;
        }
        self.data = data;
        self.preview_read_error = controller.material_preview_error(asset).map(str::to_owned);
        self.refresh_source_message(ui);
    }

    /// 从已接受读取投影刷新来源/参数标签。
    /// 标量更新不查询 Project 端口，也不重新解析作者字节。
    pub fn refresh_source_message(&mut self, ui: &mut DeclarativeUi) {
        let source_status = self.preview_source_status();
        let message = if let Some(error) = &source_status.reason {
            format!("材质预览不可用：{error}")
        } else if let Some(error) = self
            .preview_read_error
            .as_deref()
            .filter(|_| self.source_update.is_none())
        {
            format!("材质预览失败：{error}")
        } else if let Some(error) = &self.render_error {
            format!("材质预览失败：{error}")
        } else if self.preview.resources_pending() {
            "材质预览资源准备中；当前画面尚未切换到新候选".into()
        } else if let Ok(Some(input)) = self.effective_input() {
            let material = input.source.baseline_metadata().ok();
            let description = match &self.overlay_update {
                Ok(Some(overlay)) if source_status.eligible => {
                    let parameters = overlay.parameters();
                    format!(
                        "PBR · 金属度 {:.2} · 粗糙度 {:.2}",
                        parameters.metallic, parameters.roughness
                    )
                }
                _ => match material.and_then(|material| material.model.base_parameters()) {
                    Some(parameters) => format!(
                        "PBR · 金属度 {:.2} · 粗糙度 {:.2}",
                        parameters.metallic, parameters.roughness
                    ),
                    None => match material.map(|material| &material.model) {
                        Some(cell_3d::asset::MaterialModel::Unlit { .. }) => "无光照材质".into(),
                        Some(cell_3d::asset::MaterialModel::MatCap { .. }) => "MatCap 材质".into(),
                        _ => "材质".into(),
                    },
                },
            };
            let current_material = self
                .overlay_update
                .as_ref()
                .ok()
                .and_then(|overlay| overlay.as_ref())
                .filter(|_| source_status.eligible)
                .map(|overlay| overlay.metadata().as_ref())
                .or_else(|| material.map(Arc::as_ref));
            let parameters_only = source_status.kind == MaterialPreviewSourceKind::AuthorParameters;
            let approximation = (!parameters_only)
                .then(|| crate::render_recipe_data::raster_approximation_text(current_material))
                .flatten();
            let description = match approximation {
                Some(note) => format!("{description}\n{note}"),
                None => description,
            };
            let texture_count = self
                .overlay_update
                .as_ref()
                .ok()
                .and_then(|overlay| overlay.as_ref())
                .map(|overlay| overlay.metadata().textures.len())
                .or_else(|| material.map(|m| m.textures.len()))
                .unwrap_or(0);
            let texture_status = if parameters_only {
                format!("{texture_count} 张作者贴图待加载 · 当前仅显示基础 PBR 参数")
            } else {
                format!("{texture_count} 张贴图")
            };
            format!(
                "{description}\n{texture_status} · 曝光 {:+.1} EV\n中键环绕 / Shift + 中键平移 / 滚轮缩放",
                self.exposure_ev
            )
        } else {
            "正在读取材质与模型…".into()
        };
        let source_label = match source_status.kind {
            MaterialPreviewSourceKind::Saved => "保存版本",
            MaterialPreviewSourceKind::AuthorParameters => "作者基础参数 · 贴图准备中",
            MaterialPreviewSourceKind::Author => "作者参数",
            MaterialPreviewSourceKind::Draft => "临时参数草稿",
            MaterialPreviewSourceKind::Submitted => "已提交候选 · 等待回执",
            MaterialPreviewSourceKind::Unavailable => "来源未就绪",
        };
        let message = format!("{message} · 预览：{source_label}");
        let message = if self.author_feedback.is_empty() {
            message
        } else {
            format!("{message} · {}", self.author_feedback)
        };
        let message = if self.preview.trace_status().is_empty() {
            message
        } else {
            format!("{message} · {}", self.preview.trace_status())
        };
        self.set_message(ui, message);
    }

    /// Host 提供的展示状态，不能替代预览作者数据。
    pub fn set_author_feedback(&mut self, message: Option<String>) {
        self.author_feedback = message.unwrap_or_default();
    }
    /// Host 的显式选择：None 表示 Saved，Err 表示不可用，绝不回落到 Saved。
    pub fn set_material_overlay(
        &mut self,
        lease: MaterialPreviewLease,
        update: Result<Option<MaterialPreviewOverlay>, String>,
    ) {
        let same = self.overlay_lease == Some(lease)
            && match (&self.overlay_update, &update) {
                (Ok(None), Ok(None)) => true,
                (Ok(Some(a)), Ok(Some(b))) => a.same_update(b),
                (Err(a), Err(b)) => a == b,
                _ => false,
            };
        if same {
            return;
        }
        self.overlay_lease = Some(lease);
        self.overlay_update = match update {
            Ok(overlay) => match self.preview.set_material_overlay(lease, overlay.clone()) {
                Ok(()) => Ok(overlay),
                Err(error) => Err(error),
            },
            Err(error) => {
                self.preview.suspend_gpu_preparation();
                Err(error)
            }
        };
        self.render_error = None;
    }
    pub fn preview_source_status(&self) -> MaterialPreviewSourceStatus {
        let unavailable = |reason: String| MaterialPreviewSourceStatus {
            kind: MaterialPreviewSourceKind::Unavailable,
            eligible: false,
            version: None,
            generation: None,
            reason: Some(reason),
        };
        if let Err(error) = &self.overlay_update {
            return unavailable(error.clone());
        }
        if self
            .source_update
            .as_ref()
            .is_some_and(|(source_lease, _)| {
                self.overlay_lease
                    .is_some_and(|bound| bound != *source_lease)
            })
        {
            return unavailable("预览会话或视图已变化，请重新读取".into());
        }
        let input = match self.effective_input() {
            Err(error) => return unavailable(error),
            Ok(None) => {
                return if self.overlay_update.as_ref().is_ok_and(|v| v.is_some()) {
                    unavailable("等待完整材质来源闭包".into())
                } else {
                    MaterialPreviewSourceStatus {
                        kind: MaterialPreviewSourceKind::Saved,
                        eligible: false,
                        version: None,
                        generation: None,
                        reason: None,
                    }
                };
            }
            Ok(Some(input)) => input,
        };
        if let Err(error) = input.validate().and_then(|()| {
            crate::material_preview::validate_render_sources(
                &input.source,
                input.model.as_ref(),
                self.preview.shape(),
            )
        }) {
            return unavailable(error);
        }
        if self
            .target_asset
            .is_some_and(|asset| input.source.material_asset() != asset)
        {
            return unavailable("材质来源与当前文档不匹配".into());
        }
        if let Some(error) = &self.render_error {
            return unavailable(error.clone());
        }
        if let Ok(Some(overlay)) = &self.overlay_update {
            let lease = self
                .source_update
                .as_ref()
                .map(|(lease, _)| *lease)
                .or(self.overlay_lease)
                .unwrap_or(overlay.lease());
            if let Err(error) = overlay.validate_render_source(&input.source, lease) {
                return unavailable(error);
            }
            return overlay.status();
        }
        match &input.source {
            MaterialPreviewSource::AuthorParameters(anchor) => {
                let key = anchor.key();
                MaterialPreviewSourceStatus {
                    kind: MaterialPreviewSourceKind::AuthorParameters,
                    eligible: true,
                    version: Some(crate::material_inspector::MaterialAuthorVersion {
                        project: key.project,
                        asset: key.asset,
                        project_revision: key.project_revision,
                        author_revision: key.author_revision,
                    }),
                    generation: None,
                    reason: None,
                }
            }
            MaterialPreviewSource::Saved(_) => MaterialPreviewSourceStatus {
                kind: MaterialPreviewSourceKind::Saved,
                eligible: true,
                version: None,
                generation: None,
                reason: None,
            },
            MaterialPreviewSource::Draft { .. } => {
                unavailable("Draft 来源尚无完整候选显示资格".into())
            }
            MaterialPreviewSource::ModelBinding { .. } => {
                unavailable("模型材质绑定仅用于模型预览".into())
            }
            MaterialPreviewSource::Author(proof) => {
                let key = proof.key();
                MaterialPreviewSourceStatus {
                    kind: MaterialPreviewSourceKind::Author,
                    eligible: true,
                    version: Some(crate::material_inspector::MaterialAuthorVersion {
                        project: key.project,
                        asset: key.asset,
                        project_revision: key.project_revision,
                        author_revision: key.author_revision,
                    }),
                    generation: None,
                    reason: None,
                }
            }
        }
    }
    fn effective_input(&self) -> Result<Option<MaterialPreviewInput>, String> {
        match &self.source_update {
            Some((_, update)) => update.clone().map(Some),
            None => Ok(self
                .data
                .as_ref()
                .map(|data| MaterialPreviewInput::saved(data))),
        }
    }
    /// Host 显式选择来源；Err 退役派生资源，不能回落到 Saved。
    /// 此处接收已重新授权的 proof，不执行 Project I/O。
    pub fn set_material_source(
        &mut self,
        lease: MaterialPreviewLease,
        update: Result<MaterialPreviewInput, String>,
    ) {
        let update = update.and_then(|input| {
            input.validate()?;
            if self
                .target_asset
                .is_some_and(|asset| input.source.material_asset() != asset)
            {
                return Err("材质来源与当前文档不匹配".into());
            }
            Ok(input)
        });
        let same = self.source_update.as_ref().is_some_and(|(old, value)| {
            *old == lease
                && match (value, &update) {
                    (Ok(a), Ok(b)) => a.same_owner(b),
                    (Err(a), Err(b)) => a == b,
                    _ => false,
                }
        });
        if same {
            return;
        }
        if update.is_err() {
            self.preview.clear_resources();
        } else {
            self.preview.suspend_gpu_preparation();
        }
        self.source_update = Some((lease, update));
        self.render_error = None;
        self.feedback_pending = true;
    }

    fn set_message(&mut self, ui: &mut DeclarativeUi, message: String) {
        if self.message == message {
            return;
        }
        self.message = message.clone();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(message);
            });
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

    fn shape_key(&self) -> String {
        match self.selected_model {
            Some(id) => format!("model:{id}"),
            None if self.preview.shape() == PreviewShape::Cylinder => "cylinder".into(),
            None => "sphere".into(),
        }
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        action: &UiAction,
    ) -> bool {
        if !self.active {
            return false;
        }
        if action.source == self.model_select && action.kind == UiActionKind::SelectionChanged {
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return false;
            };
            let (shape, model) = match key.as_str() {
                "sphere" => (PreviewShape::Sphere, None),
                "cylinder" => (PreviewShape::Cylinder, None),
                _ => {
                    let Some(id) = key
                        .strip_prefix("model:")
                        .and_then(|value| value.parse::<AssetId>().ok())
                    else {
                        return false;
                    };
                    if !self.models.iter().any(|(candidate, _)| *candidate == id) {
                        return false;
                    }
                    (PreviewShape::Model, Some(id))
                }
            };
            let model_changed = self.selected_model != model;
            self.selected_model = model;
            self.preview.set_shape(shape);
            self.preview.fit_requested = true;
            self.render_error = None;
            // 内置形状变化保留原材质/模型资格；
            // 只有换成另一已保存模型才需要新的来源闭包。
            if model_changed {
                self.data = None;
                if let Some((lease, _)) = &self.source_update {
                    self.set_material_source(*lease, Err("等待所选模型的同版本作者闭包".into()));
                }
                controller.request_material_preview(asset, model);
            }
            return true;
        }
        #[cfg(feature = "pathtrace")]
        if action.source == self.trace
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = action.value
        {
            self.preview.set_trace_enabled(value);
            self.feedback_pending = true;
            return true;
        }
        if action.source == self.ground
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = action.value
        {
            self.preview.set_ground(value);
            return true;
        }
        if action.kind == UiActionKind::Activated
            && let Some((_, command)) = self.commands.iter().find(|(id, _)| *id == action.source)
        {
            match *command {
                "fit" => {
                    self.preview.fit_requested = true;
                }
                "darker" => self.exposure_ev = (self.exposure_ev - 0.5).max(-4.),
                "brighter" => self.exposure_ev = (self.exposure_ev + 0.5).min(4.),
                "retry" => {
                    self.render_error = None;
                    self.preview.clear_resources();
                    controller.retry_material_preview(asset, self.selected_model);
                }
                _ => return false,
            }
            self.preview.set_exposure(2_f32.powf(self.exposure_ev));
            return true;
        }
        let drag = ImageViewportAction::from_ui(action, self.viewport);
        let navigation = ViewportNavigationAction::from_ui(action, self.viewport);
        if drag.is_some() || navigation.is_some() {
            let size = ui
                .runtime()
                .scene()
                .with_widget(self.viewport, |w| w.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            let result = match navigation {
                Some(
                    ViewportNavigationAction::FrameAll | ViewportNavigationAction::FrameSelection,
                ) => {
                    self.preview.fit_requested = true;
                    Ok(())
                }
                Some(navigation) => crate::viewport_navigation::apply_navigation(
                    &mut self.preview.orbit,
                    size,
                    navigation,
                ),
                None => crate::viewport_navigation::move_camera(
                    &mut self.preview.orbit,
                    size,
                    drag.unwrap().intent(),
                )
                .map(|_| ()),
            };
            if let Err(error) = result {
                self.set_message(ui, error.to_string());
            }
            return true;
        }
        false
    }

    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        if !self.preview_source_status().eligible {
            self.preview.suspend_gpu_preparation();
            frame.images.unregister(self.image);
            return;
        }
        if !self.active {
            return;
        }
        if self.render_error.is_some() {
            return;
        }
        let Ok(Some(input)) = self.effective_input() else {
            frame.images.unregister(self.image);
            return;
        };
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        let lease = self
            .source_update
            .as_ref()
            .map(|(lease, _)| *lease)
            .or(self.overlay_lease)
            .unwrap_or(MaterialPreviewLease {
                session_generation: 0,
                view_generation: 0,
            });
        // 预览失败只属于当前标签页，不影响 Scene 编辑器写入门禁。
        let resources_pending = self.preview.resources_pending();
        let trace_status = self.preview.trace_status().to_owned();
        if let Err(error) = self
            .preview
            .encode_source(frame, self.image, bounds, &input, lease)
        {
            frame.images.unregister(self.image);
            self.render_error = Some(error);
            self.feedback_pending = true;
        }
        if resources_pending != self.preview.resources_pending()
            || trace_status != self.preview.trace_status()
        {
            // GPU 准备可能在作者/读取投影稳定后才完成；
            // 即使没有新输入也须发布这次状态变化。
            self.feedback_pending = true;
        }
    }

    pub fn feedback_pending(&self) -> bool {
        self.feedback_pending
    }

    pub fn suspend_gpu_preparation(&mut self) {
        self.preview.suspend_gpu_preparation();
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        if !self.active || self.render_error.is_some() {
            return Default::default();
        }
        let mut demand = self.preview.trace_frame_demand();
        demand.merge(eui_winit::FrameDemand {
            cpu_preparation_pending: self.preview.cpu_preparation_pending(),
            budget_deferred: self.preview.budget_deferred(),
            ..Default::default()
        });
        demand
    }
    pub fn image(&self) -> ExternalImageId {
        self.image
    }

    pub fn is_ready(&self) -> bool {
        self.preview_source_status().eligible
    }

    pub fn external_command(&self, action: &UiAction) -> Option<&'static str> {
        self.commands
            .iter()
            .find(|(id, command)| *id == action.source && *command == "scene-import")
            .map(|(_, command)| *command)
    }

    pub fn flush_feedback(&mut self, ui: &mut DeclarativeUi) {
        if !self.feedback_pending {
            return;
        }
        self.feedback_pending = false;
        if let Some(error) = &self.render_error {
            self.set_message(ui, format!("材质预览失败：{error}"));
        } else {
            self.refresh_source_message(ui);
        }
    }
}

fn shape_options(models: &[(AssetId, String)]) -> Vec<eui::SelectOption> {
    let mut options = vec![
        eui::SelectOption::new("sphere", "球体"),
        eui::SelectOption::new("cylinder", "圆柱"),
    ];
    options.extend(
        models.iter().map(|(id, name)| {
            eui::SelectOption::new(format!("model:{id}"), format!("模型 · {name}"))
        }),
    );
    options
}

#[cfg(test)]
#[path = "material_document_overlay_tests.rs"]
mod overlay_tests;
