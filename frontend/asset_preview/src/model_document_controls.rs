//! View-only controls for one open model document. Material and clip descriptions
//! come from the same authorized resource snapshot used to render the viewport.
use super::*;
use crate::model_controls::{
    AUTO_TRACE_BACKGROUND, ControlMaterialMap, ControlTextureBinding, MATERIAL_MAP_COUNT,
    ModelControlAction, ModelControlDetails, TraceField,
};
use crate::model_lighting::{
    DEFAULT_SKY_TIME_HOURS, SKY_PRESET, SKY_TIME_MAX_HOURS, SKY_TIME_MIN_HOURS, SkyField,
    is_builtin_panorama, sky_time_to_elevation_and_rotation_deg,
};
use crate::model_preview::ModelPreviewShading;
use cell_3d::asset::{
    AssetRef, DecodedTextureMip, MaterialAsset, MaterialModel, PixelFormat, TextureChannels,
    TextureUsage,
};
use scene_editor::AssetResourceSnapshot;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DisplayMode {
    Wire,
    Clay,
    Material,
    Trace,
}

impl DisplayMode {
    pub(super) const ALL: [Self; 4] = [Self::Wire, Self::Clay, Self::Material, Self::Trace];
    pub(super) fn available(self, data: Option<&ModelPreviewData>) -> bool {
        match self {
            Self::Material => true,
            Self::Wire | Self::Clay => matches!(data, Some(ModelPreviewData::Mesh { .. })),
            Self::Trace => {
                cfg!(feature = "pathtrace") && matches!(data, Some(ModelPreviewData::Mesh { .. }))
            }
        }
    }

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Wire => "wire",
            Self::Clay => "clay",
            Self::Material => "material",
            Self::Trace => "trace",
        }
    }
    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::Wire => "cell/editor/view-wire",
            Self::Clay => "cell/editor/view-clay",
            Self::Material => "cell/editor/view-material",
            Self::Trace => "cell/editor/view-trace",
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Wire => "线框",
            Self::Clay => "白膜",
            Self::Material => "材质",
            Self::Trace => "光追",
        }
    }

    pub(super) fn segment(self, enabled: bool) -> eui::SegmentItem {
        eui::SegmentItem::new(self.label())
            .with_enabled(enabled)
            .with_icon_ref(eui::IconRef::from_static(self.icon()))
            .with_selection_value(UiActionValue::Text(self.key().into()))
    }
}

impl ModelDocument {
    pub fn control_state(&self) -> &ModelControlState {
        &self.controls
    }

    pub fn is_trace_mode_action(&self, action: &UiAction) -> bool {
        action.source == self.mode_switch
            && action.kind == UiActionKind::SelectionChanged
            && matches!(&action.value, UiActionValue::Text(key) if key == DisplayMode::Trace.key())
    }

