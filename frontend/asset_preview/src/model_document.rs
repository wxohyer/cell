//! 模型查看和播放属于临时视图状态；来源读取全部归 ProjectController。
use crate::model_controls::{ControlMaterial, ControlTab, ModelControlState};
use crate::model_hierarchy::{ModelHierarchyAction, ModelHierarchyState};
use crate::{
    model_data::ModelPreviewData,
    model_preview::{ModelPreview, ModelPreviewSource},
    project_port::PreviewProjectPort,
};
use cell_3d::{
    animation::{LoopMode, PlaybackSession},
    asset::ModelAsset,
    projection::ResourceVersion,
};
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{DeclarativeUi, UiAction, UiActionKind, UiActionValue, Widget, WidgetId, WidgetRef};
use eui_components::{ImageViewport, ImageViewportAction, ViewportNavigationAction};
use math::{Rect, Vec2};
use render::three_d::StudioEnvironment;
use std::sync::Arc;

#[cfg(feature = "pathtrace")]
#[path = "model_document_trace.rs"]
mod trace;

#[path = "model_document_controls.rs"]
mod controls;
use controls::DisplayMode;

fn studio_background(theme: &eui::Theme) -> math::Color32 {
    scene_view::viewport_palette(theme).studio
}

/// 模型/Gaussian 文档的视口、导航、动画回放和可选暂停姿态光追协调者。
pub struct ModelDocument {
    #[cfg(feature = "pathtrace")]
    trace: trace::ModelTrace,
    pub viewport: WidgetId,
    image: ExternalImageId,
    placeholder_visibility: WidgetId,
    mode_switch: WidgetId,
    mode: DisplayMode,
    controls: ModelControlState,
    builtin_environment: Option<Arc<crate::model_lighting::ModelEnvironment>>,
    custom_environment: Option<Arc<crate::model_lighting::ModelEnvironment>>,
    selected_materials: std::cell::OnceCell<(String, Vec<ControlMaterial>)>,
    camera_range: [(f32, f32); 2],
    selected_clip: Option<ResourceVersion>,
    playback: PlaybackSession,
    preview: ModelPreview,
    hierarchy: ModelHierarchyState,
    hierarchy_version: Option<ResourceVersion>,
    model_load_error: Option<String>,
    all_meshes_hidden: bool,
    data: Option<Arc<ModelPreviewData>>,
    active: bool,
    exposure: f32,
    environment_intensity: f32,
    environment_rotation: f32,
    render_error: Option<String>,
    message: String,
    feedback_pending: bool,
}

impl ModelDocument {
    pub fn new() -> (WidgetRef, Self) {
        Self::new_with_local_toolbar(true)
    }

    pub fn new_for_workbench() -> (WidgetRef, Self) {
        Self::new_with_local_toolbar(false)
    }

    fn mode_control(
        selected: DisplayMode,
        show_trace: bool,
        available: impl Fn(DisplayMode) -> bool,
    ) -> eui::SegmentedControl {
        let mut modes = eui::SegmentedControl::from_items(
            DisplayMode::ALL
                .into_iter()
                .filter(|mode| *mode != DisplayMode::Trace || show_trace)
                .map(|mode| mode.segment(available(mode))),
        );
        modes.set_size(eui::SegmentedSize::Small);
        modes.set_theme_style(|_, style| {
            style.icon_size = 15.;
            style.icon_gap = 3.;
            style.font_size = 12.;
            style.min_segment_size.x = 54.;
            style.segment_padding = Vec2::new(4., 4.);
        });
        modes.set_semantics_label(Some("视口显示模式".into()));
        modes.set_selected_index(selected as usize);
        modes
    }

    pub fn mount_workbench_mode_switch(&mut self) -> eui::SegmentedControl {
        let modes = Self::mode_control(self.mode, self.trace_preference_enabled(), |mode| {
            self.mode_available(mode)
        });
        self.mode_switch = modes.id();
        modes
    }

