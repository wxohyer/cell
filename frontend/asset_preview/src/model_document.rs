//! Model viewing and playback are transient; all source reads belong to ProjectController.
use crate::{
    model_data::ModelPreviewData,
    model_preview::{ModelPreview, ModelPreviewSource},
    project_port::PreviewProjectPort,
};
use cell_3d::{
    animation::{LoopMode, PlaybackSession},
    projection::ResourceVersion,
};
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId,
    WidgetRef,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportIntent};
use math::{Rect, Vec2};
use render::three_d::StudioEnvironment;
use std::sync::Arc;

#[cfg(feature = "pathtrace")]
#[path = "model_document_trace.rs"]
mod trace;

pub struct ModelDocument {
    #[cfg(feature = "pathtrace")]
    trace: trace::ModelTrace,
    pub viewport: WidgetId,
    pub toolbar: WidgetId,
    image: ExternalImageId,
    status: WidgetId,
    commands: Vec<(WidgetId, &'static str)>,
    ground: WidgetId,
    background: WidgetId,
    light: WidgetId,
    environment: WidgetId,
    animation_visibility: WidgetId,
    clips: WidgetId,
    speed: WidgetId,
    looping: WidgetId,
    timeline: WidgetId,
    time_label: WidgetId,
    clip_versions: Vec<ResourceVersion>,
    selected_clip: Option<ResourceVersion>,
    playback: PlaybackSession,
    preview: ModelPreview,
    data: Option<Arc<ModelPreviewData>>,
    active: bool,
    exposure: f32,
    environment_intensity: f32,
    environment_rotation: f32,
    environment_background: bool,
    ground_enabled: bool,
    render_error: Option<String>,
    message: String,
    feedback_pending: bool,
}

fn picker(options: &[(&str, &str)], value: &str, width: f32) -> eui::Select {
    let mut select = eui::Select::from_options(
        options
            .iter()
            .map(|(k, v)| eui::SelectOption::new(*k, *v))
            .collect(),
    );
    select.set_value(Some(value));
    select.style_mut().size = Vec2::new(width, 28.);
    select.style_mut().font_size = 11.;
    select.style_mut().popup_width = width.max(220.);
    select
}

impl ModelDocument {
    pub fn new() -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_alt("模型预览 · 拖动旋转 / 右键平移 / 滚轮缩放");
        let viewport_id = viewport.id();
        let mut row = eui::WrapBox::new();
        row.set_padding(Vec2::new(6., 4.));
        row.set_spacing(Vec2::new(5., 4.));
        let mut commands = Vec::new();
        for (label, key, icon) in [
            ("适应", "fit", "cell/navigation/fit-view"),
            ("复位", "reset", "cell/navigation/refresh"),
            ("曝光 −", "darker", "cell/navigation/zoom-out"),
            ("曝光 +", "brighter", "cell/navigation/zoom-in"),
            ("旋转环境", "rotate-environment", "cell/navigation/refresh"),
            ("重试", "retry", "cell/navigation/refresh"),
        ] {
            let button = eui_components::edit_toolbar_button(label, icon);
            commands.push((button.id(), key));
            row.push(button);
        }
        #[cfg(feature = "pathtrace")]
        let trace = trace::ModelTrace::mount(&mut row);
        let light = picker(
            &[
                ("0", "灯光 · 关闭"),
                ("0.5", "灯光 · 柔和"),
                ("1", "灯光 · 标准"),
                ("2", "灯光 · 明亮"),
            ],
            "1",
            116.,
        );
        let light_id = light.id();
        row.push(light);
        let environment = picker(
            &[
                ("0", "环境 · 关闭"),
                ("0.5", "环境 · 0.5×"),
                ("1", "环境 · 1×"),
                ("2", "环境 · 2×"),
            ],
            "1",
            116.,
        );
        let environment_id = environment.id();
        row.push(environment);
        let mut ground = eui::Checkbox::new("地面");
        ground.set_checked(true);
        let ground_id = ground.id();
        row.push(ground);
        let mut background = eui::Checkbox::new("环境背景");
        background.set_checked(true);
        let background_id = background.id();
        row.push(background);

