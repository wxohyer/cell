//! 特效文档入口：
//! - 解析型粒子模式（`.fx` 非实时烟火）：中央视口仅保留纯净 3D `ImageViewport`（零交互 UI 叠加），
//!   由外层工作台（左层级 / 右属性 / 底部时间轴与曲线 / 顶部标题栏）协同驱动。
//! - 实时烟火模式（`fire.is_some()`）：保持独立的烟火工具栏、状态栏与 `FireInspector`，互不耦合。
use crate::{
    effect_author_inspector::{
        EffectAuthorDecision, EffectAuthorVersion, EffectSubmissionResult, EffectViewLease,
    },
    effect_preview::EffectPreview,
    fire_editor::FireInspector,
    model_data::ModelPreviewData,
    particle_editor::{ParticleSelection, ParticleVisibilityFilter},
    project_port::PreviewProjectPort,
};
use cell_3d::{effects::EffectAsset, projection::ResourceVersion, runtime::PlaybackGroup};
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, Widget, WidgetId, WidgetRef,
    WidgetVisibility,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportNavigationAction};
use math::{Rect, Vec2};

/// 由顶部标题栏或快捷键发往粒子预览视口的控制命令。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleCommand {
    TogglePlay,
    StopReset,
    StepPrevious,
    StepNext,
    ToggleLoop,
    ToggleGuides,
    ToggleGround,
    ToggleWhiteBackground,
    FitView,
    RetryPreview,
}

/// 粒子视口当前的播放与视图开关状态，供顶部标题栏同步选中/禁用态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParticleToolbarState {
    pub playing: bool,
    pub looping: bool,
    pub guides: bool,
    pub ground: bool,
    pub white_background: bool,
    pub ready: bool,
}

/// 特效文档视口：粒子模式下为纯净 3D 视口，烟火模式下按需挂载实时烟火工具栏与表单。
pub struct EffectDocument {
    pub viewport: WidgetId,
    pub toolbar: WidgetId,
    tools: WidgetId,
    image: ExternalImageId,
    // 仅实时烟火模式可见的控件
    fire_inspector_section: WidgetId,
    fire_status_section: WidgetId,
    fire_status: WidgetId,
    fire_time: WidgetId,
    fire_ground: WidgetId,
    fire_background: WidgetId,
    fire_commands: Vec<(WidgetId, &'static str)>,
    fire_inspector: FireInspector,
    fire_mode: bool,
    // 共享预览状态
    preview: EffectPreview,
    clock: Option<PlaybackGroup>,
    version: Option<ResourceVersion>,
    active: bool,
    error: Option<String>,
    particles: usize,
    feedback: bool,
    author_generation: u64,
    parked_particle: Option<Box<crate::particle_editor::inspector::ParticleTabState>>,
    particle_draft_dirty: bool,
    particle_transform_feedback: Option<String>,
}

impl EffectDocument {
    pub fn new() -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_blender_navigation(true);
        viewport.set_emit_gestures(true);
        viewport.set_emit_transform_keys(true);
        viewport.set_alt("粒子与特效预览 · 中键环绕，Shift + 中键平移，滚轮缩放");
        let viewport_id = viewport.id();

        // 实时烟火专用浮层工具栏（解析型粒子模式下保持 Collapsed，绝不遮挡视口）
        let mut row = eui::WrapBox::new();
        row.set_padding(Vec2::new(6., 4.));
        row.set_spacing(Vec2::new(5., 4.));
        let mut fire_commands = Vec::new();
        for (label, key, icon) in [
            ("播放", "play", "cell/actions/play"),
            ("停止", "stop", "cell/actions/stop"),
            ("后一帧", "next", "cell/actions/step-over"),
            ("适应", "fit", "cell/navigation/fit-view"),
            ("重试", "retry", "cell/navigation/refresh"),
        ] {
            let button = eui_components::edit_toolbar_button(label, icon);
            fire_commands.push((button.id(), key));
            row.push(button);
        }
        let mut time_label = eui::Label::new("实时烟火");
        time_label.set_theme_style(|_, style| style.font_size = 11.);
        let fire_time = time_label.id();
        row.push(time_label);

        let mut ground = eui::Checkbox::new("地面");
        ground.set_checked(true);
        let fire_ground = ground.id();
        row.push(ground);

