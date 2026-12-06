//! 特效检查是临时文档视图；作者写入仍通过 Project Command。
use crate::{
    effect_preview::EffectPreview, model_data::ModelPreviewData, project_port::PreviewProjectPort,
};
use cell_3d::{projection::ResourceVersion, runtime::PlaybackGroup};
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId,
    WidgetRef,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportIntent};
use math::{Rect, Vec2};

/// 特效文档的视口、回放工具和作者表单协调者，持有可丢弃播放状态。
pub struct EffectDocument {
    pub viewport: WidgetId,
    pub toolbar: WidgetId,
    image: ExternalImageId,
    status: WidgetId,
    time: WidgetId,
    timeline: WidgetId,
    looping: WidgetId,
    speed: WidgetId,
    ground: WidgetId,
    background: WidgetId,
    guides: WidgetId,
    commands: Vec<(WidgetId, &'static str)>,
    preview: EffectPreview,
    clock: Option<PlaybackGroup>,
    version: Option<ResourceVersion>,
    active: bool,
    error: Option<String>,
    particles: usize,
    feedback: bool,
    author: crate::effect_author_inspector::EffectAuthorInspector,
    author_generation: u64,
    analytical_controls: Vec<WidgetId>,
}
impl EffectDocument {
    pub fn new() -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_alt("特效预览 · 拖动旋转 / 右键平移 / 滚轮缩放");
        let viewport_id = viewport.id();
        let mut row = eui::WrapBox::new();
        row.set_padding(Vec2::new(6., 4.));
        row.set_spacing(Vec2::new(5., 4.));
        let mut commands = Vec::new();
        let mut analytical_controls = Vec::new();
        for (label, key, icon) in [
            ("播放", "play", "cell/actions/play"),
            ("停止", "stop", "cell/actions/stop"),
            ("前一帧", "previous", "cell/navigation/back"),
            ("后一帧", "next", "cell/actions/step-over"),
            ("适应", "fit", "cell/navigation/fit-view"),
            ("重试", "retry", "cell/navigation/refresh"),
        ] {
            let button = eui_components::edit_toolbar_button(label, icon);
            commands.push((button.id(), key));
            if key == "previous" {
                analytical_controls.push(push_analytical_control(&mut row, Box::new(button)));
            } else {
                row.push(button);
            }
        }
        let mut looping = eui::Checkbox::new("循环");
        looping.set_checked(true);
        let looping_id = looping.id();
        analytical_controls.push(push_analytical_control(&mut row, Box::new(looping)));
        let mut speed = eui::Select::from_options(
            [("0.25", "0.25×"), ("0.5", "0.5×"), ("1", "1×"), ("2", "2×")]
                .into_iter()
                .map(|(k, l)| eui::SelectOption::new(k, l))
                .collect(),
        );
        speed.set_value(Some("1"));
        speed.style_mut().size = Vec2::new(72., 28.);
        let speed_id = speed.id();
        analytical_controls.push(push_analytical_control(&mut row, Box::new(speed)));
        let mut slider = eui::Slider::new(0., 1.);
        slider.style_mut().preferred_size = Vec2::new(200., 28.);
        let timeline = slider.id();
        analytical_controls.push(push_analytical_control(&mut row, Box::new(slider)));
        let mut label = eui::Label::new("帧 0 · 0.00 s · 60fps");
        label.style_mut().font_size = 11.;
        let time = label.id();
        row.push(label);
        let mut ground = eui::Checkbox::new("地面");
        ground.set_checked(true);
        let ground_id = ground.id();
        row.push(ground);
        let background = eui::Checkbox::new("白底");
        let background_id = background.id();
        row.push(background);
        let guides = eui::Checkbox::new("路径");
        let guides_id = guides.id();
        analytical_controls.push(push_analytical_control(&mut row, Box::new(guides)));
        let toolbar = eui_components::EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let tools = eui_components::ViewportTools::new(Box::new(viewport), Box::new(toolbar))
            .expect("effect tools");
        let mut status = eui::Label::new("正在读取特效…");
        status.style_mut().font_size = 11.;
        let status_id = status.id();
        let mut dock = eui::DockPanel::new();
        dock.set_center(tools);
        let (form, author) = crate::effect_author_inspector::EffectAuthorInspector::new();
        dock.set_right(eui::DockItem::with_widget(
            form,
            eui::DockSize::Pixels(290.),
        ));
        dock.set_bottom(eui::DockItem::new(status, eui::DockSize::Pixels(32.)));
        (
            Box::new(dock),
            Self {
                viewport: viewport_id,
                toolbar: toolbar_id,
                image,
                status: status_id,
                time,
                timeline,
                looping: looping_id,
                speed: speed_id,
                ground: ground_id,
                background: background_id,
                guides: guides_id,
                commands,
                preview: EffectPreview::default(),
                clock: None,
                version: None,
                active: false,
                error: None,
                particles: 0,
                feedback: false,
                author,
                author_generation: 0,
                analytical_controls,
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
        if self.active != active {
            if !active {
                controller.request_effect_author(
                    None,
                    crate::effect_author_inspector::EffectViewLease {
                        owner: self.viewport,
                        generation: self.author_generation,
                    },
                );
                self.author.retire(ui);
            }
            self.author_generation = self.author_generation.wrapping_add(1);
        }
        self.active = active;
        if !active {
            if let Some(c) = &mut self.clock {
                c.playing = false;
            }
            if let Some(fire) = &mut self.preview.fire {
                fire.suspend();
            }
            return;
        }
        let lease = crate::effect_author_inspector::EffectViewLease {
            owner: self.viewport,
            generation: self.author_generation,
        };
        controller.request_effect_author(Some(asset), lease);
        if let Some((version, lease, result)) = controller.take_effect_author_receipt() {
            self.author.complete(ui, version, lease, result);
        }
        self.author.sync(ui, controller.effect_author_frame(asset));
        let author_candidate = self.author.preview_candidate();
        if author_candidate.map_or(self.preview.fire.is_some(), |(_, _, candidate)| {
            candidate.fire.is_some()
        }) {
            // 分页烟火使用作者投影，无需把资源正文当作原始模型 blob 读取。
            self.refresh_author_preview();
            self.update_widgets(ui);
            return;
        }
        if self.preview.fire.is_some() {
            self.preview.clear_resources();
            self.error = None;
        }
        if author_candidate.is_none() && !self.preview.is_ready() {
            self.update_widgets(ui);
            return;
        }
        controller.request_model_preview(asset);
        if let Some(data) = controller.model_preview_data(asset)
            && let ModelPreviewData::Effect(snapshot) = data.as_ref()
        {
            let preserve_camera = self.version == Some(snapshot.root) && !self.preview.is_ready();
            let previous_fit = self.preview.fit_requested;
            match self.preview.set_source(snapshot.clone()) {
                Ok((duration, periodic)) => {
                    if preserve_camera {
                        self.preview.fit_requested = previous_fit;
                    }
                    if self.version != Some(snapshot.root) {
                        self.clock = PlaybackGroup::new(duration).ok();
                        if let Some(c) = &mut self.clock {
                            c.looping = periodic;
                        }
                        self.version = Some(snapshot.root);
                        self.error = None;
                    }
                    self.sample();
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(error) = controller.model_preview_error(asset) {
            self.error = Some(error.into());
        }
        self.refresh_author_preview();
        self.update_widgets(ui);
    }
    fn refresh_author_preview(&mut self) {
        if let Some((version, generation, candidate)) = self.author.preview_candidate() {
            let initializes_fire = self.preview.fire.is_none() && candidate.fire.is_some();
            if let Err(error) = self
                .preview
                .set_author_candidate(version, generation, candidate)
            {
                self.error = Some(error);
                return;
            }
            if initializes_fire {
                self.error = None;
            }
            self.sample();
        }
    }
    fn sample(&mut self) {
        if self.preview.fire.is_some() {
            return;
        }
        if let Some(clock) = &self.clock {
            let sample = if clock.looping && self.preview.is_once() {
                cell_3d::runtime::TimeSample::from_ticks(
                    clock.phase_seconds() * 120.,
                    clock.sample().request_generation,
                )
                .unwrap()
            } else {
                clock.sample()
            };
            match self.preview.sample(sample) {
                Ok(count) => {
                    self.particles = count;
                    self.error = None;
                }
                Err(e) => {
                    self.error = Some(e);
                }
            }
        }
    }
    pub fn tick(&mut self, ui: &mut DeclarativeUi, dt: f32) {
        if self.preview.fire.is_some() || !self.is_playing() {
            return;
        }
        if let Some(c) = &mut self.clock
            && let Err(e) = c.advance(f64::from(dt.max(0.)))
        {
            c.playing = false;
            self.error = Some(e.to_string());
        }
        self.sample();
        self.update_widgets(ui);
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
        if let Some(decision) = self.author.action(ui, action) {
            match decision {
                crate::effect_author_inspector::EffectAuthorDecision::Retry => {
                    if let Err(error) = controller.retry_effect_author(asset) {
                        self.author.report_error(ui, error);
                    }
                }
                crate::effect_author_inspector::EffectAuthorDecision::Verify => {
                    if let Err(error) = controller.verify_effect_write() {
                        self.author.report_error(ui, error);
                    }
                }
                crate::effect_author_inspector::EffectAuthorDecision::Updated => {}
                crate::effect_author_inspector::EffectAuthorDecision::Apply(request) => {
                    let version = request.version;
                    let lease = request.lease;
                    if let Err(error) = controller.apply_effect_author(*request) {
                        self.author.complete(
                            ui,
                            version,
                            lease,
                            crate::effect_author_inspector::EffectSubmissionResult::Rejected(error),
                        );
                    }
                }
            }
            self.refresh_author_preview();
            self.update_widgets(ui);
            return true;
        }
        if let Some(nav) = ImageViewportAction::from_ui(action, self.viewport) {
            let size = ui
                .runtime()
                .scene()
                .with_widget(self.viewport, |w| w.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            let result = match nav.intent() {
                ViewportIntent::Orbit(d) => self.preview.orbit.rotate(d),
                ViewportIntent::Pan(d) => self.preview.orbit.pan(d, size),
                ViewportIntent::Zoom(d) => self.preview.orbit.zoom(d.y),
                _ => Ok(()),
            };
            if let Err(e) = result {
                self.error = Some(e.to_string());
            }
            return true;
        }
        if action.kind == UiActionKind::Activated {
            let Some((_, cmd)) = self.commands.iter().find(|(id, _)| *id == action.source) else {
                return false;
            };
            match *cmd {
                "fit" => self.preview.fit_requested = true,
                "retry" => {
                    self.error = None;
                    self.preview.clear_resources();
                    controller.retry_model_preview(asset);
                }
                "play" if let Some(fire) = &mut self.preview.fire => {
                    fire.playing = !fire.playing;
                    fire.reset_clock();
                    self.error = None;
                }
                "stop" if let Some(fire) = &mut self.preview.fire => fire.stop(),
                "next" if let Some(fire) = &mut self.preview.fire => fire.single_step(),
                "play" => {
                    if let Some(c) = &mut self.clock {
                        if !c.playing && !c.looping && c.time_seconds() >= c.last_frame_seconds() {
                            c.reset();
                        }
                        c.playing = !c.playing;
                    }
                }
                "stop" => {
                    if let Some(c) = &mut self.clock {
                        c.playing = false;
                        c.reset();
                    }
                }
                "previous" | "next" => {
                    if let Some(c) = &mut self.clock {
                        c.step_frame(*cmd == "next");
                    }
                }
                _ => return false,
            }
        } else if action.kind == UiActionKind::ValueChanged
            || action.source == self.timeline && action.kind == UiActionKind::EditCancelled
        {
            if action.source == self.timeline {
                let UiActionValue::Number(value) = action.value else {
                    return false;
                };
                if !value.is_finite() {
                    return false;
                }
                if let Some(c) = &mut self.clock {
                    c.playing = false;
                    if let Err(e) = c.seek(value.clamp(0., 1.) * c.duration_seconds()) {
                        self.error = Some(e.to_string());
                    }
                }
            } else {
                let UiActionValue::Bool(value) = action.value else {
                    return false;
                };
                if action.source == self.looping {
                    if let Some(c) = &mut self.clock {
                        let phase = c.phase_seconds();
                        c.looping = value;
                        let _ = c.seek(phase);
                    }
                } else if action.source == self.ground {
                    self.preview.ground = value;
                } else if action.source == self.background {
                    self.preview.white_background = value;
                } else if action.source == self.guides {
                    self.preview.guides = value;
                } else {
                    return false;
                }
            }
        } else if action.kind == UiActionKind::SelectionChanged && action.source == self.speed {
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return false;
            };
            let Ok(speed) = key.parse::<f64>() else {
                return false;
            };
            if ![0.25, 0.5, 1., 2.].contains(&speed) {
                return false;
            }
            if let Some(c) = &mut self.clock {
                c.speed = speed;
            }
        } else {
            return false;
        }
        self.sample();
        self.update_widgets(ui);
        true
    }
    fn update_widgets(&mut self, ui: &mut DeclarativeUi) {
        let scene = ui.runtime_mut().scene_mut();
        let fire_active = self.preview.fire.is_some();
        let control_visibility = if fire_active {
            eui::WidgetVisibility::Collapsed
        } else {
            eui::WidgetVisibility::Visible
        };
        for id in &self.analytical_controls {
            if scene.with_widget(*id, |w| w.visibility()) != Some(control_visibility) {
                scene.with_widget_mut_preserving_structure(*id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(control_visibility);
                });
            }
        }
        if let Some(fire) = &self.preview.fire {
            scene.with_widget_mut_preserving_structure(self.time, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text("实时烟火")
            });
            scene.with_widget_mut_preserving_structure(self.status, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(
                        self.error
                            .as_ref()
                            .map_or_else(|| fire.status(), |e| format!("烟火预览 · {e}")),
                    )
            });
            self.update_play_label(scene, fire.playing);
            self.feedback = false;
            return;
        }
        let (time, duration, playing, looping) = self
            .clock
            .as_ref()
            .map(|c| {
                (
                    if c.looping {
                        c.time_seconds().rem_euclid(c.duration_seconds())
                    } else {
                        c.time_seconds()
                    },
                    c.duration_seconds(),
                    c.playing,
                    c.looping,
                )
            })
            .unwrap_or((0., 1., false, true));
        scene.with_widget_mut_preserving_structure(self.timeline, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Slider>()
                .unwrap()
                .set_value((time / duration) as f32)
        });
        scene.with_widget_mut_preserving_structure(self.time, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Label>()
                .unwrap()
                .set_text(format!(
                    "帧 {} · {time:.3} / {duration:.2} s · 60fps",
                    (time * 60.).floor() as u64
                ))
        });
        scene.with_widget_mut_preserving_structure(self.looping, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Checkbox>()
                .unwrap()
                .set_checked(looping)
        });
        self.update_play_label(scene, playing);
        let text = self
            .error
            .as_ref()
            .map(|e| format!("特效预览：{e}"))
            .unwrap_or_else(|| {
                if self.preview.is_ready() {
                    format!(
                        "{} · {} 体积层 · {} 粒子 / 4096 · {} 表面 · {} · 拖动旋转 / 右键平移 / 滚轮缩放",
                        self.preview.name(),
                        self.preview.volume_count(),
                        self.particles,
                        self.preview.surface_count(),
                        self.preview.mode_label()
                    )
                } else {
                    "正在读取特效与贴图…".into()
                }
            });
        scene.with_widget_mut_preserving_structure(self.status, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Label>()
                .unwrap()
                .set_text(text)
        });
        self.feedback = false;
    }
    fn update_play_label(&self, scene: &mut eui::UiScene, playing: bool) {
        if let Some((id, _)) = self.commands.iter().find(|(_, key)| *key == "play") {
            scene.with_widget_mut_preserving_structure(*id, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .unwrap()
                    .set_label(if playing { "暂停" } else { "播放" })
            });
        }
    }
    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        if !self.active || !self.preview.is_ready() {
            return;
        }
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        if let Err(e) = self.preview.encode(frame, self.image, bounds) {
            self.error = Some(e);
            self.feedback = true;
            if let Some(fire) = &mut self.preview.fire {
                fire.playing = false;
                fire.suspend();
            }
            if let Some(c) = &mut self.clock {
                c.playing = false;
            }
        }
    }
    pub fn gpu_frame_presented(&mut self, foreground: bool) {
        if self.active
            && let Some(fire) = &mut self.preview.fire
        {
            match fire.presented(web_time::Instant::now(), foreground) {
                Ok(refresh) => self.feedback |= refresh,
                Err(error) => {
                    fire.playing = false;
                    fire.suspend();
                    self.error = Some(error);
                    self.feedback = true;
                }
            }
        }
    }
    pub fn suspend_fire_presentation(&mut self) {
        if let Some(fire) = &mut self.preview.fire {
            fire.suspend();
        }
    }
    pub fn suspend_gpu_preparation(&mut self) {
        self.preview.suspend_gpu_preparation();
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        if self.active && self.error.is_none() {
            self.preview.gpu_frame_demand()
        } else {
            Default::default()
        }
    }
    pub fn cancel_unconfirmed_author_draft(&mut self, ui: &mut DeclarativeUi) {
        self.author.cancel_unconfirmed_draft(ui);
    }
    pub fn has_unconfirmed_author_draft(&self) -> bool {
        self.active && self.author.has_unconfirmed_draft()
    }
    pub fn image(&self) -> ExternalImageId {
        self.image
    }
    pub fn is_playing(&self) -> bool {
        self.active
            && self.preview.is_ready()
            && self.preview.fire.as_ref().map_or_else(
                || self.clock.as_ref().is_some_and(|clock| clock.playing),
                |fire| fire.playing,
            )
    }
    pub fn live_fire_playing(&self) -> bool {
        self.active && self.preview.fire.as_ref().is_some_and(|fire| fire.playing)
    }
    pub fn feedback_pending(&self) -> bool {
        self.feedback
            || (self.active
                && self.error.is_none()
                && self
                    .preview
                    .fire
                    .as_ref()
                    .is_some_and(|fire| fire.needs_present()))
    }
    pub fn flush_feedback(&mut self, ui: &mut DeclarativeUi) {
        if self.feedback {
            self.update_widgets(ui);
        }
    }
}

fn push_analytical_control(row: &mut eui::WrapBox, widget: WidgetRef) -> WidgetId {
    let mut control = eui::Visibility::new(eui::WidgetVisibility::Visible);
    control.set_child(widget);
    row.push(control)
}