    pub fn viewport_mode(&self) -> &'static str {
        self.mode.key()
    }

    pub fn available_viewport_modes(&self) -> Vec<&'static str> {
        DisplayMode::ALL
            .into_iter()
            .filter(|mode| self.mode_available(*mode))
            .map(DisplayMode::key)
            .collect()
    }

    pub fn trace_preference_enabled(&self) -> bool {
        #[cfg(feature = "pathtrace")]
        {
            self.trace.preference_enabled
        }
        #[cfg(not(feature = "pathtrace"))]
        {
            false
        }
    }

    pub fn has_loaded_mesh(&self) -> bool {
        matches!(self.data.as_deref(), Some(ModelPreviewData::Mesh { .. }))
    }

    pub fn lighting_values(&self) -> (f32, f32, f32) {
        (
            self.exposure,
            self.environment_rotation.to_degrees(),
            self.environment_intensity,
        )
    }

    pub fn camera_summary(&self) -> [f32; 5] {
        self.camera_values().map(|v| v as f32)
    }

    pub fn trace_status_snapshot(
        &self,
    ) -> (bool, bool, bool, (u32, u32), Option<[u32; 2]>, String) {
        let mut progress = (0, self.controls.trace_samples());
        let mut size = None;
        let mut paused = false;
        let mut cancelled = false;
        let active = self.mode == DisplayMode::Trace;
        let status = if active {
            #[cfg(feature = "pathtrace")]
            {
                let feedback = self.trace_feedback();
                progress = feedback.progress;
                size = feedback.size;
                paused = self.trace.view.paused;
                cancelled = self.trace.view.cancelled;
                feedback.status
            }
            #[cfg(not(feature = "pathtrace"))]
            {
                "当前构建未包含光追".into()
            }
        } else if self.mode_available(DisplayMode::Trace) {
            "在视口选择“光追”开始采样".into()
        } else if DisplayMode::Trace.available(self.data.as_deref()) {
            "在系统设置中开启“模型预览光追”".into()
        } else if !cfg!(feature = "pathtrace") {
            "当前构建未包含光追".into()
        } else if self.data.is_none() {
            "等待模型加载".into()
        } else {
            "当前资源不支持网格光追".into()
        };
        (active, paused, cancelled, progress, size, status)
    }

    /// Switch viewport display mode (`wire` / `clay` / `material` / `trace`) using the exact
    /// same path as clicking the viewport segmented control.
    pub fn set_viewport_mode_by_key(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        key: &str,
    ) -> Result<(), String> {
        let Some(mode) = DisplayMode::ALL.into_iter().find(|mode| mode.key() == key) else {
            return Err(format!("未知的模型视口模式: {key}"));
        };
        if !self.mode_available(mode) {
            return Err(if mode == DisplayMode::Trace {
                if !cfg!(feature = "pathtrace") {
                    "当前构建未启用 pathtrace 特性".into()
                } else if !self.trace_preference_enabled() {
                    "请先开启“模型预览光追”偏好设置".into()
                } else {
                    "当前模型尚未加载完成或不支持网格光追".into()
                }
            } else {
                format!("当前模型不支持切换到 {key} 模式")
            });
        }
        #[cfg(feature = "pathtrace")]
        self.trace.select_mode_explicitly();
        if mode == DisplayMode::Trace {
            #[cfg(feature = "pathtrace")]
            if self.mode != DisplayMode::Trace {
                self.trace.view.paused = false;
                self.trace.view.cancelled = false;
            }
            self.controls.tab = ControlTab::Ray;
            self.playback.pause();
        }
        self.set_display_mode(ui, mode);
        #[cfg(feature = "pathtrace")]
        self.sync_model_trace(ui, controller, asset);
        #[cfg(not(feature = "pathtrace"))]
        let _ = (controller, asset);
        Ok(())
    }

    pub fn sky_pending(&self) -> bool {
        self.controls.light == SKY_PRESET
            && self.builtin_environment.as_ref().is_none_or(|e| {
                e.sky_settings != Some(self.controls.sky)
                    || e.width() != self.controls.env_resolution.sky_width()
            })
    }

    pub(super) fn active_light_environment(
        &self,
    ) -> Option<&Arc<crate::model_lighting::ModelEnvironment>> {
        match self.controls.light {
            index if is_builtin_panorama(index) => self.builtin_environment.as_ref(),
            6 => self.custom_environment.as_ref(),
            _ => None,
        }
    }

    /// Install an already prepared panorama on the model tab owning the request.
    pub fn apply_light_environment(
        &mut self,
        ui: &mut DeclarativeUi,
        port: &mut impl PreviewProjectPort,
        asset: AssetId,
        index: usize,
        name: Option<String>,
        environment: Arc<crate::model_lighting::ModelEnvironment>,
    ) {
        if index == SKY_PRESET
            && (environment.sky_settings != Some(self.controls.sky)
                || environment.width() != self.controls.env_resolution.sky_width())
        {
            return;
        }
        match (index, name) {
            (index, None) if is_builtin_panorama(index) => {
                self.builtin_environment = Some(environment)
            }
            (6, Some(name)) => {
                self.controls.hdr_name = Some(name);
                self.custom_environment = Some(environment);
            }
            _ => return,
        }
        self.select_light(ui, port, asset, index);
    }

    fn select_light(
        &mut self,
        ui: &mut DeclarativeUi,
        _port: &mut impl PreviewProjectPort,
        _asset: AssetId,
        index: usize,
    ) {
        self.controls.apply(&ModelControlAction::Light(index));
        if !is_builtin_panorama(index) {
            self.builtin_environment = None;
        }
        self.render_error = None;
        self.sync_viewport_background(ui);
        self.apply_settings();
        #[cfg(feature = "pathtrace")]
        if self.trace.view.enabled {
            self.sync_model_trace(ui, _port, _asset);
        }
    }

    fn sync_viewport_background(&self, ui: &mut DeclarativeUi) {
        let studio = crate::model_lighting::studio_profile(self.controls.light).is_some();
        let effective = self.controls.backdrop.effective_mode(studio);
        let auto_bg = self.mode != DisplayMode::Trace
            || self.controls.trace_choice(TraceField::Background) == AUTO_TRACE_BACKGROUND;
        let transparent = effective == crate::model_controls::BackdropMode::Transparent && auto_bg;
        let themed = !transparent && auto_bg;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.viewport, |widget| {
                let viewport = widget.as_any_mut().downcast_mut::<ImageViewport>().unwrap();
                viewport.set_checkerboard(transparent);
                viewport.set_theme_background(themed.then_some(studio_background));
            });
    }

    pub(super) fn set_display_mode(&mut self, ui: &mut DeclarativeUi, mode: DisplayMode) {
        if self.mode != mode {
            self.render_error = None;
        }
        self.mode = mode;
        self.sync_viewport_background(ui);
        let shading = match mode {
            DisplayMode::Wire => ModelPreviewShading::Wireframe,
            DisplayMode::Clay => ModelPreviewShading::Clay,
            DisplayMode::Material | DisplayMode::Trace => ModelPreviewShading::Material,
        };
        self.preview.set_shading(shading);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.mode_switch, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::SegmentedControl>()
                    .unwrap()
                    .set_selected_index(mode as usize)
            });
    }

    pub(super) fn update_mode_availability(&mut self, ui: &mut DeclarativeUi) {
        if !self.mode_available(self.mode) {
            self.set_display_mode(ui, DisplayMode::Material);
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.mode_switch, |w| {
                let group = w
                    .as_any_mut()
                    .downcast_mut::<eui::SegmentedControl>()
                    .unwrap();
                let trace_index = DisplayMode::Trace as usize;
                match (
                    self.trace_preference_enabled(),
                    group.segments().get(trace_index),
                ) {
                    (true, None) => group.push_segment(
                        DisplayMode::Trace.segment(self.mode_available(DisplayMode::Trace)),
                    ),
                    (false, Some(item)) => group.remove_segment(item.id),
                    _ => {}
                }
                for (index, mode) in DisplayMode::ALL.into_iter().enumerate() {
                    if let Some(item) = group.segments().get(index) {
                        group.set_segment_enabled(item.id, self.mode_available(mode));
                    }
                }
            });
    }

    pub(super) fn mode_available(&self, mode: DisplayMode) -> bool {
        #[cfg(feature = "pathtrace")]
        if mode == DisplayMode::Trace && !self.trace.preference_enabled {
            return false;
        }
        mode.available(self.data.as_deref())
    }

    pub fn control_details(&self) -> ModelControlDetails {
        let mut details = ModelControlDetails {
            playing: self.playback.playing,
            trace_preview: self.mode == DisplayMode::Trace,
            ..Default::default()
        };
        match self.controls.tab {
            ControlTab::Material => {
                let (selection, materials) = self
                    .selected_materials
                    .get_or_init(|| self.material_details());
                details.selection.clone_from(selection);
                details.materials.clone_from(materials);
            }
            ControlTab::Animation => {
                if let Some(ModelPreviewData::Mesh { animations, .. }) = self.data.as_deref() {
                    details.active_clip = animations
                        .iter()
                        .position(|a| Some(a.version) == self.selected_clip);
                    details.clips = animations
                        .iter()
                        .map(|a| (a.clip.clip.name.clone(), a.clip.clip.duration))
                        .collect();
                    details.clip_time = self.playback.time;
                }

                details.looping = self.playback.loop_mode == LoopMode::Loop;
                details.speed = self.playback.speed as f32;
            }
            ControlTab::Camera => {
                details.camera = self.camera_values().map(|v| v as f32);
                details.camera_range = self.camera_range;
                for (range, value) in details.camera_range.iter_mut().zip(&details.camera[3..]) {
                    range.0 = range.0.min(*value);
                    range.1 = range.1.max(*value);
                }
                details.exposure = self.exposure;
                if let Some(model) = self.hierarchy_model() {
                    details.thumbnail_view = model.thumbnail_view;
                }
            }
            ControlTab::Light => {
                details.exposure = self.exposure;
                details.rotation = self.environment_rotation.to_degrees();
                details.intensity = self.environment_intensity;
                details.backdrop_scale = self.preview.backdrop_anchor().scale;
            }
            ControlTab::Ray => {
                let (_, paused, cancelled, progress, size, status) = self.trace_status_snapshot();
                details.trace_progress = progress;
                details.trace_size = size;
                details.trace_paused = paused;
                details.trace_cancelled = cancelled;
                details.trace_status = status;
            }
            ControlTab::Stage => {}
        }
        details
    }

    fn material_details(&self) -> (String, Vec<ControlMaterial>) {
        let Some(ModelPreviewData::Mesh { snapshot, .. }) = self.data.as_deref() else {
            return Default::default();
        };
        let Some(model) = self.hierarchy_model() else {
            return Default::default();
        };
        let Some(node) = self
            .hierarchy
            .selected
            .as_ref()
            .and_then(|id| model.nodes.iter().find(|n| &n.id == id))
        else {
            return Default::default();
        };
        let name = node.name.clone();
        let Some(mesh) = node
            .mesh
            .as_ref()
            .and_then(|id| model.meshes.iter().find(|m| &m.id == id))
        else {
            return (name, Vec::new());
        };
        let slots: BTreeMap<_, _> = model
            .material_slots
            .iter()
            .map(|s| (&s.id, s.material))
            .collect();
        let mut materials = Vec::new();
        let mut seen = BTreeSet::new();
        let mut previews = BTreeMap::new();
        for primitive in &mesh.primitives {
            let slot = primitive.material_slot.as_ref();
            if !seen.insert(slot) {
                continue;
            }
            let reference = slot.and_then(|id| slots.get(id).copied().flatten());
            materials.push(describe_material(
                slot.map(|id| id.as_str().to_owned()),
                reference,
                snapshot,
                &mut previews,
            ));
        }
        (name, materials)
    }

    pub(crate) fn material_map_thumbnail(
        &self,
        version: ResourceVersion,
        channels: TextureChannels,
    ) -> Option<image::RgbaImage> {
        let ModelPreviewData::Mesh { snapshot, .. } = self.data.as_deref()? else {
            return None;
        };
        let texture = snapshot.textures.get(&version)?;
        let mips = snapshot.prepared.mips(version, texture)?;
        texture_map_thumbnail::<64>(&mips, channels)
    }

    fn camera_values(&self) -> [f64; 5] {
        let orbit = &self.preview.orbit;
        let back = orbit.basis().back;
        [
            orbit.field_of_view().to_degrees(),
            back[0].atan2(back[2]).to_degrees(),
            back[1].clamp(-1., 1.).asin().to_degrees(),
            orbit.distance(),
            orbit.focus()[1],
        ]
    }

    fn change_camera(&mut self, values: [f64; 5]) -> bool {
        let [fov, yaw, pitch, distance, height] = values;
        self.preview
            .orbit
            .set_orbit_parameters(
                yaw.to_radians(),
                pitch.to_radians(),
                distance,
                height,
                fov.to_radians(),
            )
            .is_ok()
    }

    pub fn handle_control_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: ModelControlAction,
        _port: &mut impl PreviewProjectPort,
        _asset: AssetId,
    ) -> bool {
        use ModelControlAction as A;
        if !self.active {
            return false;
        }
        match action {
            A::Light(index) => {
                // Panorama presets require their prepared pixels before becoming active.
                if crate::model_lighting::studio_profile(index).is_some()
                    || (index == 6 && self.custom_environment.is_some())
                {
                    if self.controls.light != index {
                        self.select_light(ui, _port, _asset, index);
                    }
                    return true;
                }
                return false;
            }
            A::Camera(field, value) => {
                let mut values = self.camera_values();
                let i = field as usize;
                if values[i] as f32 == value {
                    return true;
                }
                values[i] = f64::from(value);
                if !self.change_camera(values) {
                    return false;
                }
            }
            A::CameraPreset(i) => {
                let Some(&(_, yaw, pitch)) = crate::model_controls::CAMERA_PRESETS.get(i) else {
                    return false;
                };
                let mut values = self.camera_values();
                values[1] = yaw;
                values[2] = pitch;
                if !self.change_camera(values) {
                    return false;
                }
            }
            A::ResetCamera => {
                self.preview.orbit = Default::default();
                self.preview.fit_requested = true;
            }
            A::Sky(field, value) => {
                return self.controls.light == SKY_PRESET && self.controls.sky.set(field, value);
            }
            A::SkyTime(hours) if hours.is_finite() => {
                if self.controls.light != SKY_PRESET {
                    return false;
                }
                let clamped = hours.clamp(SKY_TIME_MIN_HOURS, SKY_TIME_MAX_HOURS);
                self.controls.sky_time = clamped;
                let (elev, rot_deg) = sky_time_to_elevation_and_rotation_deg(clamped);
                self.controls.sky.set(SkyField::Elevation, elev);
                self.environment_rotation = rot_deg.to_radians();
            }
            A::SkyTime(_) => return false,
            A::EnvResolution(resolution) => {
                if self.controls.env_resolution == resolution {
                    return true;
                }
                self.controls.env_resolution = resolution;
                return true;
            }
            A::BackdropMode(mode) => {
                let studio = crate::model_lighting::studio_profile(self.controls.light).is_some();
                if !crate::model_controls::BackdropMode::cards(studio).contains(&mode) {
                    return false;
                }
                self.controls.backdrop.mode = mode;
                self.sync_viewport_background(ui);
            }
            A::BackdropColor(color) => {
                self.controls.backdrop.solid_color = color;
                self.preview.set_backdrop(self.controls.backdrop);
                return true;
            }
            A::GroundShadow(enabled) => {
                if self.controls.backdrop.ground_shadow == enabled {
                    return true;
                }
                self.controls.backdrop.ground_shadow = enabled;
            }
            A::GroundShadowOpacity(opacity) if opacity.is_finite() => {
                self.controls.backdrop.ground_shadow_opacity = opacity.clamp(0.0, 1.0);
                self.preview.set_backdrop(self.controls.backdrop);
                return true;
            }
            A::GroundShadowOpacity(_) => return false,
            A::ResetBackdropAuto(field) => {
                if !self.controls.backdrop.reset_auto(field) {
                    return false;
                }
            }
            A::BackdropField(field, value) => {
                if self.active_light_environment().is_none()
                    || !self.controls.backdrop.set(
                        field,
                        value,
                        self.preview.backdrop_anchor().scale,
                    )
                {
                    return false;
                }
                if field == crate::model_controls::BackdropField::Exposure {
                    // No trace resubmission or environment convolution for a raster-only value.
                    self.preview.set_backdrop(self.controls.backdrop);
                    return true;
                }
            }
            A::ResetBackdrop => {
                let mode = self.controls.backdrop.mode;
                self.controls.backdrop = Default::default();
                self.controls.backdrop.mode = mode;
                self.sync_viewport_background(ui);
            }
            A::ResetLighting => {
                if self.controls.light == SKY_PRESET {
                    self.controls.sky = Default::default();
                    self.controls.sky_time = DEFAULT_SKY_TIME_HOURS;
                }
                self.exposure = 0.;
                self.environment_rotation = 0.;
                self.environment_intensity = 1.;
                self.controls.studio_fill = 1.;
            }
            A::StudioFill(value) => {
                if !value.is_finite()
                    || crate::model_lighting::studio_profile(self.controls.light).is_none()
                {
                    return false;
                }
                self.controls.studio_fill = value.clamp(0., 2.);
            }
            A::Exposure(v) if v.is_finite() => {
                self.exposure = v.clamp(-4., 4.);
                self.preview.set_exposure(2_f32.powf(self.exposure));
                return true;
            }
            A::Intensity(v) if v.is_finite() => {
                self.environment_intensity = v.clamp(0., 16.);
            }
            A::Rotation(v) if v.is_finite() => self.environment_rotation = v.to_radians(),
            A::Stage(_) | A::StageColor(_) | A::StageParameter(..) | A::ResetStage => {
                let before = self.controls.stage_surface();
                if !self.controls.apply_stage(action) {
                    return false;
                }
                if self.controls.stage_surface() == before {
                    return true;
                }
            }
            A::SelectClip(index) | A::PlayClip(index) => {
                let Some(ModelPreviewData::Mesh { animations, .. }) = self.data.as_deref() else {
                    return false;
                };
                let Some(animation) = animations.get(index) else {
                    return false;
                };
                let changed = self.selected_clip != Some(animation.version);
                let duration = animation.clip.clip.duration;
                if changed {
                    self.selected_clip = Some(animation.version);
                    self.playback.time = 0.;
                    self.render_error = None;
                }
                if matches!(action, A::SelectClip(_)) {
                    if !changed {
                        return true;
                    }
                    if duration == 0. {
                        self.playback.pause();
                    }
                } else if !changed && self.playback.playing {
                    self.playback.pause();
                } else if duration > 0. {
                    if self.playback.time >= duration {
                        self.playback.time = 0.;
                    }
                    self.playback.play();
                } else {
                    self.playback.pause();
                }
            }
            A::Speed(v) if [0.25, 0.5, 1., 2.].contains(&v) => {
                self.playback.speed = f64::from(v);
                return true;
            }
            A::Loop(v) => {
                self.playback.loop_mode = if v { LoopMode::Loop } else { LoopMode::Once };
                return true;
            }
            A::Exposure(_) | A::Intensity(_) | A::Rotation(_) | A::Speed(_) | A::ImportHdr => {
                return false;
            }
            #[cfg(feature = "pathtrace")]
            A::TracePause | A::TraceCancel => {
                return self.control_trace_sampling(
                    ui,
                    _port,
                    _asset,
                    matches!(action, A::TraceCancel),
                );
            }
            #[cfg(not(feature = "pathtrace"))]
            A::TracePause | A::TraceCancel => return false,
            A::TraceFilterGlossy(v) if !v.is_finite() => return false,
            A::TraceChoice(TraceField::Display | TraceField::FinalDenoise, _) => {
                // The viewport reads these display choices each frame without restarting sampling.
                self.controls.apply(&action);
                return true;
            }
            A::TraceChoice(TraceField::Denoise, _) => {
                // 实时 GPU 降噪属于非破坏性显示后处理，切换不触发 Host 重建也不重置已累积 SPP。
                self.controls.apply(&action);
                #[cfg(feature = "pathtrace")]
                if self.mode == DisplayMode::Trace {
                    self.trace
                        .view
                        .producer
                        .set_model_denoise(self.controls.trace_denoise_mode());
                }
                return true;
            }
            A::TraceBounces(_)
            | A::TraceFilterGlossy(_)
            | A::TraceChoice(TraceField::ClampIndirect, _) => {
                // 反弹上限和抗噪参数只重置当前任务的采样，保留已上传的场景。
                self.controls.apply(&action);
                #[cfg(feature = "pathtrace")]
                if self.mode == DisplayMode::Trace {
                    self.trace.view.producer.set_model_sampling(&self.controls);
                }
                return true;
            }
            A::TraceChoice(field, _) => {
                self.controls.apply(&action);
                if field == TraceField::Background {
                    self.sync_viewport_background(ui);
                }
                #[cfg(feature = "pathtrace")]
                if self.mode == DisplayMode::Trace {
                    self.sync_model_trace(ui, _port, _asset);
                }
                return true;
            }
            _ => {
                self.controls.apply(&action);
                return true;
            }
        }
        self.apply_settings();
        #[cfg(feature = "pathtrace")]
        if self.trace.view.enabled {
            self.sync_model_trace(ui, _port, _asset);
        } else if self.trace_resume_pending() {
            self.sync_model_trace(ui, _port, _asset);
        }
        true
    }
}