        let background = eui::Checkbox::new("白底");
        let fire_background = background.id();
        row.push(background);

        let toolbar = eui_components::EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();

        // 实时烟火独立表单（解析型粒子模式下保持 Collapsed 且不占宽度）
        let (fire_form, fire_inspector) = FireInspector::new();
        let mut fire_dock = eui::DockPanel::new();
        fire_dock.set_right(eui::DockItem::with_widget(
            fire_form,
            eui::DockSize::Pixels(304.),
        ));
        let mut fire_vis = eui::Visibility::new(WidgetVisibility::Collapsed);
        fire_vis.set_child(Box::new(fire_dock));
        let fire_inspector_section = fire_vis.id();

        let mut main_row = eui::HBox::new();
        main_row.set_padding(Vec2::ZERO);
        main_row.set_spacing(0.);
        main_row
            .add_child_with_slot(
                Box::new(viewport),
                eui::LinearSlot {
                    grow: 1.,
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("effect viewport row slot");
        main_row
            .add_child_with_slot(
                Box::new(fire_vis),
                eui::LinearSlot {
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("fire inspector row slot");

        let mut status = eui::Label::new("实时烟火");
        status.set_theme_style(|_, style| style.font_size = 11.);
        let fire_status = status.id();
        let mut status_vis = eui::Visibility::new(WidgetVisibility::Collapsed);
        status_vis.set_child(Box::new(status));
        let fire_status_section = status_vis.id();

        let mut content = eui::VBox::new();
        content.set_padding(Vec2::ZERO);
        content.set_spacing(0.);
        content
            .add_child_with_slot(
                Box::new(main_row),
                eui::LinearSlot {
                    grow: 1.,
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("effect main row slot");
        content
            .add_child_with_slot(
                Box::new(status_vis),
                eui::LinearSlot {
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("fire status slot");

        let mut tools = eui_components::ViewportTools::new(Box::new(content), Box::new(toolbar))
            .expect("effect viewport tools");
        // 解析型粒子模式下隐藏浮动工具栏，确保中央视口零交互 UI 叠加
        tools.panel_mut().set_visible(false);
        let tools_id = tools.id();

        let mut preview = EffectPreview::default();
        preview.guides = true;

        (
            Box::new(tools),
            Self {
                viewport: viewport_id,
                toolbar: toolbar_id,
                tools: tools_id,
                image,
                fire_inspector_section,
                fire_status_section,
                fire_status,
                fire_time,
                fire_ground,
                fire_background,
                fire_commands,
                fire_inspector,
                fire_mode: false,
                preview,
                clock: None,
                version: None,
                active: false,
                error: None,
                particles: 0,
                feedback: false,
                author_generation: 0,
                parked_particle: None,
                particle_draft_dirty: false,
                particle_transform_feedback: None,
            },
        )
    }

    pub fn is_particle_mode(&self) -> bool {
        self.active && self.is_particle_document()
    }

    /// The resource kind stays available while Logic suspends its visual preview.
    pub fn is_particle_document(&self) -> bool {
        !self.fire_mode && self.preview.fire.is_none()
    }

    pub fn park_particle_panel(
        &mut self,
        inspector: &mut crate::particle_editor::ParticleInspector,
        ui: &mut DeclarativeUi,
    ) {
        self.parked_particle = inspector.suspend_tab(ui);
    }

    pub fn sync_particle_panel(
        &mut self,
        inspector: &mut crate::particle_editor::ParticleInspector,
        ui: &mut DeclarativeUi,
        frame: Option<crate::effect_author_inspector::EffectAuthorFrame<'_>>,
        visual: bool,
    ) {
        inspector.sync_tab(ui, frame, visual, &mut self.parked_particle);
    }

    pub fn particle_author_lease(&self) -> EffectViewLease {
        EffectViewLease {
            owner: self.viewport,
            generation: self.author_generation,
        }
    }

    pub fn particle_preview_asset(&self) -> Option<&EffectAsset> {
        self.preview.asset()
    }

    pub fn particle_transform_camera(
        &self,
        version: EffectAuthorVersion,
        size: Vec2,
    ) -> Result<render::three_d::StaticCamera, String> {
        if !self.preview.has_author_version(version) {
            return Err("粒子视口正在等待当前作者版本".into());
        }
        self.preview
            .orbit
            .camera(size)
            .map_err(|error| error.to_string())
    }

    pub fn preview_particle_transform(
        &mut self,
        candidate: Option<&EffectAsset>,
        feedback: Option<String>,
    ) -> Result<(), String> {
        self.particle_transform_feedback = feedback;
        self.preview.set_spatial_draft(candidate)?;
        self.sample();
        Ok(())
    }

    pub fn set_particle_transform_feedback(&mut self, message: String) {
        self.particle_transform_feedback = Some(message);
    }

    pub fn particle_phase(&self) -> f64 {
        let Some(c) = &self.clock else {
            return 0.;
        };
        let duration = c.duration_seconds();
        if duration <= 0. {
            return 0.;
        }
        let time = if c.looping {
            c.time_seconds().rem_euclid(duration)
        } else {
            c.time_seconds()
        };
        (time / duration).clamp(0., 1.)
    }

    pub fn particle_toolbar_state(&self) -> ParticleToolbarState {
        let (playing, looping) = self
            .clock
            .as_ref()
            .map_or((false, true), |c| (c.playing, c.looping));
        ParticleToolbarState {
            playing: playing && self.preview.is_ready(),
            looping,
            guides: self.preview.guides,
            ground: self.preview.ground,
            white_background: self.preview.white_background,
            ready: self.preview.is_ready(),
        }
    }

    pub fn particle_status_summary(&self) -> String {
        if let Some(message) = &self.particle_transform_feedback {
            return message.clone();
        }
        if let Some(e) = &self.error {
            return format!("粒子错误：{e}");
        }
        if !self.preview.is_ready() {
            return "正在加载…".into();
        }
        let (time, duration) = self
            .clock
            .as_ref()
            .map(|c| {
                let t = if c.looping {
                    c.time_seconds().rem_euclid(c.duration_seconds())
                } else {
                    c.time_seconds()
                };
                (t, c.duration_seconds())
            })
            .unwrap_or((0., 1.));
        format!(
            "帧 {} · {time:.2}/{duration:.2}s · {} 粒子",
            (time * 60.).floor() as u64,
            self.particles
        )
    }

    pub fn apply_particle_command(
        &mut self,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        cmd: ParticleCommand,
    ) {
        if self.fire_mode || self.preview.fire.is_some() {
            return;
        }
        match cmd {
            ParticleCommand::TogglePlay => {
                if let Some(c) = &mut self.clock {
                    if !c.playing && !c.looping && c.time_seconds() >= c.last_frame_seconds() {
                        c.reset();
                    }
                    c.playing = !c.playing;
                }
            }
            ParticleCommand::StopReset => {
                if let Some(c) = &mut self.clock {
                    c.playing = false;
                    c.reset();
                }
            }
            ParticleCommand::StepPrevious => {
                if let Some(c) = &mut self.clock {
                    c.step_frame(false);
                }
            }
            ParticleCommand::StepNext => {
                if let Some(c) = &mut self.clock {
                    c.step_frame(true);
                }
            }
            ParticleCommand::ToggleLoop => {
                if let Some(c) = &mut self.clock {
                    let phase = c.phase_seconds();
                    c.looping = !c.looping;
                    let _ = c.seek(phase);
                }
            }
            ParticleCommand::ToggleGuides => {
                self.preview.guides = !self.preview.guides;
            }
            ParticleCommand::ToggleGround => {
                self.preview.ground = !self.preview.ground;
            }
            ParticleCommand::ToggleWhiteBackground => {
                self.preview.white_background = !self.preview.white_background;
            }
            ParticleCommand::FitView => {
                self.preview.fit_requested = true;
            }
            ParticleCommand::RetryPreview => {
                self.error = None;
                let builtin_author = self.preview.builtin_author.is_some();
                self.preview.clear_resources();
                if builtin_author {
                    if let Err(error) = controller.retry_effect_author(asset) {
                        self.error = Some(error);
                    }
                } else {
                    controller.retry_model_preview(asset);
                }
            }
        }
        self.sample();
    }

    pub fn seek_particle_phase(&mut self, phase: f64) {
        if self.fire_mode || self.preview.fire.is_some() || !phase.is_finite() {
            return;
        }
        if let Some(c) = &mut self.clock {
            c.playing = false;
            if let Err(e) = c.seek(phase.clamp(0., 1.) * c.duration_seconds()) {
                self.error = Some(e.to_string());
            }
        }
        self.sample();
    }

    pub fn sync_particle_preview(
        &mut self,
        visibility: ParticleVisibilityFilter,
        selected: ParticleSelection,
        candidate: Option<(EffectAuthorVersion, u64, &EffectAsset)>,
        has_unconfirmed_draft: bool,
    ) {
        self.particle_draft_dirty = has_unconfirmed_draft;
        if self.fire_mode || self.preview.fire.is_some() {
            return;
        }
        self.preview
            .set_visibility_and_selection(visibility, selected);
        if !self.preview.is_ready() {
            return;
        }
        if let Some((version, generation, asset)) = candidate {
            if let Err(error) = self
                .preview
                .set_author_candidate(version, generation, asset)
            {
                self.error = Some(error);
                return;
            }
            self.sample();
        }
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
                self.fire_inspector.retire(ui);
                self.particle_draft_dirty = false;
                self.particle_transform_feedback = None;
                let _ = self.preview.set_spatial_draft(None);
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

        let frame = controller.effect_author_frame(asset);
        let author = frame
            .as_ref()
            .filter(|frame| frame.lease == lease && frame.error.is_none())
            .and_then(|frame| {
                let author = frame.author?;
                if author.asset != asset
                    || author.project != frame.project
                    || author.project_revision != frame.project_revision
                {
                    return None;
                }
                let cell_3d::asset::AssetData::Effect(effect) =
                    cell_3d::asset::AssetDocument::decode(&author.document.bytes)
                        .ok()?
                        .data
                else {
                    return None;
                };
                Some((
                    EffectAuthorVersion {
                        project: author.project,
                        asset,
                        project_revision: author.project_revision,
                        author_revision: author.document.revision,
                    },
                    effect,
                ))
            });
        let is_fire_author = author
            .as_ref()
            .is_some_and(|(_, effect)| effect.fire.is_some());

        if is_fire_author {
            self.fire_mode = true;
            if let Some((version, lease, result)) = controller.take_effect_author_receipt() {
                self.fire_inspector.complete(ui, version, lease, result);
            }
            let frame = controller.effect_author_frame(asset);
            self.fire_inspector.sync(ui, frame);
            self.refresh_fire_preview();
            self.update_widgets(ui);
            return;
        }

        self.fire_mode = false;
        if self.preview.fire.is_some() {
            self.preview.clear_resources();
            self.error = None;
        }

        // 分页作者文档可以直接预览内置贴图，包括尚未保存的新粒子文档。
        if let Some((version, effect)) = &author
            && EffectPreview::uses_builtin_resources(effect)
        {
            self.sync_builtin_particle_author(*version, effect);
            self.update_widgets(ui);
            return;
        }
        if self.preview.builtin_author.is_some() {
            if author.is_none() && frame.as_ref().is_none_or(|frame| frame.error.is_none()) {
                return;
            }
            self.preview.clear_resources();
        }
        let Some((version, effect)) = author else {
            self.retire_particle_preview(frame.and_then(|frame| frame.error).map(str::to_owned));
            self.update_widgets(ui);
            return;
        };

        controller.request_model_preview(asset);
        if let Some(error) = controller.model_preview_error(asset) {
            self.retire_particle_preview(Some(error.into()));
        } else if let Some(data) = controller.model_preview_data(asset)
            && let ModelPreviewData::Effect(snapshot) = data.as_ref()
            && snapshot.project == version.project
            && snapshot.project_revision == version.project_revision
            && snapshot.root.asset == asset
            && snapshot
                .effects
                .get(&snapshot.root)
                .is_some_and(|source| source.resources == effect.resources)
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
                            c.playing = true;
                        }
                        self.version = Some(snapshot.root);
                        self.error = None;
                    }
                    self.sample();
                }
                Err(error) => self.retire_particle_preview(Some(error)),
            }
        } else {
            self.retire_particle_preview(None);
        }
        self.update_widgets(ui);
    }

    fn retire_particle_preview(&mut self, error: Option<String>) {
        // Keep the clock and camera for a retry of this version, but never sample
        // a previous texture set while waiting for the current authorization.
        if self.preview.is_ready() {
            self.preview.clear_resources();
        }
        self.particles = 0;
        self.error = error;
    }

    fn sync_builtin_particle_author(&mut self, version: EffectAuthorVersion, effect: &EffectAsset) {
        let previous = self.preview.builtin_author;
        if previous == Some(version) {
            return;
        }
        if let Err(error) = self.preview.set_builtin_author(version, effect) {
            self.error = Some(error);
            return;
        }
        self.version = None;
        let duration = f64::from(effect.duration_ticks) / f64::from(effect.tick_rate);
        if previous.is_none()
            || self
                .clock
                .as_ref()
                .is_none_or(|c| c.duration_seconds() != duration)
        {
            let periodic = effect.play_mode == cell_3d::effects::PlayMode::Periodic;
            let old_clock = self.clock.take().filter(|_| previous.is_some());
            self.clock = PlaybackGroup::new(duration).ok().map(|mut clock| {
                clock.looping = old_clock.as_ref().map_or(periodic, |c| c.looping);
                clock.playing = old_clock.as_ref().is_none_or(|c| c.playing);
                if let Some(old_clock) = old_clock {
                    clock.speed = old_clock.speed;
                    let _ = clock.seek(old_clock.phase_seconds());
                }
                clock
            });
        }
        self.sample();
    }

    fn refresh_fire_preview(&mut self) {
        if let Some((version, generation, candidate)) = self.fire_inspector.preview_candidate() {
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
    }

    fn sample(&mut self) {
        if self.preview.fire.is_some() || !self.preview.is_ready() {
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

        // 1. 3D 视口轨道导航（粒子与烟火模式共用）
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
                    self.preview.frame_selection(size)
                }
                Some(ViewportNavigationAction::FrameAll) => {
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
            if let Err(e) = result {
                self.error = Some(e.to_string());
            }
            return true;
        }

        // 解析型粒子模式下视口无交互 UI
        if !self.fire_mode {
            return false;
        }

        // 2. 实时烟火独立属性表单事件
        if let Some(decision) = self.fire_inspector.action(ui, action) {
            match decision {
                EffectAuthorDecision::Retry => {
                    if let Err(error) = controller.retry_effect_author(asset) {
                        self.fire_inspector.report_error(ui, error);
                    }
                }
                EffectAuthorDecision::Verify => {
                    if let Err(error) = controller.verify_effect_write() {
                        self.fire_inspector.report_error(ui, error);
                    }
                }
                EffectAuthorDecision::Updated => {}
                EffectAuthorDecision::Apply(request) => {
                    let version = request.version;
                    let lease = request.lease;
                    if let Err(error) = controller.apply_effect_author(*request) {
                        self.fire_inspector.complete(
                            ui,
                            version,
                            lease,
                            EffectSubmissionResult::Rejected(error),
                        );
                    }
                }
            }
            self.refresh_fire_preview();
            self.update_widgets(ui);
            return true;
        }

        // 3. 实时烟火工具栏命令
        if action.kind == UiActionKind::Activated {
            let Some((_, cmd)) = self
                .fire_commands
                .iter()
                .find(|(id, _)| *id == action.source)
            else {
                return false;
            };
            match *cmd {
                "fit" => self.preview.fit_requested = true,
                "retry" => {
                    self.error = None;
                    self.preview.clear_resources();
                    controller.retry_model_preview(asset);
                }
                "play" => {
                    if let Some(fire) = &mut self.preview.fire {
                        fire.playing = !fire.playing;
                        fire.reset_clock();
                        self.error = None;
                    }
                }
                "stop" => {
                    if let Some(fire) = &mut self.preview.fire {
                        fire.stop();
                    }
                }
                "next" => {
                    if let Some(fire) = &mut self.preview.fire {
                        fire.single_step();
                    }
                }
                _ => return false,
            }
        } else if action.kind == UiActionKind::ValueChanged {
            let UiActionValue::Bool(value) = action.value else {
                return false;
            };
            if action.source == self.fire_ground {
                self.preview.ground = value;
            } else if action.source == self.fire_background {
                self.preview.white_background = value;
            } else {
                return false;
            }
        } else {
            return false;
        }
        self.update_widgets(ui);
        true
    }

    fn update_widgets(&mut self, ui: &mut DeclarativeUi) {
        let scene = ui.runtime_mut().scene_mut();
        let fire_active = self.fire_mode || self.preview.fire.is_some();
        scene.with_widget_mut_preserving_structure(self.tools, |w| {
            if let Some(tools) = w
                .as_any_mut()
                .downcast_mut::<eui_components::ViewportTools>()
            {
                tools.panel_mut().set_visible(fire_active);
            }
        });

        for (id, visible) in [
            (self.fire_inspector_section, fire_active),
            (self.fire_status_section, fire_active),
        ] {
            let vis = if visible {
                WidgetVisibility::Visible
            } else {
                WidgetVisibility::Collapsed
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

        if let Some(fire) = &self.preview.fire {
            scene.with_widget_mut_preserving_structure(self.fire_time, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text("实时烟火")
            });
            scene.with_widget_mut_preserving_structure(self.fire_status, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(
                        self.error
                            .as_ref()
                            .map_or_else(|| fire.status(), |e| format!("烟火预览 · {e}")),
                    )
            });
            if let Some((id, _)) = self.fire_commands.iter().find(|(_, key)| *key == "play") {
                scene.with_widget_mut_preserving_structure(*id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_label(if fire.playing { "暂停" } else { "播放" })
                });
            }
        }
        self.feedback = false;
    }

    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        if !self.preview.is_ready() {
            frame.images.unregister(self.image);
            return;
        }
        if !self.active {
            return;
        }
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        self.preview.viewport_palette = scene_view::viewport_palette(&ui.theme());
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
        }
    }

