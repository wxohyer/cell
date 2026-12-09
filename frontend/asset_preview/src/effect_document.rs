//! 特效文档入口：在 AssetView 体系内将「粒子编辑器」与「实时烟火编辑器」彻底分离。
use crate::{
    effect_author_inspector::{
        EffectAuthorDecision, EffectSubmissionResult, EffectViewLease,
    },
    effect_preview::EffectPreview,
    fire_editor::FireInspector,
    model_data::ModelPreviewData,
    particle_editor::{
        ParticleHierarchyAction, ParticleHierarchyPanel, ParticleInspector,
        ParticleTimelineAction, ParticleTimelineWidget, ParticleVisibilityFilter,
    },
    project_port::PreviewProjectPort,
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

/// 特效文档协调者：按资源类型分派至独立的粒子编辑器（三栏）或独立实时烟火编辑器。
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
    // 独立的粒子编辑器组件（左层级树 + 右上下文属性表单 + 底部多轨时间轴）
    hierarchy_section: WidgetId,
    particle_inspector_section: WidgetId,
    particle_timeline_section: WidgetId,
    particle_timeline: WidgetId,
    hierarchy: ParticleHierarchyPanel,
    visibility: ParticleVisibilityFilter,
    particle_inspector: ParticleInspector,
    // 独立的实时烟火编辑器组件
    fire_inspector_section: WidgetId,
    fire_inspector: FireInspector,
    fire_mode: bool,
    author_generation: u64,
    analytical_controls: Vec<WidgetId>,
}

impl EffectDocument {
    pub fn new() -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_alt("粒子与特效预览 · 拖动旋转 / 右键平移 / 滚轮缩放");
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

        let mut guides = eui::Checkbox::new("辅助线");
        guides.set_checked(true);
        let guides_id = guides.id();
        analytical_controls.push(push_analytical_control(&mut row, Box::new(guides)));

        let toolbar = eui_components::EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let tools = eui_components::ViewportTools::new(Box::new(viewport), Box::new(toolbar))
            .expect("effect tools");

        let mut status = eui::Label::new("正在读取粒子资源…");
        status.style_mut().font_size = 11.;
        let status_id = status.id();

        let (hierarchy_widget, hierarchy) = ParticleHierarchyPanel::new();
        let mut hierarchy_vis = eui::Visibility::new(eui::WidgetVisibility::Visible);
        hierarchy_vis.set_child(hierarchy_widget);
        let hierarchy_section = hierarchy_vis.id();

        let (particle_form, particle_inspector) = ParticleInspector::new();
        let mut particle_vis = eui::Visibility::new(eui::WidgetVisibility::Visible);
        particle_vis.set_child(particle_form);
        let particle_inspector_section = particle_vis.id();

        let (fire_form, fire_inspector) = FireInspector::new();
        let mut fire_vis = eui::Visibility::new(eui::WidgetVisibility::Collapsed);
        fire_vis.set_child(fire_form);
        let fire_inspector_section = fire_vis.id();