fn describe_material(
    slot: Option<String>,
    reference: Option<AssetRef>,
    snapshot: &AssetResourceSnapshot,
    previews: &mut BTreeMap<ResourceVersion, bool>,
) -> ControlMaterial {
    let version = reference.and_then(|r| snapshot.material_version(r));
    let material = version.and_then(|v| snapshot.materials.get(&v).map(AsRef::as_ref));
    let name = match (reference, &slot, version) {
        (None, _, _) => "默认材质".into(),
        (_, Some(slot), Some(_)) => slot.clone(),
        _ => "材质不可用".into(),
    };
    let maps = describe_maps(material, reference.is_none(), |reference| {
        let version = snapshot.texture_version(reference);
        let preview_available = version.is_some_and(|version| {
            *previews.entry(version).or_insert_with(|| {
                snapshot.textures.get(&version).is_some_and(|texture| {
                    texture.format == PixelFormat::Rgba8Unorm
                        && snapshot.prepared.mips(version, texture).is_some()
                })
            })
        });
        (version, preview_available)
    });
    ControlMaterial {
        asset: reference.map(|r| r.asset),
        slot,
        version,
        name,
        maps,
    }
}

fn describe_maps(
    material: Option<&MaterialAsset>,
    default_material: bool,
    resolve: impl FnMut(AssetRef) -> (Option<ResourceVersion>, bool),
) -> [ControlMaterialMap; MATERIAL_MAP_COUNT] {
    let model = material.map(|m| &m.model);
    let color = match model {
        Some(MaterialModel::Pbr { base_color, .. }) => Some(*base_color),
        Some(MaterialModel::Unlit { color }) => Some(*color),
        Some(MaterialModel::MatCap { .. }) => None,
        None => default_material.then_some([1.; 4]),
    };
    let pbr = model.and_then(MaterialModel::base_parameters);
    let specular = match model {
        Some(MaterialModel::Pbr { extensions, .. }) => Some(extensions),
        _ => None,
    };
    let mut resolve = resolve;
    [
        TextureUsage::BaseColor,
        TextureUsage::MetallicRoughness,
        TextureUsage::Normal,
        TextureUsage::Occlusion,
        TextureUsage::Emissive,
        TextureUsage::SpecularWeight,
        TextureUsage::SpecularColor,
        TextureUsage::Transmission,
        TextureUsage::Clearcoat,
        TextureUsage::ClearcoatRoughness,
        TextureUsage::ClearcoatNormal,
        TextureUsage::SheenColor,
        TextureUsage::SheenRoughness,
        TextureUsage::Anisotropy,
    ]
    .map(|usage| {
        let binding = material
            .and_then(|m| m.textures.iter().find(|t| t.usage == usage))
            .map(|map| {
                let (version, preview_available) = resolve(map.texture);
                ControlTextureBinding {
                    asset: map.texture.asset,
                    version,
                    name: map.texture.asset.to_string(),
                    uv_set: map.uv_set,
                    channels: map.channels,
                    preview_available,
                }
            });
        let factor = match usage {
            TextureUsage::BaseColor => color.map(base_color_label),
            TextureUsage::MetallicRoughness => pbr
                .map(|p| format!("{:.2} / {:.2}", p.metallic, p.roughness))
                .or_else(|| default_material.then(|| "1.00 / 1.00".into())),
            TextureUsage::Normal => pbr.map(|p| format!("缩放 {}", scalar_label(p.normal_scale))),
            TextureUsage::Occlusion => pbr.map(|p| format!("强度 {:.2}", p.occlusion_strength)),
            TextureUsage::Emissive => pbr.map(|p| p.emissive.map(scalar_label).join(" / ")),
            TextureUsage::SpecularWeight => specular.map(|p| scalar_label(p.specular_weight)),
            TextureUsage::SpecularColor => {
                specular.map(|p| p.specular_color.map(scalar_label).join(" / "))
            }
            TextureUsage::Transmission => specular.map(|p| scalar_label(p.transmission.factor)),
            TextureUsage::Clearcoat => specular.map(|p| scalar_label(p.clearcoat.weight)),
            TextureUsage::ClearcoatRoughness => {
                specular.map(|p| scalar_label(p.clearcoat.roughness))
            }
            TextureUsage::ClearcoatNormal => None,
            TextureUsage::SheenColor => {
                specular.map(|p| p.sheen.tint.map(scalar_label).join(" / "))
            }
            TextureUsage::SheenRoughness => specular.map(|p| scalar_label(p.sheen.roughness)),
            TextureUsage::Anisotropy => specular.map(|p| scalar_label(p.anisotropy.strength)),
            TextureUsage::MatCap => None,
        };
        ControlMaterialMap {
            usage,
            factor,
            binding,
        }
    })
}