        let mut animation = eui::WrapBox::new();
        animation.set_spacing(Vec2::new(5., 4.));
        let mut clips = picker(&[], "", 175.);
        clips.style_mut().popup_width = 340.;
        let clips_id = clips.id();
        animation.push(clips);
        let play = eui_components::edit_toolbar_button("播放", "cell/actions/play");
        commands.push((play.id(), "play"));
        animation.push(play);
        let mut looping = eui::Checkbox::new("循环");
        looping.set_checked(true);
        let loop_id = looping.id();
        animation.push(looping);
        let speed = picker(
            &[("0.25", "0.25×"), ("0.5", "0.5×"), ("1", "1×"), ("2", "2×")],
            "1",
            68.,
        );
        let speed_id = speed.id();
        animation.push(speed);
        let mut timeline = eui::Slider::new(0., 1.);
        timeline.style_mut().preferred_size = Vec2::new(160., 28.);
        let timeline_id = timeline.id();
        animation.push(timeline);
        let mut time_label = eui::Label::new("0.00 / 0.00 s");
        time_label.style_mut().font_size = 11.;
        let time_id = time_label.id();
        animation.push(time_label);
        let mut visible = eui::Visibility::new(eui::WidgetVisibility::Collapsed);
        visible.set_child(Box::new(animation));
        let animation_visibility = visible.id();
        row.push(visible);
        let toolbar = eui_components::EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let tools = eui_components::ViewportTools::new(Box::new(viewport), Box::new(toolbar))
            .expect("model tools");
        let mut status = eui::Label::new("正在读取模型…");
        status.style_mut().font_size = 11.;
        let status_id = status.id();
        let mut dock = eui::DockPanel::new();
        dock.set_center(tools);
        dock.set_bottom(eui::DockItem::new(status, eui::DockSize::Pixels(36.)));
        (
            Box::new(dock),
            Self {
                #[cfg(feature = "pathtrace")]
                trace,
                viewport: viewport_id,
                toolbar: toolbar_id,
                image,
                status: status_id,
                commands,
                ground: ground_id,
                background: background_id,
                light: light_id,
                environment: environment_id,
                animation_visibility,
                clips: clips_id,
                speed: speed_id,
                looping: loop_id,
                timeline: timeline_id,
                time_label: time_id,
                clip_versions: Vec::new(),
                selected_clip: None,
                playback: PlaybackSession::default(),
                preview: ModelPreview::default(),
                data: None,
                active: false,
                exposure: 0.,
                environment_intensity: 1.,
                environment_rotation: 0.,
                environment_background: true,
                ground_enabled: true,
                render_error: None,
                message: String::new(),
                feedback_pending: false,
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
        if !active {
            self.playback.pause();
            #[cfg(feature = "pathtrace")]
            {
                self.trace.view.producer.set_paused(true);
                self.trace.view.withdraw();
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
        }
        #[cfg(feature = "pathtrace")]
        if self
            .data
            .as_ref()
            .zip(data.as_ref())
            .is_none_or(|(a, b)| !Arc::ptr_eq(a, b))
        {
            self.trace.source_changed();
            if data.is_some() {
                self.preview.fit_requested = true;
            }
        }
        self.data = data;
        let (versions, options) = match self.data.as_deref() {
            Some(ModelPreviewData::Mesh { animations, .. }) => (
                animations.iter().map(|a| a.version).collect::<Vec<_>>(),
                animations
                    .iter()
                    .enumerate()
                    .map(|(i, a)| eui::SelectOption::new(i.to_string(), a.clip.clip.name.clone()))
                    .collect(),
            ),
            _ => (Vec::new(), Vec::new()),
        };
        // A temporarily unloaded tab is not a new model without animations. Preserve its
        // selected clip/time until an authorized replacement snapshot is available.
        if self.data.is_some() && self.clip_versions != versions {
            if !self.selected_clip.is_some_and(|v| versions.contains(&v)) {
                self.selected_clip = versions.first().copied();
                self.playback.time = 0.;
                self.playback.pause();
            }
            self.clip_versions = versions;
            let key = self
                .selected_clip
                .and_then(|v| self.clip_versions.iter().position(|x| *x == v))
                .map(|i| i.to_string());
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.clips, |w| {
                    let select = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                    select.set_option_items(options);
                    select.set_value(key.as_deref());
                });
        }
        let has_animation = self.data.is_some() && !self.clip_versions.is_empty();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.animation_visibility, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Visibility>()
                    .unwrap()
                    .set_visibility(if has_animation {
                        eui::WidgetVisibility::Visible
                    } else {
                        eui::WidgetVisibility::Collapsed
                    })
            });
        let gaussian = matches!(self.data.as_deref(), Some(ModelPreviewData::Gaussian(_)));
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.light, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Select>()
                    .unwrap()
                    .set_enabled(!gaussian)
            });
        self.apply_settings();
        self.update_playback_widgets(ui);
        let description = match self.data.as_deref() {
            Some(ModelPreviewData::Mesh {
                snapshot,
                animations,
            }) => format!(
                "Mesh · {} 材质 · {} 动画 · 原始材质",
                snapshot.materials.len(),
                animations.len()
            ),
            Some(ModelPreviewData::Gaussian(cloud)) => format!(
                "Gaussian · {} splats · 静态 / 烘焙光照",
                cloud.splats().len()
            ),
            Some(ModelPreviewData::Effect(_)) => "请在特效预览器中打开此资源".into(),
            Some(ModelPreviewData::Prefab(_)) => "请在预构建预览器中打开此资源".into(),
            None => "正在读取模型及依赖…".into(),
        };
        let message = if let Some(error) = controller
            .model_preview_error(asset)
            .or(self.render_error.as_deref())
        {
            format!("模型预览失败：{error}")
        } else {
            format!(
                "{description} · 曝光 {:+.1} EV · 拖动旋转 / 右键平移 / 滚轮缩放",
                self.exposure
            )
        };
        self.set_message(ui, message);
        #[cfg(feature = "pathtrace")]
        self.sync_model_trace(ui, controller, asset);
        #[cfg(not(feature = "pathtrace"))]
        if matches!(controller.model_trace_enabled(), Ok(Some(true))) {
            self.set_message(
                ui,
                "项目已开启光追；当前应用未包含光追功能，正在使用光栅预览".into(),
            );
        }
    }

    fn apply_settings(&mut self) {
        self.preview.set_exposure(2_f32.powf(self.exposure));
        self.preview.set_ground(self.ground_enabled);
        // A zero-strength environment can still provide a black background consistently.
        self.preview.set_environment(Some(StudioEnvironment {
            intensity: self.environment_intensity,
            rotation_radians: self.environment_rotation,
            background: self.environment_background,
        }));
    }

    fn clip(&self) -> Option<&cell_3d::animation::AnimationClip> {
        let ModelPreviewData::Mesh { animations, .. } = self.data.as_deref()? else {
            return None;
        };
        animations
            .iter()
            .find(|a| Some(a.version) == self.selected_clip)
            .map(|a| &a.clip.clip)
    }

    pub fn tick(&mut self, ui: &mut DeclarativeUi, dt: f32) {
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
        // Preserve the existing NaN-to-zero and nonnegative normalization before clamping.
        let dt = dt.max(0.);
        if let Err(error) = self.playback.update(clip, f64::from(dt.clamp(0., 0.25))) {
            self.playback.pause();
            self.render_error = Some(error.to_string());
            self.feedback_pending = true;
        }
        if self.playback.loop_mode == LoopMode::Once && self.playback.time >= clip.duration {
            self.playback.pause();
        }
        self.update_playback_widgets(ui);
    }

    fn update_playback_widgets(&self, ui: &mut DeclarativeUi) {
        let duration = self.clip().map_or(0., |c| c.duration);
        let progress = if duration > 0. {
            self.playback.time / duration
        } else {
            0.
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.timeline, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Slider>()
                    .unwrap()
                    .set_value(progress as f32)
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.time_label, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(format!("{:.2} / {duration:.2} s", self.playback.time))
            });
        if let Some((id, _)) = self.commands.iter().find(|(_, k)| *k == "play") {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_label(if self.playback.playing {
                            "暂停"
                        } else {
                            "播放"
                        })
                });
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
        #[cfg(feature = "pathtrace")]
        if self.model_trace_action(ui, controller, asset, action) {
            return true;
        }
        if let Some(nav) = ImageViewportAction::from_ui(action, self.viewport) {
            let size = ui
                .runtime()
                .scene()
                .with_widget(self.viewport, |w| w.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            #[cfg(feature = "pathtrace")]
            let camera_intent = matches!(nav.intent(), ViewportIntent::Orbit(d) | ViewportIntent::Pan(d) | ViewportIntent::Zoom(d) if d != Vec2::ZERO);
            let result = match nav.intent() {
                ViewportIntent::Orbit(d) => self.preview.orbit.rotate(d),
                ViewportIntent::Pan(d) => self.preview.orbit.pan(d, size),
                ViewportIntent::Zoom(d) => self.preview.orbit.zoom(d.y),
                _ => Ok(()),
            };
            if let Err(error) = result {
                self.set_message(ui, error.to_string());
            }
            #[cfg(feature = "pathtrace")]
            {
                if !camera_intent {
                    return true;
                }
                self.trace.invalidate_view();
                // Ordinary Raster navigation encodes the orbit directly; the document
                // dispatcher intentionally skips its read sync. Trace needs a new
                // immutable camera candidate through the same Host boundary here.
                if self.trace.view.enabled {
                    self.sync_model_trace(ui, controller, asset);
                }
            }
            return true;
        }
        if let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        {
            if action.kind != UiActionKind::SelectionChanged {
                return false;
            }
            if action.source == self.clips {
                let Some(version) = key
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.clip_versions.get(i))
                    .copied()
                else {
                    return false;
                };
                self.selected_clip = Some(version);
                self.playback.time = 0.;
                self.playback.pause();
            } else if action.source == self.speed {
                let Ok(value) = key.parse::<f64>() else {
                    return false;
                };
                if ![0.25, 0.5, 1., 2.].contains(&value) {
                    return false;
                }
                self.playback.speed = value;
            } else if action.source == self.light || action.source == self.environment {
                let Ok(value) = key.parse::<f32>() else {
                    return false;
                };
                if ![0., 0.5, 1., 2.].contains(&value) {
                    return false;
                }
                if action.source == self.light {
                    self.preview.set_light_intensity(value);
                } else {
                    self.environment_intensity = value;
                }
            } else {
                return false;
            }
        } else if let UiActionValue::Bool(value) = action.value {
            if action.kind != UiActionKind::ValueChanged {
                return false;
            }
            if action.source == self.ground {
                self.ground_enabled = value;
            } else if action.source == self.background {
                self.environment_background = value;
            } else if action.source == self.looping {
                self.playback.loop_mode = if value {
                    LoopMode::Loop
                } else {
                    LoopMode::Once
                };
            } else {
                return false;
            }
        } else if action.source == self.timeline
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::EditCancelled
            )
        {
            let UiActionValue::Number(value) = action.value else {
                return false;
            };
            if !value.is_finite() {
                return false;
            }
            let duration = self.clip().map_or(0., |c| c.duration);
            self.playback.pause();
            self.playback.time = value.clamp(0., 1.) * duration;
        } else if action.kind == UiActionKind::Activated {
            let Some((_, command)) = self.commands.iter().find(|(id, _)| *id == action.source)
            else {
                return false;
            };
            match *command {
                "fit" => self.preview.fit_requested = true,
                "reset" => {
                    self.preview.orbit = Default::default();
                    self.preview.fit_requested = true;
                }
                "darker" => self.exposure = (self.exposure - 0.5).max(-4.),
                "brighter" => self.exposure = (self.exposure + 0.5).min(4.),
                "rotate-environment" => {
                    self.environment_rotation = (self.environment_rotation
                        + std::f32::consts::FRAC_PI_4)
                        % std::f32::consts::TAU
                }
                "retry" => {
                    self.render_error = None;
                    self.preview.clear_resources();
                    controller.retry_model_preview(asset);
                }
                "play" => {
                    if self.playback.playing {
                        self.playback.pause();
                    } else if let Some(duration) = self.clip().map(|c| c.duration) {
                        if self.playback.time >= duration {
                            self.playback.time = 0.;
                        }
                        self.playback.play();
                    }
                }
                _ => return false,
            }
        } else {
            return false;
        }
        self.apply_settings();
        self.update_playback_widgets(ui);
        #[cfg(feature = "pathtrace")]
        self.trace.invalidate_view();
        true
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
        let bounds = ui
            .runtime()
            .scene()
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
        #[cfg(feature = "pathtrace")]
        let fitting = self.preview.fit_requested;
        if let Err(error) = self
            .preview
            .encode(frame, self.image, bounds, Some(source), animation)
        {
            frame.images.unregister(self.image);
            self.render_error = Some(error);
            self.playback.pause();
            self.feedback_pending = true;
        }
        #[cfg(feature = "pathtrace")]
        if fitting && !self.preview.fit_requested {
            self.notify_raster_fit_completed();
        }
    }
    fn set_message(&mut self, ui: &mut DeclarativeUi, message: String) {
        if self.message == message {
            return;
        }
        self.message = message.clone();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(message)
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
            // Surface availability withdraws scheduler demand; it does not
            // change the user's sampling pause policy across the next frame.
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
        if self.trace.resume_after_playback && !self.playback.playing {
            return eui_winit::FrameDemand {
                cpu_preparation_pending: true,
                ..Default::default()
            };
        }
        #[cfg(feature = "pathtrace")]
        if self.trace.resync_after_fit {
            return eui_winit::FrameDemand {
                cpu_preparation_pending: true,
                ..Default::default()
            };
        }
        #[cfg(feature = "pathtrace")]
        if self.trace.view.enabled && !self.preview.fit_requested {
            return self.trace.view.frame_demand(self.active);
        }
        let demand = eui_winit::FrameDemand {
            cpu_preparation_pending: self.preview.cpu_preparation_pending(),
            budget_deferred: self.preview.budget_deferred(),
            ..Default::default()
        };
        #[cfg(feature = "pathtrace")]
        {
            let mut demand = demand;
            // Playing animation or an explicit Raster switch must still drain
            // submitted Trace work; false forbids hidden sampling/preparation.
            demand.merge(self.trace.view.frame_demand(false));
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
