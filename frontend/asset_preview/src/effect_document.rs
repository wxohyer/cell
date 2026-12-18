//! 特效文档只持有视口和播放状态。所有系统共用工作台的层级、属性与时间轴。
use crate::particle_editor::ParticleTransformTarget;
use crate::{
    effect_author_inspector::{EffectAuthorVersion, EffectViewLease},
    effect_preview::EffectPreview,
    model_data::ModelPreviewData,
    particle_editor::{ParticleSelection, ParticleVisibilityFilter},
    project_port::PreviewProjectPort,
};
use cell_3d::{
    effects::{EffectAsset, EffectTransform},
    projection::ResourceVersion,
    runtime::PlaybackGroup,
};
use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{DeclarativeUi, UiAction, Widget, WidgetId, WidgetRef};
use eui_components::{
    ImageViewport, ImageViewportAction, ViewportNavigationAction, ViewportTransformAxis,
};
use math::{Rect, Vec2, core::Affine3d};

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
    ToggleFloor,
    ToggleShadows,
    ToggleAxes,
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
    pub floor: bool,
    pub shadows: bool,
    pub axes: bool,
    pub white_background: bool,
    pub ready: bool,
}

/// 粒子和烟火向同一张视口图像合成，工具栏由外部工作台提供。
pub struct EffectDocument {
    pub viewport: WidgetId,
    image: ExternalImageId,
    thumbnail: ExternalImageId,
    thumbnail_source: std::sync::Weak<cell_3d::asset::DecodedTextureMip>,
    grid_enabled: bool,
    floor_enabled: bool,
    shadows_enabled: bool,
    axes_enabled: bool,
    preview: EffectPreview,
    // While the reopened tab awaits a new lease, its old frame cannot be sampled.
    suspended_preview: Option<Box<EffectPreview>>,
    clock: Option<PlaybackGroup>,
    clock_identity: Option<(db::ProjectId, AssetId)>,
    scrub_origin: Option<PlaybackGroup>,
    version: Option<ResourceVersion>,
    active: bool,
    error: Option<String>,
    particles: usize,
    feedback: bool,
    author_generation: u64,
    parked_particle: Option<Box<crate::particle_editor::inspector::ParticleTabState>>,
    particle_draft_dirty: bool,
    particle_transform_feedback: Option<String>,
    // Only the displayed pixels bridge a submitted transform. The old resource
    // snapshot is retired normally, so it cannot be sampled, picked or edited.
    transform_handoff: Option<EffectAuthorVersion>,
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

        let mut preview = EffectPreview::default();
        preview.guides = true;
        preview.floor = true;
        preview.shadows = false;
        preview.axes = true;