    pub fn has_unconfirmed_author_draft(&self) -> bool {
        self.active
            && if self.fire_mode {
                self.fire_inspector.has_unconfirmed_draft()
            } else {
                self.particle_draft_dirty || self.particle_transform_feedback.is_some()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{image_decode::ImagePreview, material_data::MaterialPreviewData};
    use cell_project::{ProjectAuthorDocument, ProjectDomainAdapter, ProjectRevision};
    use eui::{UiInput, UiScene};
    use std::sync::Arc;

    struct PagedParticlePort {
        author: ProjectAuthorDocument,
        lease: Option<EffectViewLease>,
        author_error: Option<&'static str>,
        preview: Option<Arc<ModelPreviewData>>,
        preview_error: Option<&'static str>,
    }

    impl PreviewProjectPort for PagedParticlePort {
        fn request_effect_author(&mut self, asset: Option<AssetId>, lease: EffectViewLease) {
            self.lease = (asset == Some(self.author.asset)).then_some(lease);
        }
        fn effect_author_frame(
            &self,
            asset: AssetId,
        ) -> Option<crate::effect_author_inspector::EffectAuthorFrame<'_>> {
            (asset == self.author.asset).then_some(())?;
            Some(crate::effect_author_inspector::EffectAuthorFrame {
                project: self.author.project,
                asset,
                project_revision: self.author.project_revision,
                lease: self.lease?,
                author: self.author_error.is_none().then_some(&self.author),
                writable: true,
                pending: false,
                unknown: false,
                error: self.author_error,
            })
        }
        fn request_model_preview(&mut self, _: AssetId) -> bool {
            assert!(
                self.author.saved_revision.is_some(),
                "内置贴图粒子的作者预览不应请求原始资源索引"
            );
            false
        }
        fn retry_model_preview(&mut self, _: AssetId) -> bool {
            false
        }
        fn model_preview_data(&self, _: AssetId) -> Option<Arc<ModelPreviewData>> {
            self.preview.clone()
        }
        fn model_preview_error(&self, _: AssetId) -> Option<&str> {
            self.preview_error
        }
        fn image_preview(&self, _: AssetId) -> Option<&ImagePreview> {
            None
        }
        fn image_preview_error(&self, _: AssetId) -> Option<&str> {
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
            true
        }
        fn has_pending_operation(&self) -> bool {
            false
        }
    }

    #[test]
    fn paged_particle_author_starts_playback_without_a_saved_resource_snapshot() {
        let asset = AssetId::from_bytes([2; 16]).unwrap();
        let definition = scene_editor::EffectAdapter::new()
            .create_document(asset)
            .unwrap();
        let mut port = PagedParticlePort {
            author: ProjectAuthorDocument {
                project: db::ProjectId::from_bytes([1; 16]).unwrap(),
                asset,
                project_revision: ProjectRevision::new(1),
                saved_revision: None,
                document: cell_project::ProjectWorkingCopy {
                    domain: "cell.effect".into(),
                    revision: 1,
                    bytes: Arc::new(definition).into(),
                    dirty: true,
                },
                references: vec![],
            },
            lease: None,
            author_error: None,
            preview: None,
            preview_error: Some("模型资源版本身份不匹配"),
        };
        let mut ui = DeclarativeUi::new_with_theme(
            "<DockPanel/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            Default::default(),
            eui::Theme::dark(),
            eui::font::FontAtlas::default(),
        )
        .unwrap();
        let (_, mut doc) = EffectDocument::new();
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.particle_toolbar_state().ready);
        assert!(doc.particle_toolbar_state().playing);
        assert!(doc.error.is_none());
        doc.seek_particle_phase(0.25);
        assert!(doc.particles > 0);
        let phase = doc.particle_phase();
        port.author.project_revision = ProjectRevision::new(2);
        doc.sync(&mut ui, &mut port, asset, true);
        assert_eq!(doc.particle_phase(), phase);
    }

