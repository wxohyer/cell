//! View-only controls for one open model document. Material and clip descriptions
//! come from the same authorized resource snapshot used to render the viewport.
use super::*;
use crate::model_controls::{CameraField, ModelControlAction, ModelControlDetails, TraceField};
use crate::model_preview::ModelPreviewShading;
use cell_3d::asset::{MaterialAsset, MaterialModel, TextureUsage};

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

    pub(super) fn active_light_environment(
        &self,
    ) -> Option<&Arc<crate::model_lighting::ModelEnvironment>> {
        match self.controls.light {
            3..=5 => self.procedural_environment.as_ref(),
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
        match (index, name) {
            (3..=5, None) => self.procedural_environment = Some(environment),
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
        if !(3..=5).contains(&index) {
            self.procedural_environment = None;
        }
        self.render_error = None;
        self.apply_settings();
        #[cfg(feature = "pathtrace")]
        if self.trace.view.enabled {
            self.trace.invalidate_view();
            self.sync_model_trace(ui, _port, _asset);
        }
        #[cfg(not(feature = "pathtrace"))]
        let _ = ui;
    }

    pub(super) fn set_display_mode(&mut self, ui: &mut DeclarativeUi, mode: DisplayMode) {
        if self.mode != mode {
            self.render_error = None;
        }
        self.mode = mode;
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
        let data = self.data.as_deref();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.mode_switch, |w| {
                let group = w
                    .as_any_mut()
                    .downcast_mut::<eui::SegmentedControl>()
                    .unwrap();
                for mode in DisplayMode::ALL {
                    group.set_segment_enabled(
                        group.segments()[mode as usize].id,
                        mode.available(data),
                    );
                }
            });
        if data.is_some() && !self.mode.available(data) {
            self.set_display_mode(ui, DisplayMode::Material);
        }
    }

    pub(super) fn play_animation(&mut self, ui: &mut DeclarativeUi) {
        if self.mode == DisplayMode::Trace {
            #[cfg(feature = "pathtrace")]
            self.trace.select_mode_explicitly();
            self.set_display_mode(ui, DisplayMode::Material);
        }
        self.playback.play();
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
                        .map(|a| (a.clip.clip.name.clone(), a.clip.clip.duration as f32))
                        .collect();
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
            }
            ControlTab::Light => {
                details.exposure = self.exposure;
                details.rotation = self.environment_rotation.to_degrees();
                details.intensity = self.environment_intensity;
            }
            ControlTab::Ray => {
                details.trace_status = if self.mode == DisplayMode::Trace {
                    #[cfg(feature = "pathtrace")]
                    {
                        details.trace_progress = self.model_trace_progress();
                        let (samples, target) = details.trace_progress;
                        format!("{} · {samples} / {target} SPP", self.model_trace_status())
                    }
                    #[cfg(not(feature = "pathtrace"))]
                    {
                        "当前构建未包含光追".into()
                    }
                } else if DisplayMode::Trace.available(self.data.as_deref()) {
                    "在视口选择“光追”开始采样".into()
                } else if !cfg!(feature = "pathtrace") {
                    "当前构建未包含光追".into()
                } else if self.data.is_none() {
                    "等待模型加载".into()
                } else {
                    "当前资源不支持网格光追".into()
                };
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
        let slots: std::collections::BTreeMap<_, _> = model
            .material_slots
            .iter()
            .map(|s| (&s.id, s.material))
            .collect();
        let mut materials = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for primitive in &mesh.primitives {
            let slot = primitive.material_slot.as_ref();
            if !seen.insert(slot) {
                continue;
            }
            let reference = slot.and_then(|id| slots.get(id).copied().flatten());
            let material = reference
                .and_then(|r| snapshot.resolve_version(r))
                .and_then(|v| snapshot.materials.get(&v));
            let name = slot.map_or("默认材质", |id| id.as_str()).to_owned();
            materials.push(describe_material(
                name,
                reference.map(|r| r.asset),
                material.map(AsRef::as_ref),
            ));
        }
        (name, materials)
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
                if index <= 2 || (index == 6 && self.custom_environment.is_some()) {
                    if self.controls.light != index {
                        self.select_light(ui, _port, _asset, index);
                    }
                    return true;
                }
                return false;
            }
            A::Camera(field, value) => {
                let mut values = self.camera_values();
                let i = match field {
                    CameraField::Fov => 0,
                    CameraField::Yaw => 1,
                    CameraField::Pitch => 2,
                    CameraField::Distance => 3,
                    CameraField::Height => 4,
                };
                values[i] = f64::from(value);
                if !self.change_camera(values) {
                    return false;
                }
            }
            A::CameraPreset(i) => {
                let mut values = self.camera_values();
                match i {
                    0 => {
                        values[1] = 0.;
                        values[2] = 0.;
                    }
                    1 => {
                        values[1] = 45.;
                        values[2] = 18.;
                    }
                    2 => {
                        values[1] = 90.;
                        values[2] = 0.;
                    }
                    3 => {
                        self.preview.orbit = Default::default();
                        self.preview.fit_requested = true;
                    }
                    _ => return false,
                }
                if i != 3 && !self.change_camera(values) {
                    return false;
                }
            }
            A::Exposure(v) if v.is_finite() => self.exposure = v.clamp(-4., 4.),
            A::Intensity(v) if v.is_finite() => {
                self.environment_intensity = v.clamp(0., 16.);
            }
            A::Rotation(v) if v.is_finite() => self.environment_rotation = v.to_radians(),
            A::Stage(index) if index < 3 && index != self.controls.stage => {
                self.controls.apply(&action)
            }
            A::StageColor(color) if color != self.controls.stage_color => {
                self.controls.apply(&action)
            }
            A::Stage(_) | A::StageColor(_) => return true,
            A::PlayClip(index) => {
                let Some(ModelPreviewData::Mesh { animations, .. }) = self.data.as_deref() else {
                    return false;
                };
                let Some(version) = animations.get(index).map(|a| a.version) else {
                    return false;
                };
                if Some(version) == self.selected_clip && self.playback.playing {
                    self.playback.pause();
                } else {
                    if Some(version) != self.selected_clip
                        || self
                            .clip()
                            .is_some_and(|clip| self.playback.time >= clip.duration)
                    {
                        self.playback.time = 0.;
                    }
                    self.selected_clip = Some(version);
                    self.play_animation(ui);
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
            A::TraceChoice(TraceField::Denoise, index) if index != 0 => return false,
            A::TraceChoice(..) | A::TraceBounces(_) => {
                self.controls.apply(&action);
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
            self.trace.invalidate_view();
            self.sync_model_trace(ui, _port, _asset);
        }
        true
    }
}

fn describe_material(
    name: String,
    asset: Option<AssetId>,
    material: Option<&MaterialAsset>,
) -> ControlMaterial {
    let (color, metallic, roughness) = match material.map(|m| &m.model) {
        Some(MaterialModel::Pbr {
            base_color,
            metallic,
            roughness,
            ..
        }) => (*base_color, *metallic, *roughness),
        Some(MaterialModel::Unlit { color }) => (*color, 0., 1.),
        Some(MaterialModel::MatCap { tint }) => (*tint, 0., 1.),
        None => ([1.; 4], 0., 1.),
    };
    let [r, g, b, a] = color.map(|v| v as f32);
    let gamma = math::color::gamma_u8_from_linear_f32;
    let color = math::Color32::from_rgba_unmultiplied(
        gamma(r),
        gamma(g),
        gamma(b),
        math::color::linear_u8_from_linear_f32(a),
    );
    let channels = [
        TextureUsage::BaseColor,
        TextureUsage::MetallicRoughness,
        TextureUsage::Normal,
        TextureUsage::Occlusion,
    ]
    .map(|usage| {
        if let Some(map) = material.and_then(|m| m.textures.iter().find(|t| t.usage == usage)) {
            format!("纹理 · UV{}", map.uv_set)
        } else {
            match usage {
                TextureUsage::BaseColor => {
                    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
                }
                TextureUsage::MetallicRoughness
                    if material.is_some_and(|m| matches!(&m.model, MaterialModel::Pbr { .. })) =>
                {
                    format!("{metallic:.2} / {roughness:.2}")
                }
                _ => "无".into(),
            }
        }
    });
    ControlMaterial {
        asset,
        name,
        color,
        metallic: metallic as f32,
        roughness: roughness as f32,
        channels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_image_fills_document_at_any_origin_and_mode_switch_stays_inside() {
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
            assert_eq!(image, bounds);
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
            assert!(
                switch.min.y >= image.min.y && switch.max.y < image.max.y,
                "{image:?} {switch:?}"
            );
        }
    }
}