        (
            Box::new(viewport),
            Self {
                viewport: viewport_id,
                image,
                thumbnail: ExternalImageId::new(),
                thumbnail_source: Default::default(),
                grid_enabled: preview.ground,
                floor_enabled: preview.floor,
                shadows_enabled: preview.shadows,
                axes_enabled: preview.axes,
                preview,
                suspended_preview: None,
                clock: None,
                clock_identity: None,
                scrub_origin: None,
                version: None,
                active: false,
                error: None,
                particles: 0,
                feedback: false,
                author_generation: 0,
                parked_particle: None,
                particle_draft_dirty: false,
                particle_transform_feedback: None,
                transform_handoff: None,
            },
        )
    }

    pub fn is_particle_mode(&self) -> bool {
        self.active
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
        inspector.sync_model_animations(ui, self.preview.source.as_ref());
    }

    pub fn particle_author_lease(&self) -> EffectViewLease {
        EffectViewLease {
            owner: self.viewport,
            generation: self.author_generation,
        }
    }

    pub fn set_behavior_samples(
        &mut self,
        samples: Option<std::sync::Arc<[cell_3d::effects::EffectControls]>>,
    ) {
        if self.preview.set_behavior_samples(samples) {
            self.sample();
            self.feedback = true;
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

    /// 使用视口最近一次求值的相位确定交互枢轴。
    pub fn particle_transform_pose(
        &self,
        target: &ParticleTransformTarget,
        asset: &EffectAsset,
    ) -> Option<(EffectTransform, Affine3d)> {
        target.preview_pose(asset, self.preview.sampled_phase())
    }

    /// Object mode uses the scene viewport's local-axis translation handles.
    pub fn set_particle_gizmo(
        &mut self,
        _ui: &mut DeclarativeUi,
        pose: Option<(EffectTransform, Affine3d)>,
    ) {
        if self.preview.gizmo_pose != pose || self.preview.curve_gizmo.is_some() {
            self.preview.gizmo_pose = pose;
            self.preview.curve_gizmo = None;
            self.preview.drawn_gizmo = None;
            self.feedback = true;
        }
    }

    /// Keep the edit target in object space. The current render camera projects its handles.
    pub fn set_particle_curve_gizmo(
        &mut self,
        target: Option<(ParticleTransformTarget, Option<Vec2>)>,
    ) {
        if self.preview.curve_gizmo != target || self.preview.gizmo_pose.is_some() {
            self.preview.curve_gizmo = target;
            self.preview.gizmo_pose = None;
            self.preview.drawn_gizmo = None;
            self.feedback = true;
        }
    }

    /// Pick an editor-only reference in viewport-local logical pixels.
    pub fn pick_particle_model(&self, position: Vec2, size: Vec2) -> Option<usize> {
        if !self.active || !self.preview.is_ready() {
            return None;
        }
        self.preview.pick_reference(position, size)
    }

    /// A wire only claims clicks near its visible strokes, leaving models inside selectable.
    pub fn pick_particle_resource(&self, position: Vec2, size: Vec2) -> Option<ParticleSelection> {
        if !self.active || !self.preview.is_ready() {
            return None;
        }
        self.preview
            .pick_wire(position, size)
            .map(ParticleSelection::Collider)
            .or_else(|| {
                self.pick_particle_model(position, size)
                    .map(ParticleSelection::Resource)
            })
    }

    /// Picks the gizmo last encoded for the viewport's local logical coordinates.
    pub fn pick_particle_gizmo(&self, position: Vec2) -> Option<ViewportTransformAxis> {
        if !self.active || !self.preview.is_ready() {
            return None;
        }
        self.preview.drawn_gizmo.as_ref()?.pick_axis(position)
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

    pub fn begin_transform_handoff(&mut self, version: EffectAuthorVersion) {
        if self.active && self.preview.is_ready() && self.error.is_none() {
            self.transform_handoff = Some(version);
        }
    }

    pub fn cancel_transform_handoff(&mut self) {
        self.transform_handoff = None;
    }

    pub fn set_particle_transform_feedback(&mut self, message: String) {
        self.particle_transform_feedback = Some(message);
    }

    /// Wait for the first rendered field before handing playback to the audio clock.
    pub fn soundtrack_ready(&self) -> bool {
        !self.simulation_pending() && self.preview.fire.ready_for_audio()
    }

    pub fn simulation_pending(&self) -> bool {
        self.preview.fluid_pending()
            || self
                .clock
                .as_ref()
                .is_some_and(|clock| self.preview.fire.needs_present(clock))
    }

    pub fn set_soundtrack_cursor(&mut self, seconds: Option<f64>) {
        self.preview.soundtrack_cursor = seconds.filter(|t| t.is_finite() && *t >= 0.);
    }

    pub fn particle_phase(&self) -> f64 {
        let Some(c) = &self.clock else {
            return 0.;
        };
        let duration = c.duration_seconds();
        if duration <= 0. {
            return 0.;
        }
        (c.phase_seconds() / duration).clamp(0., 1.)
    }

    /// 按系统身份保留的本地诊断开关，不影响定义、命令或作者历史。
    pub fn fire_view_state(&self, index: usize) -> Option<(bool, bool, &'static str)> {
        self.preview.fire.fire_view_state(index)
    }

    pub fn fire_warmup_label(&self, index: usize) -> Option<&'static str> {
        self.preview.fire.warmup_label(index)
    }

    pub fn fire_diagnostics(&self, index: usize) -> Option<String> {
        self.preview.fire.diagnostics(index, self.clock.as_ref()?)
    }

    pub fn set_fire_debug(&mut self, index: usize, choice: usize) {
        self.preview.fire.set_debug(index, choice);
        self.feedback = true;
    }

    pub fn set_fire_warmup(&mut self, index: usize, choice: usize) {
        self.preview.suspend_presentation();
        self.preview.fire.set_warmup(index, choice);
        self.feedback = true;
    }

    pub fn set_effect_quality(&mut self, quality: cell_3d::display::QualityProfile) {
        if self.preview.fire.quality() != quality {
            self.preview.fire.set_quality(quality);
            self.feedback = true;
        }
    }

    pub fn toggle_fire_ignition(&mut self, index: usize) {
        if let Err(error) = self.preview.fire.toggle_fire_ignition(index) {
            self.error = Some(error);
        }
        self.feedback = true;
    }

    pub fn toggle_fire_bricks(&mut self, index: usize) {
        self.preview.fire.toggle_fire_bricks(index);
        self.feedback = true;
    }

    pub fn cycle_fire_debug(&mut self, index: usize) {
        self.preview.fire.cycle_fire_debug(index);
        self.feedback = true;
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
            ground: self.grid_enabled,
            floor: self.floor_enabled,
            shadows: self.shadows_enabled,
            axes: self.axes_enabled,
            white_background: self.preview.white_background,
            ready: self.preview.is_ready(),
        }
    }

    pub fn fluid_diagnostics(&self, index: usize) -> Option<String> {
        self.preview.fluid_diagnostics(index)
    }

    pub fn particle_status_summary(&self) -> String {
        if let Some(message) = &self.particle_transform_feedback {
            return message.clone();
        }
        if let Some(e) = &self.error {
            return format!("特效预览错误：{e}");
        }
        if !self.preview.is_ready() {
            return "正在加载…".into();
        }
        let (time, duration) = self
            .clock
            .as_ref()
            .map(|c| (c.phase_seconds(), c.duration_seconds()))
            .unwrap_or((0., 1.));
        let fire = if self
            .clock
            .as_ref()
            .is_some_and(|clock| self.preview.fire.needs_present(clock))
        {
            " · 烟火重算中".to_owned()
        } else {
            self.preview.fire.status()
        };
        let fluid = if let Some(warning) = self.preview.fluid_warning() {
            format!(" · {warning}")
        } else if self.preview.fluid_pending() {
            " · 浅水重算中".to_owned()
        } else {
            String::new()
        };
        format!(
            "帧 {} · {time:.2}/{duration:.2}s · {} 粒子{fire}{fluid}",
            (time * 60. + 1e-9).floor() as u64,
            self.particles
        )
    }

    pub fn apply_particle_command(
        &mut self,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        cmd: ParticleCommand,
    ) {
        self.scrub_origin = None;
        match cmd {
            ParticleCommand::TogglePlay => {
                self.preview.suspend_presentation();
                if let Some(c) = &mut self.clock {
                    if !c.playing && !c.looping && c.time_seconds() >= c.last_frame_seconds() {
                        c.reset();
                    }
                    c.playing = !c.playing;
                }
            }
            ParticleCommand::StopReset => {
                self.preview.suspend_presentation();
                self.preview.fire.restart_playback();
                if let Some(c) = &mut self.clock {
                    c.playing = false;
                    c.reset();
                }
            }
            ParticleCommand::StepPrevious => {
                self.preview.suspend_presentation();
                if let Some(c) = &mut self.clock {
                    c.step_frame(false);
                }
            }
            ParticleCommand::StepNext => {
                self.preview.suspend_presentation();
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
            ParticleCommand::ToggleGuides
            | ParticleCommand::ToggleGround
            | ParticleCommand::ToggleFloor
            | ParticleCommand::ToggleShadows
            | ParticleCommand::ToggleAxes => {
                let flag = match cmd {
                    ParticleCommand::ToggleGuides => &mut self.preview.guides,
                    ParticleCommand::ToggleGround => &mut self.grid_enabled,
                    ParticleCommand::ToggleFloor => &mut self.floor_enabled,
                    ParticleCommand::ToggleShadows => &mut self.shadows_enabled,
                    ParticleCommand::ToggleAxes => &mut self.axes_enabled,
                    _ => unreachable!(),
                };
                *flag = !*flag;
                self.preview.ground = self.preview.guides && self.grid_enabled;
                self.preview.floor = self.preview.guides && self.floor_enabled;
                self.preview.shadows = self.preview.guides && self.shadows_enabled;
                self.preview.axes = self.preview.guides && self.axes_enabled;
            }
            ParticleCommand::ToggleWhiteBackground => {
                self.preview.white_background = !self.preview.white_background;
            }
            ParticleCommand::FitView => {
                self.preview.fit_requested = true;
            }
            ParticleCommand::RetryPreview => {
                self.transform_handoff = None;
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

    pub fn begin_particle_scrub(&mut self) {
        self.scrub_origin = self.clock.clone();
        self.preview.suspend_presentation();
    }

    pub fn finish_particle_scrub(&mut self, cancel: bool) {
        if let Some(origin) = self.scrub_origin.take()
            && cancel
        {
            self.clock = Some(origin);
            self.preview.suspend_presentation();
            self.sample();
            self.feedback = true;
        }
    }

    pub fn seek_particle_phase(&mut self, phase: f64) {
        if !phase.is_finite() {
            return;
        }
        self.preview.suspend_presentation();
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
        }
        self.sample();
    }

    pub fn sync(
        &mut self,
        _ui: &mut DeclarativeUi,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        active: bool,
    ) {
        if self.active != active {
            self.transform_handoff = None;
            if !active {
                controller.request_effect_author(
                    None,
                    EffectViewLease {
                        owner: self.viewport,
                        generation: self.author_generation,
                    },
                );
                self.finish_particle_scrub(true);
                self.preview.fire.release_checkpoints();
                self.particle_draft_dirty = false;
                self.particle_transform_feedback = None;
                let _ = self.preview.set_spatial_draft(None);
                if self.preview.is_ready() && self.preview.builtin_author.is_none() {
                    self.preview.suspend_gpu_preparation();
                    let mut idle = EffectPreview::default();
                    idle.orbit = self.preview.orbit;
                    idle.fit_requested = self.preview.fit_requested;
                    idle.ground = self.preview.ground;
                    idle.floor = self.preview.floor;
                    idle.shadows = self.preview.shadows;
                    idle.axes = self.preview.axes;
                    idle.guides = self.preview.guides;
                    idle.white_background = self.preview.white_background;
                    idle.viewport_palette = self.preview.viewport_palette;
                    self.suspended_preview =
                        Some(Box::new(std::mem::replace(&mut self.preview, idle)));
                }
            }
            self.author_generation = self.author_generation.wrapping_add(1);
        }
        self.active = active;
        if !active {
            self.feedback = false;
            if let Some(c) = &mut self.clock {
                c.playing = false;
            }
            self.preview.suspend_presentation();
            return;
        }
        let lease = EffectViewLease {
            owner: self.viewport,
            generation: self.author_generation,
        };
        controller.request_effect_author(Some(asset), lease);

        let frame = controller.effect_author_frame(asset);
        if self.transform_handoff.is_some_and(|v| {
            v.asset != asset
                || frame.as_ref().is_some_and(|f| {
                    f.project != v.project
                        || f.asset != v.asset
                        || f.lease != lease
                        || f.error.is_some()
                        || f.unknown.is_some()
                })
        }) {
            self.transform_handoff = None;
        }
        if let Some(frame) = frame
            .as_ref()
            .filter(|frame| frame.lease == lease && frame.error.is_none())
            && let Some(author) = frame.author
            && author.asset == asset
            && author.project == frame.project
            && author.project_revision == frame.project_revision
        {
            let version = EffectAuthorVersion {
                project: author.project,
                asset,
                project_revision: author.project_revision,
                author_revision: author.document.revision,
            };
            if self.preview.builtin_author == Some(version) {
                return;
            }
        }
        let mut decode_error = None;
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
                match cell_3d::asset::AssetDocument::decode(&author.document.bytes) {
                    Ok(doc) => match doc.data {
                        cell_3d::asset::AssetData::Effect(effect) => Some((
                            EffectAuthorVersion {
                                project: author.project,
                                asset,
                                project_revision: author.project_revision,
                                author_revision: author.document.revision,
                            },
                            effect,
                        )),
                        _ => {
                            decode_error = Some("文档不是有效的特效资源".to_owned());
                            None
                        }
                    },
                    Err(err) => {
                        decode_error = Some(format!("解码特效文档失败：{err}"));
                        None
                    }
                }
            });
        // 分页作者文档可以直接预览内置贴图，包括尚未保存的新粒子文档。
        if let Some((version, effect)) = &author
            && EffectPreview::uses_builtin_resources(effect)
        {
            self.suspended_preview = None;
            self.sync_builtin_particle_author(*version, effect);
            if self.transform_handoff.is_some_and(|old| old != *version) {
                self.transform_handoff = None;
            }
            return;
        }
        if self.preview.builtin_author.is_some() {
            if author.is_none()
                && decode_error.is_none()
                && frame.as_ref().is_none_or(|frame| frame.error.is_none())
            {
                return;
            }
            self.preview.clear_resources();
        }
        let Some((version, effect)) = author else {
            self.retire_particle_preview(
                decode_error.or_else(|| frame.and_then(|frame| frame.error).map(str::to_owned)),
            );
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
                .is_some_and(|source| EffectPreview::same_resource_bindings(source, &effect))
        {
            if let Some(mut suspended) = self.suspended_preview.take()
                && suspended.has_source(snapshot)
            {
                suspended.viewport_palette = self.preview.viewport_palette;
                suspended.guides = self.preview.guides;
                suspended.ground = self.preview.ground;
                suspended.floor = self.preview.floor;
                suspended.shadows = self.preview.shadows;
                suspended.axes = self.preview.axes;
                suspended.white_background = self.preview.white_background;
                self.preview = *suspended;
            }
            let same_document = self.clock_identity == Some((version.project, asset));
            let preserve_camera = same_document && !self.preview.is_ready();
            let previous_fit = self.preview.fit_requested;
            match self.preview.set_source(snapshot.clone()) {
                Ok((duration, periodic)) => {
                    if preserve_camera {
                        self.preview.fit_requested = previous_fit;
                    }
                    self.sync_playback_clock(version.project, asset, duration, periodic);
                    self.version = Some(snapshot.root);
                    if self.transform_handoff.is_some_and(|old| old != version) {
                        self.transform_handoff = None;
                    }
                    self.error = None;
                    self.sample();
                }
                Err(error) => self.retire_particle_preview(Some(error)),
            }
        } else {
            self.retire_particle_preview(None);
        }
    }

    fn retire_particle_preview(&mut self, error: Option<String>) {
        if error.is_some() {
            self.transform_handoff = None;
            self.suspended_preview = None;
        }
        // Keep the clock and camera for a retry of this version, but never sample
        // a previous texture set while waiting for the current authorization.
        if self.preview.is_ready() {
            self.preview.clear_resources();
        }
        self.scrub_origin = None;
        self.particles = 0;
        self.error = error;
    }

    fn sync_playback_clock(
        &mut self,
        project: db::ProjectId,
        asset: AssetId,
        duration: f64,
        periodic: bool,
    ) {
        let same_document = self.clock_identity == Some((project, asset));
        self.clock_identity = Some((project, asset));
        if same_document
            && self
                .clock
                .as_ref()
                .is_some_and(|clock| clock.duration_seconds() == duration)
        {
            return;
        }
        self.scrub_origin = None;
        let old_clock = self.clock.take().filter(|_| same_document);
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

    fn sync_builtin_particle_author(&mut self, version: EffectAuthorVersion, effect: &EffectAsset) {
        let previous = self.preview.builtin_author;
        if previous == Some(version) {
            return;
        }
        if let Err(error) = self.preview.set_builtin_author(version, effect) {
            self.retire_particle_preview(Some(error));
            return;
        }
        self.version = None;
        let duration = f64::from(effect.duration_ticks) / f64::from(effect.tick_rate);
        let periodic = effect.play_mode == cell_3d::effects::PlayMode::Periodic;
        self.sync_playback_clock(version.project, version.asset, duration, periodic);
        self.sample();
    }

    fn sample(&mut self) {
        if !self.preview.is_ready() {
            return;
        }
        if let Some(clock) = &self.clock {
            let tick_rate = self
                .preview
                .asset()
                .map_or(120., |a| f64::from(a.tick_rate.max(1)));
            let sample = if clock.looping && self.preview.is_once() {
                cell_3d::runtime::TimeSample::from_ticks(
                    clock.phase_seconds() * tick_rate,
                    clock.sample().request_generation,
                )
                .unwrap()
            } else {
                clock.sample()
            };
            match self.preview.sample_at_phase(sample, clock.phase_seconds()) {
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

    pub fn tick(&mut self, _ui: &mut DeclarativeUi, dt: f32) {
        if self.preview.has_simulation() || !self.is_playing() {
            return;
        }
        if let Some(c) = &mut self.clock
            && let Err(e) = c.advance(
                self.preview
                    .soundtrack_delta(c)
                    .unwrap_or(f64::from(dt.max(0.))),
            )
        {
            c.playing = false;
            self.error = Some(e.to_string());
        }
        self.sample();
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        _controller: &mut impl PreviewProjectPort,
        _asset: AssetId,
        action: &UiAction,
    ) -> Result<bool, String> {
        if !self.active {
            return Ok(false);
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
            return result.map(|()| true).map_err(|error| error.to_string());
        }

        Ok(false)
    }

    pub fn texture_preview_image(&self) -> Option<ExternalImageId> {
        self.preview.selected_texture().map(|_| self.thumbnail)
    }

    fn encode_texture_preview(
        &mut self,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<(), String> {
        use std::sync::Arc;
        const EDGE: u32 = 192;
        let Some(mip) = self.preview.selected_texture() else {
            frame.images.unregister(self.thumbnail);
            self.thumbnail_source = Default::default();
            return Ok(());
        };
        if self.thumbnail_source.as_ptr() == Arc::as_ptr(mip)
            && frame.images.get(self.thumbnail).is_some()
        {
            return Ok(());
        }
        frame.images.unregister(self.thumbnail);
        if !crate::preview_resource_frame::reserve_draw(frame, u64::from(EDGE * EDGE * 4))? {
            self.feedback = true;
            return Ok(());
        }
        let pixels = crate::model_document::texture_map_thumbnail::<EDGE>(
            std::slice::from_ref(mip),
            cell_3d::asset::TextureChannels::Rgba,
        )
        .ok_or("无法预览此贴图格式")?;
        crate::model_controls::upload_map(frame, self.thumbnail, pixels)?;
        self.thumbnail_source = Arc::downgrade(mip);
        Ok(())
    }

    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        if !self.preview.is_ready() {
            if self.transform_handoff.is_none() || self.error.is_some() {
                frame.images.unregister(self.image);
            }
            frame.images.unregister(self.thumbnail);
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
        if let Err(error) = self.encode_texture_preview(frame) {
            self.error = Some(error);
        }
        self.preview.viewport_palette = scene_view::viewport_palette(&ui.theme());
        if let Err(e) = self.preview.encode(frame, self.image, bounds) {
            self.error = Some(e);
            self.feedback = true;
            self.preview.suspend_presentation();
            if let Some(c) = &mut self.clock {
                c.playing = false;
            }
        }
    }

    pub fn gpu_frame_presented(&mut self, foreground: bool) {
        if self.active
            && let Some(clock) = &mut self.clock
        {
            match self.preview.presented(foreground, clock) {
                Ok(true) => {
                    self.sample();
                    self.feedback = true;
                }
                Ok(false) => {}
                Err(error) => {
                    clock.playing = false;
                    self.preview.suspend_presentation();
                    self.error = Some(error);
                    self.feedback = true;
                }
            }
        }
    }

    pub fn suspend_fire_presentation(&mut self) {
        self.preview.suspend_presentation();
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

    pub fn has_unconfirmed_author_draft(&self) -> bool {
        self.active && (self.particle_draft_dirty || self.particle_transform_feedback.is_some())
    }

    pub fn image(&self) -> ExternalImageId {
        self.image
    }

    pub fn is_playing(&self) -> bool {
        self.active
            && self.preview.is_ready()
            && self.clock.as_ref().is_some_and(|clock| clock.playing)
    }

    pub fn live_fire_playing(&self) -> bool {
        self.is_playing() && self.preview.has_simulation()
    }

    pub fn feedback_pending(&self) -> bool {
        self.feedback || (self.active && self.error.is_none() && self.simulation_pending())
    }

    pub fn flush_feedback(&mut self, _ui: &mut DeclarativeUi) {
        self.feedback = false;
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
                unknown: None,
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

    fn unsaved_effect(definition: Vec<u8>) -> (PagedParticlePort, DeclarativeUi) {
        let asset = AssetId::from_bytes([2; 16]).unwrap();
        let port = PagedParticlePort {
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
        let ui = DeclarativeUi::new_with_theme(
            "<DockPanel/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            Default::default(),
            eui::Theme::dark(),
            eui::font::FontAtlas::default(),
        )
        .unwrap();
        (port, ui)
    }

    #[test]
    fn fire_warmup_and_scrub_cancel_only_change_view_state() {
        let definition = cell_3d::asset::AssetDocument::new(cell_3d::asset::AssetData::Effect(
            crate::effect_preview::tests::mixed_effect(),
        ))
        .encode()
        .unwrap();
        let (mut port, mut ui) = unsaved_effect(definition);
        let (_, mut doc) = EffectDocument::new();
        let asset = port.author.asset;
        doc.sync(&mut ui, &mut port, asset, true);
        let before = doc.particle_preview_asset().unwrap().clone();
        let clock = doc.clock.as_ref().unwrap().sample();
        doc.set_fire_warmup(1, 1);
        doc.set_effect_quality(cell_3d::display::QualityProfile::Low);
        assert_eq!(doc.fire_warmup_label(1), Some("预热 0.5s"));
        assert_eq!(doc.fire_warmup_label(2), Some("预热关"));
        assert!(
            doc.fire_diagnostics(1)
                .unwrap()
                .contains("低档 · 预热 0/30")
        );
        assert_eq!(doc.clock.as_ref().unwrap().sample(), clock);
        doc.begin_particle_scrub();
        doc.seek_particle_phase(0.25);
        doc.seek_particle_phase(0.6);
        assert!(!doc.is_playing());
        doc.finish_particle_scrub(true);
        assert!(doc.is_playing());
        assert_eq!(doc.clock.as_ref().unwrap().sample(), clock);
        doc.begin_particle_scrub();
        doc.seek_particle_phase(0.25);
        doc.finish_particle_scrub(false);
        assert_eq!(doc.particle_phase(), 0.25);
        assert!(!doc.is_playing());
        assert_eq!(doc.particle_preview_asset(), Some(&before));
        assert!(!doc.has_unconfirmed_author_draft());
    }

    #[test]
    fn fluid_document_requires_presentation_and_cancel_restores_playhead() {
        let (mut port, mut ui) = unsaved_effect(
            include_bytes!("../../../three_d/src/effects/fixtures/shallow-water.fx").to_vec(),
        );
        let asset = port.author.asset;
        let (_, mut doc) = EffectDocument::new();
        doc.sync(&mut ui, &mut port, asset, true);
        let before = doc.particle_preview_asset().unwrap().clone();
        assert!(doc.live_fire_playing());
        doc.tick(&mut ui, 0.5);
        doc.gpu_frame_presented(true);
        assert_eq!(doc.particle_phase(), 0.);
        doc.begin_particle_scrub();
        doc.seek_particle_phase(0.5);
        assert_eq!(doc.particle_phase(), 0.5);
        doc.finish_particle_scrub(true);
        assert_eq!(doc.particle_phase(), 0.);
        assert!(doc.live_fire_playing());
        assert_eq!(doc.particle_preview_asset(), Some(&before));
        assert!(!doc.has_unconfirmed_author_draft());
    }

    #[test]
    fn overlay_master_preserves_grid_and_floor_choices() {
        let definition = cell_3d::asset::AssetDocument::new(cell_3d::asset::AssetData::Effect(
            crate::effect_preview::tests::mixed_effect(),
        ))
        .encode()
        .unwrap();
        let (mut port, mut ui) = unsaved_effect(definition);
        let asset = port.author.asset;
        let (_, mut doc) = EffectDocument::new();
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.preview.ground && doc.preview.floor && !doc.preview.shadows);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::ToggleFloor);
        assert!(doc.preview.ground && !doc.preview.floor && !doc.preview.shadows);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::ToggleFloor);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::ToggleShadows);
        assert!(doc.preview.ground && doc.preview.floor && doc.preview.shadows);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::ToggleGuides);
        assert!(!doc.preview.ground && !doc.preview.floor && !doc.preview.shadows);
        assert!(doc.particle_toolbar_state().floor);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::ToggleGround);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::ToggleGuides);
        assert!(!doc.preview.ground && doc.preview.floor && doc.preview.shadows);
    }

    #[test]
    fn mixed_document_has_one_clock_for_toolbar_seek_step_and_reset() {
        let definition = cell_3d::asset::AssetDocument::new(cell_3d::asset::AssetData::Effect(
            crate::effect_preview::tests::mixed_effect(),
        ))
        .encode()
        .unwrap();
        let (mut port, mut ui) = unsaved_effect(definition);
        let asset = port.author.asset;
        let (_, mut doc) = EffectDocument::new();
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.is_particle_mode() && doc.live_fire_playing());
        assert!(doc.particles > 0);
        // 无真实呈现回执时，宿主 tick 不应提前推进粒子或烟火。
        doc.tick(&mut ui, 0.5);
        doc.gpu_frame_presented(true);
        assert_eq!(doc.particle_phase(), 0.);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::TogglePlay);
        assert!(!doc.is_playing() && !doc.live_fire_playing());
        doc.apply_particle_command(&mut port, asset, ParticleCommand::StepNext);
        assert!(doc.feedback_pending());
        assert_eq!(doc.clock.as_ref().unwrap().sample().ticks(), 2.);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::StepPrevious);
        assert_eq!(doc.particle_phase(), 0.);
        doc.seek_particle_phase(0.5);
        assert_eq!(doc.particle_phase(), 0.5);
        assert!(doc.particle_status_summary().contains("烟火重算中"));
        assert!(doc.feedback_pending());
        doc.apply_particle_command(&mut port, asset, ParticleCommand::StopReset);
        assert_eq!(doc.particle_phase(), 0.);
        assert!(!doc.feedback_pending());
        assert!(!doc.particle_toolbar_state().playing);
        let before = doc.particle_preview_asset().unwrap().clone();
        doc.toggle_fire_ignition(1);
        doc.toggle_fire_bricks(1);
        doc.cycle_fire_debug(1);
        assert!(doc.feedback_pending());
        assert_eq!(doc.fire_view_state(1), Some((false, true, "寿命")));
        assert_eq!(doc.fire_view_state(2), Some((true, false, "正常")));
        assert_eq!(doc.particle_preview_asset(), Some(&before));
        assert!(!doc.has_unconfirmed_author_draft());
        assert_eq!(doc.particle_phase(), 0.);
        doc.apply_particle_command(&mut port, asset, ParticleCommand::TogglePlay);
        assert!(doc.live_fire_playing());
        doc.sync(&mut ui, &mut port, asset, false);
        assert!(!doc.is_playing());
    }

    #[test]
    fn paged_particle_author_starts_playback_without_a_saved_resource_snapshot() {
        let asset = AssetId::from_bytes([2; 16]).unwrap();
        let definition = scene_editor::EffectAdapter::new()
            .create_document(asset)
            .unwrap();
        let (mut port, mut ui) = unsaved_effect(definition);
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
        unavailable(&doc, "特效预览错误：特效贴图缺失");

        restore(&mut doc, &mut port, &mut ui);
        port.preview = None;
        port.preview_error = Some("无权读取贴图");
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "特效预览错误：无权读取贴图");

        restore(&mut doc, &mut port, &mut ui);
        port.preview = None;
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "正在加载…");

        restore(&mut doc, &mut port, &mut ui);
        // An old resource receipt must not override a newer denial for its author.
        port.author_error = Some("无权读取特效");
        doc.sync(&mut ui, &mut port, asset, true);
        unavailable(&doc, "特效预览错误：无权读取特效");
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
        doc.active = true;
        let snapshot = crate::effect_preview::tests::reference_fixture();
        let version = EffectAuthorVersion {
            project: snapshot.project,
            asset: snapshot.root.asset,
            project_revision: snapshot.project_revision,
            author_revision: 1,
        };
        doc.preview.set_source(snapshot).unwrap();
        doc.preview
            .sample(cell_3d::runtime::TimeSample::from_ticks(137.5, 0).unwrap())
            .unwrap();
        doc.preview
            .set_visibility_and_selection(Default::default(), ParticleSelection::Resource(0));
        doc.set_particle_gizmo(
            &mut ui,
            Some((EffectTransform::default(), Affine3d::IDENTITY)),
        );
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(192.));
        crate::preview_resource_frame::settle(&context, images, |frame| {
            doc.encode_texture_preview(frame)?;
            doc.preview.encode(frame, doc.image, bounds)?;
            Ok(frame.images.get(doc.image).is_some()
                && doc.gpu_frame_demand() == Default::default())
        });
        assert!(images.get(doc.image).is_some());
        assert!(images.get(doc.thumbnail).is_some());
        assert!(doc.preview.drawn_gizmo.is_some());
        assert!((0..192).any(|y| (0..192).any(|x| {
            doc.pick_particle_gizmo(Vec2::new(x as f32, y as f32))
                .is_some()
        })));
        doc.set_particle_gizmo(&mut ui, None);
        assert!(doc.preview.drawn_gizmo.is_none());
        doc.begin_transform_handoff(version);
        doc.retire_particle_preview(None);
        assert!(!doc.preview.is_ready());
        crate::preview_resource_frame::settle(&context, images, |frame| {
            doc.encode(&ui, frame);
            assert!(
                frame.images.get(doc.image).is_some(),
                "pending move must preserve the last frame"
            );
            assert!(frame.images.get(doc.thumbnail).is_none());
            Ok(true)
        });
        doc.retire_particle_preview(Some("无权读取贴图".into()));
        crate::preview_resource_frame::settle(&context, images, |frame| {
            doc.encode(&ui, frame);
            assert!(frame.images.get(doc.image).is_none());
            assert!(frame.images.get(doc.thumbnail).is_none());
            Ok(true)
        });
        assert!(pollster::block_on(scope.pop()).is_none());
    }

    #[test]
    fn particle_viewport_fills_root_with_zero_overlay_tools() {
        let (root, doc) = EffectDocument::new();
        assert_eq!(root.id(), doc.viewport);
        let mut scene = UiScene::from_boxed(root);
        let size = Vec2::new(800., 600.);
        scene.update(size, UiInput::default());

        let viewport_bounds = scene.with_widget(doc.viewport, Widget::bounds).unwrap();
        assert_eq!(viewport_bounds, Rect::from_min_max(Vec2::ZERO, size));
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
            force_fields: Vec::new(),
            colliders: Vec::new(),
            collider_bindings: Vec::new(),
            name: "Test".into(),
            profile: "teaching_v1".into(),
            tick_rate: cell_3d::effects::TICK_RATE,
            seed: 1,
            play_mode: cell_3d::effects::PlayMode::Periodic,
            duration_ticks: 240,
            resources: Vec::new(),
            anchors: Vec::new(),
            paths: Vec::new(),
            wind: Default::default(),
            preview_audio: None,
            audio_volume: 1.0,
            audio_looping: false,
            sounds: Vec::new(),
            systems: Vec::new(),
            surfaces: Vec::new(),
            volumes: Vec::new(),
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

    #[test]
    fn same_document_author_switches_through_both_preview_sources_and_preserves_clock() {
        use cell_3d::asset::{AssetData, AssetDocument};
        use cell_3d::effects::ops::ParticlePreset;
        let external = crate::effect_preview::tests::fixture();
        let asset = external.root.asset;
        let mut builtin = ParticlePreset::Fountain.build("Effect transition");
        builtin.duration_ticks = external.effects[&external.root].duration_ticks;
        let encode = |effect: &EffectAsset| {
            AssetDocument::new(AssetData::Effect(effect.clone()))
                .encode()
                .unwrap()
        };
        let (mut port, mut ui) = unsaved_effect(encode(&builtin));
        let (_, mut doc) = EffectDocument::new();
        port.author.asset = asset;
        port.author.project = external.project;
        port.author.project_revision = ProjectRevision::new(2);
        port.preview_error = None;
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.preview.builtin_author.is_some());
        doc.seek_particle_phase(0.25);
        let clock = doc.clock.as_mut().unwrap();
        clock.speed = 0.5;
        clock.looping = false;
        let expected_seconds = clock.phase_seconds();

        // The author changes first; the external snapshot may arrive a frame later.
        port.author.saved_revision = Some(external.root.revision);
        port.author.project_revision = external.project_revision;
        port.author.document.revision += 1;
        port.author.document.bytes = Arc::new(encode(&external.effects[&external.root])).into();
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(!doc.particle_toolbar_state().ready);
        port.preview = Some(Arc::new(ModelPreviewData::Effect(external.clone())));
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.preview.has_source(&external));
        let assert_clock = |doc: &EffectDocument| {
            let clock = doc.clock.as_ref().unwrap();
            assert!(!clock.playing);
            assert!(!clock.looping);
            assert_eq!(clock.speed, 0.5);
            assert_eq!(clock.phase_seconds(), expected_seconds);
        };
        assert_clock(&doc);

        // Deleting the final external slot, then undoing it, must not restart.
        port.author.project_revision = ProjectRevision::new(4);
        port.author.document.revision += 1;
        port.author.document.bytes = Arc::new(encode(&builtin)).into();
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.preview.builtin_author.is_some());
        assert_clock(&doc);
        port.author.project_revision = ProjectRevision::new(5);
        port.author.document.revision += 1;
        port.author.document.bytes = Arc::new(encode(&external.effects[&external.root])).into();
        let mut restored = external.clone();
        Arc::make_mut(&mut restored).project_revision = port.author.project_revision;
        port.preview = Some(Arc::new(ModelPreviewData::Effect(restored.clone())));
        doc.sync(&mut ui, &mut port, asset, true);
        assert!(doc.preview.has_source(&restored));
        assert_clock(&doc);
    }

    #[test]
    fn switching_between_builtin_and_external_resources_preserves_clock_state() {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let mut ids = SystemIdGenerator;
        let project = ids.generate();
        let asset_a = ids.generate();
        let asset_b = ids.generate();
        let (_, mut doc) = EffectDocument::new();

        // 1. 初始内置预览：4 秒周期，暂停并定位到第 2 秒（phase = 0.5），调整倍速与循环。
        doc.sync_playback_clock(project, asset_a, 4.0, true);
        let clock = doc.clock.as_mut().unwrap();
        clock.playing = false;
        clock.looping = false;
        clock.speed = 0.5;
        clock.seek(2.0).unwrap();

        // 2. 同一资产切到外部资源快照（如拖入外部模型），应保留暂停、位置、倍速与循环设置。
        doc.sync_playback_clock(project, asset_a, 4.0, true);
        let clock = doc.clock.as_ref().unwrap();
        assert!(!clock.playing);
        assert!(!clock.looping);
        assert!((clock.speed - 0.5).abs() < 1e-6);
        assert!((clock.phase_seconds() - 2.0).abs() < 1e-6);

        // 3. 同一资产修改时长（如 4s -> 6s）仍应保留暂停状态与原相位。
        doc.sync_playback_clock(project, asset_a, 6.0, true);
        let clock = doc.clock.as_ref().unwrap();
        assert!(!clock.playing);
        assert!((clock.duration_seconds() - 6.0).abs() < 1e-6);
        assert!((clock.phase_seconds() - 2.0).abs() < 1e-6);

        // 4. 切换到不同资产时应重置为新文档的默认播放状态。
        doc.sync_playback_clock(project, asset_b, 3.0, true);
        let clock = doc.clock.as_ref().unwrap();
        assert!(clock.playing);
        assert!(clock.looping);
        assert!((clock.phase_seconds() - 0.0).abs() < 1e-6);
    }
}
