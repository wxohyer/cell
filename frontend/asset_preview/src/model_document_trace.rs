//! Disposable model-view trace state. Jobs, budgets and GPU scheduling use the Recipe producer.
use super::*;
use crate::{model_data::ModelTracePose, render_recipe_document::RecipeTraceView};
use cell_3d::render_recipe::*;

pub(super) struct ModelTrace {
    pub view: RecipeTraceView,
    visibility: WidgetId,
    project_enabled: bool,
    authorized: bool,
    generation: u64,
    parameters: Option<RenderRecipeParameters>,
    pose: Option<ModelTracePose>,
    pub resume_after_playback: bool,
    pub resync_after_fit: bool,
    qualification_pending: bool,
    budget_resync_pending: bool,
}
impl ModelTrace {
    pub fn mount(row: &mut eui::WrapBox) -> Self {
        let mut tools = eui::WrapBox::new();
        tools.set_spacing(Vec2::new(5., 4.));
        let buttons = [
            ("光栅", "cell/editor/preview"),
            ("光追", "cell/editor/preview"),
            ("暂停", "cell/actions/pause"),
            ("取消", "cell/actions/stop"),
        ]
        .map(|(label, icon)| {
            let b = eui_components::edit_toolbar_button(label, icon);
            let id = b.id();
            tools.push(b);
            id
        });
        let mut visibility = eui::Visibility::new(eui::WidgetVisibility::Collapsed);
        let id = visibility.id();
        visibility.set_child(Box::new(tools));
        row.push(visibility);
        Self {
            view: RecipeTraceView::new(buttons),
            visibility: id,
            project_enabled: false,
            authorized: false,
            generation: 0,
            parameters: None,
            pose: None,
            resume_after_playback: false,
            resync_after_fit: false,
            qualification_pending: false,
            budget_resync_pending: false,
        }
    }
    pub fn invalidate_view(&mut self) {
        self.parameters = None;
        self.view.invalidate("模型视图已变化，等待当前相机重新采样");
    }
    pub fn source_changed(&mut self) {
        self.invalidate_view();
    }
}
impl ModelDocument {
    pub(super) fn model_trace_status(&self) -> String {
        use crate::trace_recipe_preview::TraceRecipeState as State;
        if self.trace.view.cancelled {
            return "光追已取消；点击光追重新开始".into();
        }
        let state = self.trace.view.producer.status();
        if let Some(error) = state.error {
            return format!("光追不可用：{error}");
        }
        if !self.trace.view.qualified {
            return "正在准备模型光追…".into();
        }
        let label = if self.trace.view.paused {
            "已暂停"
        } else {
            match state.state {
                State::Complete => "采样完成",
                State::Failed => "不可用",
                State::Paused => "已暂停",
                State::Cancelled => "已取消",
                State::Running | State::Partial => "采样中",
                _ => "准备中",
            }
        };
        format!(
            "光追 · {label} · {}/{} SPP · 交互贴图≤256",
            state.completed_spp, state.target_spp
        )
    }
    pub fn set_host_waker(&mut self, wake: eui_winit::HostWaker) {
        self.trace.view.set_host_waker(wake);
    }
    pub fn trace_external_cpu_upper_bytes(&self) -> u64 {
        self.trace.view.external_cpu_upper_bytes()
    }
    pub fn model_trace_retained_inputs(
        &self,
    ) -> Vec<Arc<crate::trace_recipe_data::TraceRecipePreviewData>> {
        self.trace
            .view
            .producer
            .retained_inputs()
            .into_iter()
            .cloned()
            .collect()
    }
    pub fn request_trace_budget_sync(&mut self) {
        if self.active
            && self.trace.view.enabled
            && !self.trace.view.cancelled
            && !self.trace.view.qualified
        {
            self.trace.budget_resync_pending = true;
        }
    }
    /// Completes the Raster fit handoff. GPU encode calls this after the actual
    /// fit; the Host consumes its single pending synchronization on the UI turn.
    pub fn notify_raster_fit_completed(&mut self) {
        self.preview.fit_requested = false;
        if self.active && self.trace.view.enabled && !self.trace.view.cancelled {
            let first = !self.trace.resync_after_fit;
            self.trace.resync_after_fit = true;
            if first {
                if let Some(wake) = &self.trace.view.wake {
                    wake();
                }
            }
        }
    }
    pub fn trace_host_sync_pending(&self) -> bool {
        self.active && (self.trace.resync_after_fit || self.trace.budget_resync_pending)
    }
    pub fn service_trace_view(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
    ) -> bool {
        if !self.active || !self.trace.view.enabled || self.trace.view.cancelled {
            self.trace.resync_after_fit = false;
            self.trace.budget_resync_pending = false;
            self.trace.qualification_pending = false;
            return false;
        }
        if !self.trace.resync_after_fit
            && !self.trace.budget_resync_pending
            && !self.trace.qualification_pending
        {
            return false;
        }
        self.trace.resync_after_fit = false;
        self.trace.budget_resync_pending = false;
        self.sync_model_trace(ui, port, asset);
        true
    }
    pub fn set_trace_other_document_cpu_upper_bytes(&mut self, bytes: u64) {
        self.trace.view.other_document_cpu = bytes;
    }
    pub fn retire_trace_after_host_poll(&mut self) -> Result<bool, String> {
        let result = self.trace.view.retire_after_host_poll();
        if result.as_ref().is_ok_and(|v| *v) || result.is_err() {
            self.feedback_pending = true;
        }
        result
    }
    fn trace_parameters(&self, size: Vec2) -> Result<RenderRecipeParameters, String> {
        let orbit = &self.preview.orbit;
        let mut p = ProjectRecipeSettings::default().parameters();
        let basis = orbit.basis();
        p.camera.origin = orbit.focus();
        p.camera.position = basis.back.map(|v| (v * orbit.distance()) as f32);
        p.camera.target = [0.; 3];
        p.camera.up = basis.up.map(|v| v as f32);
        p.camera.projection = match orbit.projection() {
            render::three_d::CameraProjection::Perspective => RecipeProjection::Perspective,
            render::three_d::CameraProjection::Orthographic => RecipeProjection::Orthographic {
                half_height: (orbit.visible_height() * 0.5) as f32,
            },
        };
        p.camera.fov_y_degrees = orbit.field_of_view().to_degrees() as f32;
        p.camera.aspect_ratio = Some((size.x / size.y).clamp(0.01, 100.));
        let (near, far) = orbit.clip_range(0.);
        p.camera.near = near as f32;
        p.camera.far = Some(far as f32);
        // Bound interactive work while preserving the displayed optical aspect.
        let scale = (512. / size.x.max(size.y)).min(1.);
        p.output.size = [
            (size.x * scale).round().max(1.) as u32,
            (size.y * scale).round().max(1.) as u32,
        ];
        // The viewport policy must remain eligible for the existing controlled
        // material domains; these are transient sampling controls, not author values.
        p.trace.diffuse_bounces = p.trace.max_bounces;
        p.trace.glossy_bounces = p.trace.max_bounces;
        p.trace.roulette_start = p.trace.max_bounces;
        p.output.exposure_ev = self.exposure;
        p.trace.environment_intensity = self.environment_intensity;
        p.trace.environment_rotation_radians = self.environment_rotation;
        p.trace.background = if self.environment_background {
            RecipeBackground::Environment
        } else {
            RecipeBackground::Black
        };
        p.validate().map_err(str::to_owned)?;
        Ok(p)
    }
    pub(super) fn sync_model_trace(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
    ) {
        self.trace.resync_after_fit = false;
        self.trace.qualification_pending = false;
        let setting = port.model_trace_enabled();
        self.trace.authorized = matches!(setting, Ok(Some(true)));
        if let Ok(Some(enabled)) = setting {
            if enabled && !self.trace.project_enabled {
                self.trace.view.enabled = true;
                self.trace.view.cancelled = false;
                self.trace.view.paused = false;
                self.trace.invalidate_view();
            } else if !enabled {
                self.trace.resume_after_playback = false;
                self.trace.view.enabled = false;
                self.trace.view.invalidate("项目已关闭光追");
                port.clear_model_trace_preview(asset);
            }
            self.trace.project_enabled = enabled;
        } else {
            self.trace.qualification_pending = true;
            self.trace.view.hold_for_qualification();
            if let Err(error) = &setting {
                self.trace.view.invalidate(error);
            }
        }
        if self.playback.playing && self.trace.view.enabled {
            self.trace.resume_after_playback = !self.trace.view.cancelled;
            self.trace.view.enabled = false;
            self.trace.invalidate_view();
            port.clear_model_trace_preview(asset);
        } else if !self.playback.playing
            && self.trace.resume_after_playback
            && self.trace.authorized
            && self.trace.project_enabled
        {
            self.trace.resume_after_playback = false;
            self.trace.view.enabled = true;
            self.trace.view.cancelled = false;
            self.trace.view.paused = false;
            self.trace.invalidate_view();
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.trace.visibility, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Visibility>()
                    .unwrap()
                    .set_visibility(if self.trace.project_enabled {
                        eui::WidgetVisibility::Visible
                    } else {
                        eui::WidgetVisibility::Collapsed
                    });
            });
        self.trace
            .view
            .sync_buttons(ui, self.active && self.trace.authorized);
        let unsupported = self.trace.project_enabled
            && self
                .data
                .as_deref()
                .is_some_and(|data| !matches!(data, ModelPreviewData::Mesh { .. }));
        if unsupported {
            self.trace.view.enabled = false;
            self.trace
                .view
                .invalidate("模型光追当前支持 Mesh 与暂停的节点动画");
            port.clear_model_trace_preview(asset);
        }
        for id in [self.light, self.environment] {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Select>()
                        .unwrap()
                        .set_enabled(
                            id != self.light
                                || (!self.trace.view.enabled
                                    && !matches!(
                                        self.data.as_deref(),
                                        Some(ModelPreviewData::Gaussian(_))
                                    )),
                        );
                });
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ground, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Checkbox>()
                    .unwrap()
                    .set_enabled(!self.trace.view.enabled);
            });
        if !self.trace.view.enabled {
            port.clear_model_trace_preview(asset);
            if self.playback.playing && self.trace.resume_after_playback {
                self.set_message(ui, "动画播放中，使用光栅预览；暂停后继续光追".into());
            } else if unsupported {
                self.set_message(ui, "此模型类型暂不支持光追，正在使用光栅预览".into());
            }
            return;
        }
        if !self.trace.authorized {
            self.set_message(ui, "正在核实项目光追设置，采样已暂停".into());
            return;
        }
        if self.trace.view.cancelled {
            self.set_message(ui, self.model_trace_status());
            return;
        }
        match self.data.as_deref() {
            Some(ModelPreviewData::Mesh { .. }) => {}
            None => {
                self.trace.view.hold_for_qualification();
                return;
            }
            _ => {
                port.clear_model_trace_preview(asset);
                self.trace
                    .view
                    .invalidate("模型光追当前支持 Mesh 与暂停的节点动画；动画和高斯请使用光栅预览");
                self.set_message(ui, self.model_trace_status());
                return;
            }
        }
        if self.preview.fit_requested {
            self.trace.view.hold_for_qualification();
            return;
        }
        let size = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds().size())
            .unwrap_or(Vec2::ZERO);
        if size.x < 1. || size.y < 1. {
            self.trace.view.hold_for_qualification();
            return;
        }
        let parameters = match self.trace_parameters(size) {
            Ok(p) => p,
            Err(e) => {
                self.trace.view.invalidate(e);
                return;
            }
        };
        let pose = ModelTracePose {
            clip: self.selected_clip,
            time: if self.selected_clip.is_some() {
                self.playback.time
            } else {
                0.
            },
        };
        if self.trace.parameters.as_ref() != Some(&parameters) || self.trace.pose != Some(pose) {
            self.trace.generation = self
                .trace
                .generation
                .checked_add(1)
                .expect("model trace generation exhausted");
            self.trace.parameters = Some(parameters.clone());
            self.trace.pose = Some(pose);
            self.trace.view.invalidate("模型相机或显示参数已变化");
        }
        port.set_model_trace_cpu_residency(
            self.trace_external_cpu_upper_bytes()
                .saturating_add(self.trace.view.other_document_cpu),
            &self.model_trace_retained_inputs(),
        );
        port.request_model_trace_preview(asset, &parameters, &pose, self.trace.generation);
        if let Some(error) = port.model_trace_preview_error(asset) {
            self.trace.view.invalidate(error);
        } else if let Some(data) = port.model_trace_preview_data(asset) {
            if data.key().candidate_generation == self.trace.generation
                && data.definition().settings.parameters() == parameters
            {
                match self.trace.view.producer.set_data(Some(data)) {
                    Ok(()) => {
                        self.trace.view.qualified = true;
                        self.trace.view.producer.set_paused(self.trace.view.paused);
                    }
                    Err(error) => self.trace.view.invalidate(error),
                }
            } else {
                self.trace.view.hold_for_qualification();
                self.set_message(ui, "正在等待当前模型视图的光追输入…".into());
                return;
            }
        } else {
            self.trace.view.hold_for_qualification();
            self.set_message(ui, "正在准备模型光追…".into());
            return;
        }
        self.set_message(
            ui,
            format!(
                "{} · 模型灯光 / 中性环境 · 无展示地面",
                self.model_trace_status()
            ),
        );
    }
    pub(super) fn model_trace_action(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        a: &UiAction,
    ) -> bool {
        if a.kind != UiActionKind::Activated || !self.trace.view.buttons.contains(&a.source) {
            return false;
        }
        if !self.trace.authorized {
            return true;
        }
        let [raster, trace, pause, cancel] = self.trace.view.buttons;
        if a.source == raster {
            self.trace.resume_after_playback = false;
            self.trace.view.enabled = false;
            self.trace.invalidate_view();
            port.clear_model_trace_preview(asset);
        } else if a.source == trace {
            self.playback.pause();
            self.update_playback_widgets(ui);
            self.trace.resume_after_playback = false;
            self.trace.view.enabled = true;
            self.trace.view.cancelled = false;
            self.trace.view.paused = false;
            self.trace.invalidate_view();
            port.clear_model_trace_preview(asset);
        } else if a.source == pause {
            self.trace.view.paused = !self.trace.view.paused;
            self.trace
                .view
                .producer
                .set_paused(self.trace.view.paused || !self.trace.view.qualified);
            if self.trace.view.paused {
                self.trace.view.withdraw();
            }
        } else if a.source == cancel {
            self.trace.resume_after_playback = false;
            self.trace.view.cancelled = true;
            self.trace.view.producer.cancel();
            self.trace.view.invalidate("光追已取消");
            port.clear_model_trace_preview(asset);
        }
        self.sync_model_trace(ui, port, asset);
        true
    }
    /// The Raster pass may complete fit without async work. Its camera must be captured
    /// by one following sync before the Trace producer can take over frame demand.
    fn model_trace_needs_raster_fit(&mut self) -> bool {
        let needed = self.trace.view.enabled
            && self.preview.fit_requested
            && self.trace.authorized
            && !self.trace.view.cancelled;
        needed
    }
    pub(super) fn encode_model_trace(
        &mut self,
        ui: &DeclarativeUi,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> bool {
        if !self.trace.view.enabled {
            return false;
        }
        // Existing raster preparation supplies the first fit; it never becomes a Trace result.
        if self.model_trace_needs_raster_fit() {
            return false;
        }
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        let eligible = self.active && self.trace.authorized && self.trace.view.qualified;
        if let Err(error) = self.trace.view.encode(frame, self.image, bounds, eligible) {
            self.trace.view.invalidate(error);
            self.feedback_pending = true;
        }
        true
    }
}

#[cfg(test)]
#[path = "model_document_trace_tests.rs"]
mod tests;