    #[test]
    fn external_particle_preview_retires_stale_frames_and_recovers_at_the_same_revision() {
        use cell_3d::asset::{AssetData, AssetDocument};
        let snapshot = crate::effect_preview::tests::fixture();
        let asset = snapshot.root.asset;
        let effect = snapshot.effects[&snapshot.root].as_ref().clone();
        let definition = AssetDocument::new(AssetData::Effect(effect))
            .encode()
            .unwrap();
        let authorized = Arc::new(ModelPreviewData::Effect(snapshot.clone()));
        let mut port = PagedParticlePort {
            author: ProjectAuthorDocument {
                project: snapshot.project,
                asset,
                project_revision: snapshot.project_revision,
                saved_revision: Some(snapshot.root.revision),
                document: cell_project::ProjectWorkingCopy {
                    domain: "cell.effect".into(),
                    revision: 1,
                    bytes: Arc::new(definition).into(),
                    dirty: false,
                },
                references: vec![],
            },
            lease: None,
            author_error: None,
            preview: Some(authorized.clone()),
            preview_error: None,
        };
        let mut ui = DeclarativeUi::new_with_theme(
            "<DockPanel/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            Default::default(),
            eui::Theme::dark(),
            eui::font::FontAtlas::default(),
        )
        .unwrap();
        let (_, mut doc) = EffectDocument::new();
        let restore =
            |doc: &mut EffectDocument, port: &mut PagedParticlePort, ui: &mut DeclarativeUi| {
                port.author_error = None;
                port.preview_error = None;
                port.preview = Some(authorized.clone());
                doc.sync(ui, port, asset, true);
                assert!(doc.particle_toolbar_state().ready);
                assert!(doc.error.is_none());
                doc.seek_particle_phase(137.5 / 960.);
                assert_eq!(doc.preview.surface_count(), 1);
            };
        let unavailable = |doc: &EffectDocument, expected: &str| {
            assert_eq!(doc.particle_status_summary(), expected);
            assert!(!doc.particle_toolbar_state().ready);
            assert!(!doc.is_playing());
            assert_eq!(doc.preview.surface_count(), 0);
        };
        restore(&mut doc, &mut port, &mut ui);
        let mut missing = snapshot.clone();
        Arc::make_mut(&mut missing).textures.clear();
        port.preview = Some(Arc::new(ModelPreviewData::Effect(missing)));
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "粒子错误：特效贴图缺失");