        let mut right_host = eui::OverlayPanel::new();
        right_host
            .push(
                particle_vis,
                eui::OverlaySlot {
                    horizontal: eui::Align::Stretch,
                    vertical: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("particle inspector slot");
        right_host
            .push(
                fire_vis,
                eui::OverlaySlot {
                    horizontal: eui::Align::Stretch,
                    vertical: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("fire inspector slot");

        let timeline_widget = ParticleTimelineWidget::new();
        let particle_timeline = timeline_widget.id();
        let mut timeline_vis = eui::Visibility::new(eui::WidgetVisibility::Visible);
        timeline_vis.set_child(Box::new(timeline_widget));
        let particle_timeline_section = timeline_vis.id();

        let mut bottom_box = eui::VBox::new();
        bottom_box.set_padding(Vec2::ZERO);
        bottom_box.set_spacing(0.);
        bottom_box.push(timeline_vis);
        bottom_box.push(status);

        let mut dock = eui::DockPanel::new();
        dock.set_left(eui::DockItem::new(
            hierarchy_vis,
            eui::DockSize::Pixels(224.),
        ));
        dock.set_center(tools);
        dock.set_right(eui::DockItem::new(right_host, eui::DockSize::Pixels(304.)));
        dock.set_bottom(eui::DockItem::new(
            bottom_box,
            eui::DockSize::Pixels(164.),
        ));

        let mut preview = EffectPreview::default();
        preview.guides = true;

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
                preview,
                clock: None,
                version: None,
                active: false,
                error: None,
                particles: 0,
                feedback: false,
                hierarchy_section,
                particle_inspector_section,
                particle_timeline_section,
                particle_timeline,
                hierarchy,
                visibility: ParticleVisibilityFilter::default(),
                particle_inspector,
                fire_inspector_section,
                fire_inspector,
                fire_mode: false,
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
                    EffectViewLease {
                        owner: self.viewport,
                        generation: self.author_generation,
                    },
                );
                self.particle_inspector.retire(ui);
                self.fire_inspector.retire(ui);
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
        let lease = EffectViewLease {
            owner: self.viewport,
            generation: self.author_generation,
        };
        controller.request_effect_author(Some(asset), lease);
        if let Some((version, lease, result)) = controller.take_effect_author_receipt() {
            if self.fire_mode {
                self.fire_inspector.complete(ui, version, lease, result);
            } else {
                self.particle_inspector.complete(ui, version, lease, result);
            }
        }

        // 先检测是否为实时烟火，确保粒子编辑器与烟火编辑器严格分流
        let frame = controller.effect_author_frame(asset);
        let is_fire_author = frame
            .as_ref()
            .and_then(|f| f.author)
            .and_then(|a| cell_3d::asset::AssetDocument::decode(&a.document.bytes).ok())
            .is_some_and(|d| matches!(d.data, cell_3d::asset::AssetData::Effect(e) if e.fire.is_some()));

        if is_fire_author {
            self.fire_mode = true;
            self.fire_inspector.sync(ui, frame);
            self.refresh_author_preview();
            self.update_widgets(ui);
            return;
        }

        self.fire_mode = false;
        self.particle_inspector.sync(ui, frame);
        if self.preview.fire.is_some() {
            self.preview.clear_resources();
            self.error = None;
        }

        let particle_candidate = self.particle_inspector.preview_candidate();
        if particle_candidate.is_none() && !self.preview.is_ready() {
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
                        self.visibility = ParticleVisibilityFilter::default();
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
        self.sync_hierarchy(ui);
        self.update_widgets(ui);
    }

    fn sync_hierarchy(&mut self, ui: &mut DeclarativeUi) {
        if self.fire_mode {
            return;
        }
        let asset = self
            .particle_inspector
            .draft()
            .or_else(|| self.preview.asset());
        self.hierarchy.sync(
            ui.runtime_mut().scene_mut(),
            asset,
            self.particle_inspector.selected(),
            &self.visibility,
            self.particle_inspector.is_writable(),
        );
    }

    fn refresh_author_preview(&mut self) {
        if self.fire_mode {
            if let Some((version, generation, candidate)) = self.fire_inspector.preview_candidate()
            {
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
            }
            return;
        }
        self.preview.set_visibility_and_selection(
            self.visibility.clone(),
            self.particle_inspector.selected().clone(),
        );
        if let Some((version, generation, candidate)) = self.particle_inspector.preview_candidate()
        {
            if let Err(error) = self
                .preview
                .set_author_candidate(version, generation, candidate)
            {
                self.error = Some(error);
                return;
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

        // 1. 左侧粒子结构浏览器事件（仅粒子编辑器模式）
        if !self.fire_mode {
            let current_asset = self
                .particle_inspector
                .draft()
                .or_else(|| self.preview.asset())
                .cloned();
            if let Some(h_action) = self.hierarchy.action(current_asset.as_ref(), action) {
                match h_action {
                    ParticleHierarchyAction::Select(sel) => {
                        self.particle_inspector.set_selected(ui, sel);
                    }
                    ParticleHierarchyAction::ToggleVisibility(key) => {
                        self.visibility.toggle_key(&key);
                    }
                    ParticleHierarchyAction::ToggleSolo => {
                        self.visibility.solo = !self.visibility.solo;
                    }
                    ParticleHierarchyAction::ShowAll => {
                        self.visibility = ParticleVisibilityFilter::default();
                    }
                    ParticleHierarchyAction::AddEmitter => {
                        self.particle_inspector.add_emitter(ui);
                    }
                    ParticleHierarchyAction::AddPath => {
                        self.particle_inspector.add_path(ui);
                    }
                    ParticleHierarchyAction::AddAnchor => {
                        self.particle_inspector.add_anchor(ui);
                    }
                    ParticleHierarchyAction::SetQuery(q) => {
                        self.hierarchy.set_query(q);
                    }
                    ParticleHierarchyAction::Handled => {}
                }
                self.refresh_author_preview();
                self.sample();
                self.sync_hierarchy(ui);
                self.update_widgets(ui);
                return true;
            }
            if let Some(t_action) = ParticleTimelineWidget::parse_action(
                self.particle_timeline,
                current_asset.as_ref(),
                action,
            ) {
                match t_action {
                    ParticleTimelineAction::Scrub(phase) => {
                        if let Some(c) = &mut self.clock {
                            c.playing = false;
                            if let Err(e) = c.seek(phase.clamp(0., 1.) * c.duration_seconds()) {
                                self.error = Some(e.to_string());
                            }
                        }
                    }
                    ParticleTimelineAction::Select(sel) => {
                        self.particle_inspector.set_selected(ui, sel);
                        self.refresh_author_preview();
                        self.sync_hierarchy(ui);
                    }
                }
                self.sample();
                self.update_widgets(ui);
                return true;
            }
        }

        // 2. 右侧独立属性表单事件（粒子 vs 烟火）
        let decision = if self.fire_mode {
            self.fire_inspector.action(ui, action)
        } else {
            self.particle_inspector.action(ui, action)
        };
        if let Some(decision) = decision {
            match decision {
                EffectAuthorDecision::Retry => {
                    if let Err(error) = controller.retry_effect_author(asset) {
                        if self.fire_mode {
                            self.fire_inspector.report_error(ui, error);
                        } else {
                            self.particle_inspector.report_error(ui, error);
                        }
                    }
                }
                EffectAuthorDecision::Verify => {
                    if let Err(error) = controller.verify_effect_write() {
                        if self.fire_mode {
                            self.fire_inspector.report_error(ui, error);
                        } else {
                            self.particle_inspector.report_error(ui, error);
                        }
                    }
                }
                EffectAuthorDecision::Updated => {}
                EffectAuthorDecision::Apply(request) => {
                    let version = request.version;
                    let lease = request.lease;
                    if let Err(error) = controller.apply_effect_author(*request) {
                        let rejected = EffectSubmissionResult::Rejected(error);
                        if self.fire_mode {
                            self.fire_inspector.complete(ui, version, lease, rejected);
                        } else {
                            self.particle_inspector
                                .complete(ui, version, lease, rejected);
                        }
                    }
                }
            }
            self.refresh_author_preview();
            self.sync_hierarchy(ui);
            self.update_widgets(ui);
            return true;
        }

        // 3. 3D 视口轨道导航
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

        // 4. 播放工具栏与时间轴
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
        let fire_active = self.fire_mode || self.preview.fire.is_some();

        // 切换粒子编辑器（三栏 + 底部多轨时间轴）与实时烟火编辑器（独立表单）
        for (id, visible) in [
            (self.hierarchy_section, !fire_active),
            (self.particle_inspector_section, !fire_active),
            (self.particle_timeline_section, !fire_active),
            (self.fire_inspector_section, fire_active),
        ] {
            let vis = if visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            };
            if scene.with_widget(id, |w| w.visibility()) != Some(vis) {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(vis);
                });
            }
        }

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
        let timeline_asset = self
            .particle_inspector
            .draft()
            .or_else(|| self.preview.asset());
        let timeline_phase = if duration > 0. { time / duration } else { 0. };
        let selected = self.particle_inspector.selected();
        let visibility = &self.visibility;
        scene.with_widget_mut_preserving_structure(self.particle_timeline, |w| {
            w.as_any_mut()
                .downcast_mut::<ParticleTimelineWidget>()
                .unwrap()
                .sync_state(timeline_asset, selected, visibility, timeline_phase);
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
            .map(|e| format!("粒子编辑器：{e}"))
            .unwrap_or_else(|| {
                if self.preview.is_ready() {
                    format!(
                        "{} · {} 活跃 / {} 峰值 / 4096 上限 · {} 表面 · {} 体积 · {}",
                        self.preview.name(),
                        self.particles,
                        self.preview.peak_particle_candidates(),
                        self.preview.surface_count(),
                        self.preview.volume_count(),
                        self.preview.mode_label()
                    )
                } else {
                    "正在读取粒子资源与贴图…".into()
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
        if self.fire_mode {
            self.fire_inspector.cancel_unconfirmed_draft(ui);
        } else {
            self.particle_inspector.cancel_unconfirmed_draft(ui);
        }
    }

    pub fn has_unconfirmed_author_draft(&self) -> bool {
        self.active
            && if self.fire_mode {
                self.fire_inspector.has_unconfirmed_draft()
            } else {
                self.particle_inspector.has_unconfirmed_draft()
            }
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