    fn new_with_local_toolbar(local_toolbar: bool) -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_theme_background(Some(studio_background));
        viewport.set_blender_navigation(true);
        viewport.set_alt("模型预览 · 中键环绕，Shift + 中键平移，滚轮缩放");
        let viewport_id = viewport.id();
        let modes = Self::mode_control(DisplayMode::Material, false, |mode| mode.available(None));
        let mode_switch = modes.id();
        let mut view = eui::OverlayPanel::new();
        view.push(
            viewport,
            eui::OverlaySlot {
                horizontal: eui::Align::Stretch,
                vertical: eui::Align::Stretch,
                ..Default::default()
            },
        )
        .expect("viewport slot");
        let placeholder = eui::Label::new("正在读取模型…");
        let mut placeholder_view = eui::Visibility::new(eui::WidgetVisibility::Visible);
        let placeholder_visibility = placeholder_view.id();
        placeholder_view.set_child(Box::new(placeholder));
        view.push(
            placeholder_view,
            eui::OverlaySlot {
                horizontal: eui::Align::Center,
                vertical: eui::Align::Center,
                ..Default::default()
            },
        )
        .expect("unavailable model placeholder");
        let root: WidgetRef = if local_toolbar {
            let mut toolbar = eui::HBox::new();
            toolbar.set_padding(Vec2::new(4., 4.));
            toolbar.set_distribution(eui::layout::LinearDistribution::Center);
            toolbar.push(modes);
            let mut layout = eui::DockPanel::new();
            let style = &mut layout.style_mut().container;
            style.background = None;
            style.border_color = None;
            style.corner_radii = math::CornerRadii::ZERO;
            layout
                .set_padding(eui::Insets::default())
                .expect("zero model view insets");
            layout
                .set_item_with_slot(
                    eui::DockRegion::Top,
                    eui::DockItem::new(toolbar, eui::DockSize::Pixels(34.)).min_size(0.),
                    eui::OverlaySlot {
                        horizontal: eui::Align::Stretch,
                        vertical: eui::Align::Stretch,
                        ..Default::default()
                    },
                )
                .expect("model header toolbar slot");
            layout.set_center(view);
            Box::new(layout)
        } else {
            Box::new(view)
        };
        (
            root,
            Self {
                #[cfg(feature = "pathtrace")]
                trace: trace::ModelTrace::new(),
                viewport: viewport_id,
                image,
                placeholder_visibility,
                mode_switch,
                mode: DisplayMode::Material,
                controls: ModelControlState::default(),
                builtin_environment: None,
                custom_environment: None,
                selected_materials: Default::default(),
                camera_range: [(0.05, 20.), (-10., 10.)],
                selected_clip: None,
                playback: PlaybackSession::default(),
                preview: ModelPreview::default(),
                hierarchy: Default::default(),
                hierarchy_version: None,
                model_load_error: None,
                all_meshes_hidden: false,
                data: None,
                active: false,
                exposure: 0.,
                environment_intensity: 1.,
                environment_rotation: 0.,
                render_error: None,
                message: String::new(),
                feedback_pending: false,
            },
        )
    }

    pub(crate) fn material_snapshot(&self) -> Option<&Arc<scene_editor::AssetResourceSnapshot>> {
        let ModelPreviewData::Mesh { snapshot, .. } = self.data.as_deref()? else {
            return None;
        };
        Some(snapshot)
    }

    pub fn hierarchy_model(&self) -> Option<&Arc<ModelAsset>> {
        let ModelPreviewData::Mesh { snapshot, .. } = self.data.as_deref()? else {
            return None;
        };
        snapshot.models.get(&snapshot.root)
    }

    pub fn hierarchy_empty_status(&self) -> &str {
        match self.data.as_deref() {
            Some(ModelPreviewData::Gaussian(_)) => "高斯点云没有模型节点层级",
            None => self
                .model_load_error
                .as_deref()
                .unwrap_or("正在读取模型层级…"),
            _ => "模型没有节点层级",
        }
    }

    pub fn hierarchy_state(&self) -> &ModelHierarchyState {
        &self.hierarchy
    }

    pub fn handle_hierarchy_action(&mut self, action: ModelHierarchyAction) -> bool {
        use ModelHierarchyAction::*;
        match action {
            Select(id) => {
                let Some(node) = self
                    .hierarchy_model()
                    .and_then(|model| model.nodes.iter().find(|node| node.id == id))
                else {
                    return false;
                };
                if node.mesh.is_some() {
                    self.controls.tab = ControlTab::Material;
                }
                if self.hierarchy.selected.as_ref() != Some(&id) {
                    self.selected_materials.take();
                    self.controls.material_slot = 0;
                }
                self.hierarchy.selected = Some(id);
            }
            ClearSelection => {
                self.hierarchy.selected = None;
                self.controls.material_slot = 0;
                self.selected_materials.take();
            }
            ToggleVisibility(id) => {
                let Some(model) = self.hierarchy_model().cloned() else {
                    return false;
                };
                if !model.nodes.iter().any(|node| node.id == id) {
                    return false;
                }
                if !self.hierarchy.hidden.remove(&id) {
                    self.hierarchy.hidden.insert(id);
                }
                let effective = crate::model_data::hidden_subtrees(&model, &self.hierarchy.hidden);
                self.all_meshes_hidden = !effective.is_empty()
                    && model
                        .nodes
                        .iter()
                        .all(|node| node.mesh.is_none() || effective.contains(&node.id));
                self.preview.set_hidden_nodes(effective);
                self.render_error = None;
                #[cfg(feature = "pathtrace")]
                {
                    self.trace.invalidate_view();
                    self.trace.resync_after_fit = true;
                }
            }
            SetQuery(query) => {
                if self.hierarchy.query != query {
                    self.hierarchy.query = query;
                    self.hierarchy.filtered_expanded = None;
                }
            }
            SetExpanded(expanded) => {
                if self.hierarchy.query.trim().is_empty() {
                    self.hierarchy.expanded = Some(expanded);
                } else {
                    self.hierarchy.filtered_expanded = Some(expanded);
                }
            }
            Handled => {}
        }
        true
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        active: bool,
    ) {
        self.active = active;
        if !active {
            self.playback.pause();
            #[cfg(feature = "pathtrace")]
            {
                if matches!(controller.model_trace_enabled(), Ok(Some(false))) {
                    self.disable_model_trace(ui);
                } else {
                    self.trace.view.producer.set_paused(true);
                    self.trace.view.withdraw();
                }
            }
            return;
        }
        controller.request_model_preview(asset);
        let data = controller.model_preview_data(asset);
        if self
            .data
            .as_ref()
            .zip(data.as_ref())
            .is_none_or(|(a, b)| !Arc::ptr_eq(a, b))
        {
            self.render_error = None;
            self.selected_materials.take();
            #[cfg(feature = "pathtrace")]
            {
                self.trace.source_changed();
                if data.is_some() {
                    self.preview.fit_requested = true;
                }
            }
        }
        if let Some(ModelPreviewData::Mesh { snapshot, .. }) = data.as_deref()
            && self.hierarchy_version != Some(snapshot.root)
        {
            self.hierarchy_version = Some(snapshot.root);
            self.hierarchy = Default::default();
            self.controls.material_slot = 0;
            self.preview.set_hidden_nodes(Default::default());
            self.all_meshes_hidden = false;
        }
        let was_mesh = matches!(self.data.as_deref(), Some(ModelPreviewData::Mesh { .. }));
        self.data = data;
        if was_mesh != matches!(self.data.as_deref(), Some(ModelPreviewData::Mesh { .. })) {
            self.update_mode_availability(ui);
        }
        if let Some(data) = self.data.as_deref() {
            let clips = match data {
                ModelPreviewData::Mesh { animations, .. } => animations.as_slice(),
                _ => &[],
            };
            if !clips.iter().any(|a| Some(a.version) == self.selected_clip) {
                self.selected_clip = clips.first().map(|a| a.version);
                self.playback.time = 0.;
                self.playback.pause();
            }
        }
        self.apply_settings();
        let load_error = controller.model_preview_error(asset);
        if self.model_load_error.as_deref() != load_error {
            self.model_load_error = load_error.map(str::to_owned);
        }
        let message = if let Some(error) = load_error.or(self.render_error.as_deref()) {
            format!("模型预览失败：{error}")
        } else if self.data.is_none() {
            "正在读取模型及依赖…".into()
        } else {
            String::new()
        };
        self.set_message(ui, message);
        #[cfg(feature = "pathtrace")]
        self.sync_model_trace(ui, controller, asset);
        #[cfg(not(feature = "pathtrace"))]
        if matches!(controller.model_trace_enabled(), Ok(Some(true))) {
            self.set_message(ui, "当前应用未包含光追功能，正在使用光栅预览".into());
        }
    }

    fn apply_settings(&mut self) {
        self.preview.set_stage(self.controls.stage_surface());
        self.preview.set_exposure(2_f32.powf(self.exposure));
        // 棚拍底色只在最终显示时合成，独立于环境照明强度。
        self.preview.set_environment(Some(StudioEnvironment {
            intensity: self.environment_intensity,
            rotation_radians: self.environment_rotation,
            background: true,
        }));
        let environment = self.active_light_environment().cloned();
        self.preview.set_studio_fill(self.controls.studio_fill);
        self.preview
            .set_view_lighting(self.controls.light, environment);
    }

    pub fn tick(&mut self, dt: f32) {
        if !self.is_playing() {
            return;
        }
        let Some(ModelPreviewData::Mesh { animations, .. }) = self.data.as_deref() else {
            return;
        };
        let Some(clip) = animations
            .iter()
            .find(|a| Some(a.version) == self.selected_clip)
            .map(|a| &a.clip.clip)
        else {
            return;
        };
        // 夹取前保留原有 NaN 转零及非负归一化行为。
        let dt = dt.max(0.);
        if let Err(error) = self.playback.update(clip, f64::from(dt.clamp(0., 0.25))) {
            self.playback.pause();
            self.render_error = Some(error.to_string());
            self.feedback_pending = true;
        }
        if self.playback.loop_mode == LoopMode::Once && self.playback.time >= clip.duration {
            self.playback.pause();
        }
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        _controller: &mut impl PreviewProjectPort,
        _asset: AssetId,
        action: &UiAction,
    ) -> bool {
        if !self.active {
            return false;
        }
        if action.source == self.mode_switch && action.kind == UiActionKind::SelectionChanged {
            let UiActionValue::Text(key) = &action.value else {
                return false;
            };
            return self
                .set_viewport_mode_by_key(ui, _controller, _asset, key)
                .is_ok();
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
                Some(ViewportNavigationAction::FrameSelection) => {
                    self.preview.request_fit(self.hierarchy.selected.clone());
                    Ok(true)
                }
                Some(ViewportNavigationAction::FrameAll) => {
                    self.preview.request_fit(None);
                    Ok(true)
                }
                Some(
                    ViewportNavigationAction::ViewMenu | ViewportNavigationAction::ToggleCamera,
                ) => Ok(false),
                Some(navigation) => crate::viewport_navigation::apply_navigation(
                    &mut self.preview.orbit,
                    size,
                    navigation,
                )
                .map(|_| true),
                None => crate::viewport_navigation::move_camera(
                    &mut self.preview.orbit,
                    size,
                    drag.unwrap().intent(),
                ),
            };
            #[cfg(feature = "pathtrace")]
            let camera_changed = result.as_ref().is_ok_and(|changed| *changed);
            if let Err(error) = result {
                self.set_message(ui, error.to_string());
            }
            #[cfg(feature = "pathtrace")]
            {
                if !camera_changed {
                    return true;
                }
                // 普通光栅导航直接编码轨道相机，文档分派器有意跳过读取同步。
                // 光追使用仍获授权的已准备场景更新相机。
                if self.trace.view.enabled {
                    self.sync_model_trace(ui, _controller, _asset);
                }
            }
            return true;
        }
        false
    }

    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        #[cfg(feature = "pathtrace")]
        if self.encode_model_trace(ui, frame) {
            return;
        }
        if !self.active || self.render_error.is_some() {
            return;
        }
        let Some(data) = self.data.as_deref() else {
            frame.images.unregister(self.image);
            return;
        };
        let scene = ui.runtime().scene();
        self.preview.viewport_palette = Some(scene_view::viewport_palette(&scene.theme()));
        let bounds = scene
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        let (source, animation) = match data {
            ModelPreviewData::Mesh {
                snapshot,
                animations,
            } => (
                ModelPreviewSource::Mesh(snapshot),
                animations
                    .iter()
                    .find(|a| Some(a.version) == self.selected_clip)
                    .map(|a| (&a.clip.clip, self.playback.time)),
            ),
            ModelPreviewData::Gaussian(cloud) => (ModelPreviewSource::Gaussian(cloud), None),
            ModelPreviewData::Effect(_) | ModelPreviewData::Prefab(_) => return,
        };
        let fitting = self.preview.fit_requested;
        #[cfg(feature = "pathtrace")]
        let trace_fit = fitting && self.trace_owns_viewport();
        #[cfg(feature = "pathtrace")]
        let result = if trace_fit {
            self.preview
                .prepare_trace_fit(frame, bounds, source, animation)
        } else {
            self.preview
                .encode(frame, self.image, bounds, Some(source), animation)
        };
        #[cfg(not(feature = "pathtrace"))]
        let result = self
            .preview
            .encode(frame, self.image, bounds, Some(source), animation);
        if let Err(error) = result {
            frame.images.unregister(self.image);
            self.render_error = Some(error);
            self.playback.pause();
            self.feedback_pending = true;
        }
        let footprint = crate::model_stage::round_footprint(self.preview.rest_bounds());
        if self.controls.round_footprint != footprint {
            self.controls.round_footprint = footprint;
            if self.controls.tab == ControlTab::Stage {
                self.feedback_pending = true;
            }
        }
        if fitting && !self.preview.fit_requested {
            let distance = self.preview.orbit.distance() as f32;
            let height = self.preview.orbit.focus()[1] as f32;
            self.camera_range = [
                ((distance * 0.05).max(0.0001), (distance * 4.).min(1e9)),
                (height - distance, height + distance),
            ];
            if self.controls.tab == ControlTab::Camera {
                self.feedback_pending = true;
            }
            #[cfg(feature = "pathtrace")]
            self.notify_raster_fit_completed();
        }
    }
    fn set_message(&mut self, ui: &mut DeclarativeUi, message: String) {
        let placeholder = !message.is_empty()
            && (self.data.is_none()
                || self.model_load_error.is_some()
                || self.render_error.is_some()
                || {
                    #[cfg(feature = "pathtrace")]
                    {
                        self.trace.view.enabled && !self.trace.view.qualified
                    }
                    #[cfg(not(feature = "pathtrace"))]
                    {
                        false
                    }
                });
        let scene = ui.runtime_mut().scene_mut();
        if self.message != message {
            self.message = message;
            scene.with_widget_mut_preserving_structure(self.viewport, |w| {
                w.as_any_mut()
                    .downcast_mut::<ImageViewport>()
                    .unwrap()
                    .set_alt(if self.message.is_empty() {
                        "模型预览"
                    } else {
                        &self.message
                    })
            });
        }
        scene.with_widget_mut_preserving_structure(self.placeholder_visibility, |w| {
            let wrapper = w.as_any_mut().downcast_mut::<eui::Visibility>().unwrap();
            wrapper.set_visibility(if placeholder {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            });
            if placeholder {
                wrapper.visit_children_mut(&mut |child| {
                    child
                        .as_any_mut()
                        .downcast_mut::<eui::Label>()
                        .unwrap()
                        .set_text(&self.message);
                });
            }
        });
    }
    pub fn flush_feedback(&mut self, ui: &mut DeclarativeUi) {
        if self.feedback_pending {
            self.feedback_pending = false;
            #[cfg(feature = "pathtrace")]
            if self.trace.view.enabled {
                self.set_message(ui, self.model_trace_status());
                return;
            }
            if let Some(error) = &self.render_error {
                self.set_message(ui, format!("模型预览失败：{error}"));
            }
        }
    }
    pub fn suspend_gpu_preparation(&mut self) {
        self.preview.suspend_gpu_preparation();
        #[cfg(feature = "pathtrace")]
        {
            // surface 不可用时撤销调度需求，
            // 不改变用户在下一帧仍应保留的采样暂停策略。
            self.trace.view.withdraw();
        }
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        #[cfg(feature = "pathtrace")]
        if !self.active {
            return self.trace.view.frame_demand(false);
        }
        if !self.active || self.render_error.is_some() {
            return Default::default();
        }
        #[cfg(feature = "pathtrace")]
        if self.trace.resync_after_fit || self.trace_resume_pending() {
            return eui_winit::FrameDemand {
                cpu_preparation_pending: true,
                ..Default::default()
            };
        }
        #[cfg(feature = "pathtrace")]
        if self.trace_owns_viewport() && !self.preview.fit_requested {
            return self.trace.view.frame_demand(true);
        }
        let demand = eui_winit::FrameDemand {
            cpu_preparation_pending: self.preview.cpu_preparation_pending(),
            budget_deferred: self.preview.budget_deferred(),
            ..Default::default()
        };
        #[cfg(feature = "pathtrace")]
        {
            let mut demand = demand;
            // 播放动画或明确切换光栅后，仍须排空已提交光追工作；
            // false 禁止隐藏采样/准备。
            let trace_active =
                self.trace.view.enabled && !self.preview.fit_requested && !self.all_meshes_hidden;
            demand.merge(self.trace.view.frame_demand(trace_active));
            demand
        }
        #[cfg(not(feature = "pathtrace"))]
        {
            demand
        }
    }
    pub fn image(&self) -> ExternalImageId {
        self.image
    }
    pub fn feedback_pending(&self) -> bool {
        #[cfg(feature = "pathtrace")]
        if self.trace_host_sync_pending() {
            return true;
        }
        self.feedback_pending
    }
    pub fn is_playing(&self) -> bool {
        self.active && self.data.is_some() && self.render_error.is_none() && self.playback.playing
    }
    pub fn is_ready(&self) -> bool {
        self.data.is_some() && self.render_error.is_none()
    }
}