        restore(&mut doc, &mut port, &mut ui);
        port.preview = None;
        port.preview_error = Some("无权读取贴图");
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "粒子错误：无权读取贴图");

        restore(&mut doc, &mut port, &mut ui);
        port.preview = None;
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "正在加载…");

        restore(&mut doc, &mut port, &mut ui);
        // An old resource receipt must not override a newer denial for its author.
        port.author_error = Some("无权读取特效");
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "粒子错误：无权读取特效");
        restore(&mut doc, &mut port, &mut ui);

        // The same asset id in a late receipt cannot authorize a new project revision.
        port.author.project_revision = ProjectRevision::new(4);
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "正在加载…");
        let mut current = snapshot;
        Arc::make_mut(&mut current).project_revision = port.author.project_revision;
        port.preview = Some(Arc::new(ModelPreviewData::Effect(current)));
        doc.sync(&mut ui, &mut port, asset, true);
        assert_eq!(doc.preview.surface_count(), 1);
        assert!(doc.error.is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a native GPU"]
    fn external_particle_preview_unregisters_retired_gpu_image() {
        let context = pollster::block_on(async {
            let instance = Arc::new(wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle(),
            ));
            let adapter = instance.request_adapter(&Default::default()).await.unwrap();
            eprintln!("Particle preview GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .unwrap();
            render::RenderContext::new(instance, device, queue, None, None)
        });
        let scope = context
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let mut renderer =
            render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
        let images = renderer.external_images_mut();
        let ui = DeclarativeUi::new_with_theme(
            "<DockPanel/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            Default::default(),
            eui::Theme::dark(),
            eui::font::FontAtlas::default(),
        )
        .unwrap();
        let (_, mut doc) = EffectDocument::new();
        doc.active = true;
        doc.preview
            .set_source(crate::effect_preview::tests::fixture())
            .unwrap();
        doc.preview
            .sample(cell_3d::runtime::TimeSample::from_ticks(137.5, 0).unwrap())
            .unwrap();
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(192.));
        crate::preview_resource_frame::settle(&context, images, |frame| {
            doc.preview.encode(frame, doc.image, bounds)?;
            Ok(frame.images.get(doc.image).is_some()
                && doc.gpu_frame_demand() == Default::default())
        });
        assert!(images.get(doc.image).is_some());
        doc.retire_particle_preview(Some("无权读取贴图".into()));
        crate::preview_resource_frame::settle(&context, images, |frame| {
            doc.encode(&ui, frame);
            assert!(frame.images.get(doc.image).is_none());
            Ok(true)
        });
        assert!(pollster::block_on(scope.pop()).is_none());
    }

    #[test]
    fn particle_viewport_fills_root_with_zero_overlay_tools() {
        let (root, doc) = EffectDocument::new();
        let tools_id = doc.tools;
        let mut scene = UiScene::from_boxed(root);
        let size = Vec2::new(800., 600.);
        scene.update(size, UiInput::default());

        let viewport_bounds = scene.with_widget(doc.viewport, Widget::bounds).unwrap();
        assert_eq!(viewport_bounds, Rect::from_min_max(Vec2::ZERO, size));
        let tool_regions = scene
            .with_widget(tools_id, |w| {
                w.as_any()
                    .downcast_ref::<eui_components::ViewportTools>()
                    .expect("root is ViewportTools")
                    .tool_region_bounds()
            })
            .unwrap();
        assert!(
            tool_regions.is_empty(),
            "particle mode must not show floating tools over viewport: {tool_regions:?}"
        );
    }

    #[test]
    fn sync_particle_preview_before_source_ready_does_not_poison_error() {
        let (_root, mut doc) = EffectDocument::new();
        doc.active = true;
        let version = EffectAuthorVersion {
            project: db::ProjectId::from_bytes([1; 16]).unwrap(),
            asset: AssetId::from_bytes([2; 16]).unwrap(),
            project_revision: cell_project::ProjectRevision::new(1),
            author_revision: 1,
        };
        let asset = EffectAsset {
            name: "Test".into(),
            profile: "teaching_v1".into(),
            tick_rate: cell_3d::effects::TICK_RATE,
            seed: 1,
            play_mode: cell_3d::effects::PlayMode::Periodic,
            duration_ticks: 240,
            resources: Vec::new(),
            anchors: Vec::new(),
            paths: Vec::new(),
            emitters: Vec::new(),
            surfaces: Vec::new(),
            volumes: Vec::new(),
            fire: None,
            metadata: None,
            attachment: None,
        };
        doc.sync_particle_preview(
            ParticleVisibilityFilter::default(),
            ParticleSelection::Global,
            Some((version, 1, &asset)),
            false,
        );
        assert!(doc.error.is_none());
        assert_eq!(doc.particle_status_summary(), "正在加载…");
    }
}