fn base_color_label(color: [f64; 4]) -> String {
    let [r, g, b, a] = color;
    let to_srgb = |v| math::color::gamma_u8_from_linear_f32(v as f32);
    let hex = format!("#{:02X}{:02X}{:02X}", to_srgb(r), to_srgb(g), to_srgb(b));
    if a == 1. {
        hex
    } else {
        format!("{hex} · α {a:.2}")
    }
}

fn scalar_label(value: f64) -> String {
    if value >= 1_000. || (0.0 < value && value < 0.005) {
        format!("{value:.2e}")
    } else {
        format!("{value:.2}")
    }
}

pub(crate) fn texture_map_thumbnail<const EDGE: u32>(
    mips: &[Arc<DecodedTextureMip>],
    channels: TextureChannels,
) -> Option<image::RgbaImage> {
    let longest = |mip: &DecodedTextureMip| mip.width.max(mip.height);
    let mip = mips
        .iter()
        .take_while(|mip| longest(mip) >= EDGE)
        .last()
        .or_else(|| mips.first())?;
    let pixels = mip.rgba8_bytes()?.as_chunks::<4>().0;
    let fit = |dimension: u32| (dimension * EDGE / longest(mip)).max(1);
    let (width, height) = (fit(mip.width), fit(mip.height));
    let (left, top) = ((EDGE - width) / 2, (EDGE - height) / 2);
    // Sample the saved mip directly, keeping both work and allocation bounded by EDGE².
    let center = |output: u32, source: u32, target: u32| ((2 * output + 1) * source) / (2 * target);
    let mut thumbnail = image::RgbaImage::new(EDGE, EDGE);
    for y in 0..height {
        let source_row = center(y, mip.height, height) * mip.width;
        for x in 0..width {
            let source = source_row + center(x, mip.width, width);
            let [r, g, b, a] = pixels[source as usize];
            let color = match channels {
                TextureChannels::Rgba => [r, g, b, a],
                TextureChannels::Red => [r, r, r, 255],
                TextureChannels::Green => [g, g, g, 255],
                TextureChannels::Alpha => [a, a, a, 255],
                _ => [r, g, b, 255],
            };
            thumbnail.put_pixel(left + x, top + y, image::Rgba(color));
        }
    }
    Some(thumbnail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_toolbar_stays_above_the_viewport_at_any_origin() {
        let (root, doc) = ModelDocument::new();
        let mut scene = eui::UiScene::from_boxed(root);
        for (origin, size) in [
            (Vec2::new(31., 62.), Vec2::new(260., 560.)),
            (Vec2::new(142., 83.), Vec2::new(940., 310.)),
            (Vec2::ZERO, Vec2::splat(640.)),
        ] {
            let bounds = Rect::from_min_max(origin, origin + size);
            scene.root_mut().arrange_in_slot(bounds);
            let image = scene
                .with_widget(doc.viewport, |w| {
                    w.as_any()
                        .downcast_ref::<ImageViewport>()
                        .unwrap()
                        .image_draw_bounds()
                })
                .unwrap();
            assert_eq!(image.min, bounds.min + Vec2::new(0., 34.));
            assert_eq!(image.max, bounds.max);
            let switch = scene
                .with_widget(doc.mode_switch, |w| {
                    let group = w.as_any().downcast_ref::<eui::SegmentedControl>().unwrap();
                    assert_eq!(group.selected_index(), Some(2));
                    for (item, mode) in group.segments().iter().zip(DisplayMode::ALL) {
                        assert_eq!(
                            group.display_label(item.id),
                            Some(mode.label()),
                            "size={size:?} switch={:?} segment={:?} desired={:?}",
                            group.control_bounds(),
                            group.segment_bounds(item.id),
                            group.preferred_size()
                        );
                        assert!(item.icon.is_some());
                    }
                    group.control_bounds()
                })
                .unwrap();
            assert!(
                image.min.x <= switch.min.x && switch.max.x <= image.max.x,
                "{image:?} {switch:?}"
            );
            assert!(((switch.min.x + switch.max.x) - (bounds.min.x + bounds.max.x)).abs() < 1.);
            assert!(
                switch.min.y >= bounds.min.y && switch.max.y <= image.min.y,
                "{image:?} {switch:?}"
            );
        }
    }
}
