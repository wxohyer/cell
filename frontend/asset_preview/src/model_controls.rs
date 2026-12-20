//! Retained controls for a model browser tab. Actions change its preview session.
mod material_images;
pub(crate) use material_images::upload_map;
mod pages;
mod sky_arc;
mod state;
pub use crate::model_stage::StageField;
pub use state::*;

use crate::model_document::ModelDocument;
use crate::model_lighting::{EnvResolution, SKY_PRESET, SkyField, SkySettings};
use sky_arc::SkyArcControl;
use eui::widgets::ScrollView;
use eui::{
    DockItem, DockPanel, DockSize, ExternalImageId, IconRef, ImageSource, InputNumber, Label,
    SegmentItem, SegmentedControl, Slider, UiAction, UiActionKind, UiActionValue, UiScene, Widget,
    WidgetId, WidgetRef,
};
use image::GenericImageView;
use math::{Color32, Vec2};
use pages::{Bindings, Page};
use std::collections::BTreeMap;

const SPEEDS: [f32; 4] = [0.25, 0.5, 1., 2.];

#[derive(Clone, Copy)]
enum Scalar {
    Backdrop(BackdropField),
    GroundShadowOpacity,
    Exposure,
    Rotation,
    Intensity,
    StudioFill,
    Sky(SkyField),
    Stage(StageField),
    Camera(CameraField),
    Bounces,
    FilterGlossy,
}

impl Scalar {
    fn read(self, state: &ModelControlState, d: &ModelControlDetails) -> f32 {
        match self {
            Self::Backdrop(field) => state.backdrop.read(field, d.backdrop_scale.max(0.01)),
            Self::GroundShadowOpacity => state.backdrop.ground_shadow_opacity,
            Self::Exposure => d.exposure,
            Self::Rotation => d.rotation,
            Self::Intensity => d.intensity,
            Self::StudioFill => state.studio_fill,
            Self::Stage(field) => state
                .stage_parameter(field)
                .expect("applicable shape parameter"),
            Self::Sky(field) => state.sky.get(field),
            Self::Camera(field) => d.camera[field as usize],
            Self::Bounces => state.trace_bounces.into(),
            Self::FilterGlossy => state.trace_filter_glossy,
        }
    }
    fn action(self, value: f32) -> ModelControlAction {
        match self {
            Self::Backdrop(field) => ModelControlAction::BackdropField(field, value),
            Self::GroundShadowOpacity => {
                ModelControlAction::GroundShadowOpacity(value.clamp(0.0, 1.0))
            }
            Self::Exposure => ModelControlAction::Exposure(value),
            Self::Rotation => ModelControlAction::Rotation(value),
            Self::Intensity => ModelControlAction::Intensity(value),
            Self::StudioFill => ModelControlAction::StudioFill(value),
            Self::Stage(field) => ModelControlAction::StageParameter(field, value),
            Self::Sky(field) => ModelControlAction::Sky(field, value),
            Self::Camera(field) => ModelControlAction::Camera(field, value),
            Self::Bounces => ModelControlAction::TraceBounces(value.round().clamp(1., 32.) as u8),
            Self::FilterGlossy => ModelControlAction::TraceFilterGlossy(value.clamp(0.0, 1.0)),
        }
    }
}

#[derive(Clone, Copy)]
enum Binding {
    Button(ModelControlAction),
    CameraHeading,
    CameraCaption(usize),
    ThumbnailView,
    Scalar(Scalar),
    Choice(TraceField),
    GroundShadow,
    BackdropColor,
    BackdropSwatch(Color32),
    SkyArc,
    EnvResolution,
    TraceProgress,
    TraceSamples,
    TraceSize,
    TraceStatus,
    ClipTransport,
    ClipTitle,
    ClipStatus,
    ClipRow(usize),
    ClipProgress,
    ClipTime,
    Speed,
    Loop,
    Color,
    StageSwatch(Color32),
    MaterialSphere,
    MaterialMap(usize),
}
impl Binding {
    fn action(self, event: &UiAction, active_clip: Option<usize>) -> ModelControlAction {
        use UiActionKind::*;
        match (self, event.kind, &event.value) {
            (Self::Button(a), Activated, _) => a,
            (Self::ClipTransport, Activated, _) => {
                active_clip.map_or(ModelControlAction::Handled, ModelControlAction::PlayClip)
            }
            (
                Self::Scalar(s),
                ValueChanged | Incremented | Decremented | EditConfirmed | EditCancelled,
                UiActionValue::Number(n),
            ) if n.is_finite() => s.action(*n as f32),
            (Self::GroundShadow, ValueChanged, UiActionValue::Bool(b)) => {
                ModelControlAction::GroundShadow(*b)
            }
            (Self::BackdropSwatch(color), Activated, _) => {
                ModelControlAction::BackdropColor(color)
            }
            (
                Self::BackdropColor,
                ValueChanged | EditConfirmed | EditCancelled,
                UiActionValue::Color {
                    rgba: [r, g, b, a], ..
                },
            ) => ModelControlAction::BackdropColor(Color32::from_rgba_unmultiplied(*r, *g, *b, *a)),
            (Self::SkyArc, ValueChanged, UiActionValue::Number(n)) if n.is_finite() => {
                ModelControlAction::SkyTime(*n as f32)
            }
            (Self::EnvResolution, SelectionChanged, UiActionValue::Index(index))
            | (Self::EnvResolution, SelectionChanged, UiActionValue::Selection { index, .. }) => {
                EnvResolution::ALL.get(*index).copied().map_or(
                    ModelControlAction::Handled,
                    ModelControlAction::EnvResolution,
                )
            }
            (Self::Choice(field), SelectionChanged, UiActionValue::Selection { index, .. }) => {
                ModelControlAction::TraceChoice(field, *index)
            }
            (Self::ThumbnailView, SelectionChanged, UiActionValue::Selection { index, .. }) => {
                cell_3d::asset::ModelThumbnailView::from_index(*index).map_or(
                    ModelControlAction::Handled,
                    ModelControlAction::ThumbnailView,
                )
            }
            (Self::Speed, SelectionChanged, UiActionValue::Selection { index, .. }) => SPEEDS
                .get(*index)
                .copied()
                .map_or(ModelControlAction::Handled, ModelControlAction::Speed),
            (Self::Loop, ValueChanged, UiActionValue::Bool(b)) => ModelControlAction::Loop(*b),
            (Self::StageSwatch(color), Activated, _) => ModelControlAction::StageColor(color),
            (
                Self::Color,
                ValueChanged | EditConfirmed | EditCancelled,
                UiActionValue::Color {
                    rgba: [r, g, b, a], ..
                },
            ) => ModelControlAction::StageColor(Color32::from_rgba_unmultiplied(*r, *g, *b, *a)),
            _ => ModelControlAction::Handled,
        }
    }
}

#[derive(Default)]
struct Art {
    lights: BTreeMap<usize, ImageSource>,
    cameras: [Option<ImageSource>; CAMERA_PRESETS.len()],
    stages: [Option<ImageSource>; crate::model_stage::STAGE_COUNT],
    backdrops: [Option<ImageSource>; 5],
}

fn backdrop_thumbnail(mode: BackdropMode) -> image::RgbaImage {
    const W: u32 = 96;
    const H: u32 = 40;
    image::RgbaImage::from_fn(W, H, |x, y| {
        let v = y as f32 / (H - 1) as f32;
        let u = x as f32 / (W - 1) as f32;
        let rgb = match mode {
            BackdropMode::Studio => {
                let dx = (u - 0.5) * 1.4;
                let dy = (v - 0.35) * 1.4;
                let vig = (1.0 - 0.35 * (dx * dx + dy * dy)).clamp(0.45, 1.0);
                let r = (76.0 * (1.0 - v) + 26.0 * v) * vig;
                let g = (80.0 * (1.0 - v) + 28.0 * v) * vig;
                let b = (90.0 * (1.0 - v) + 33.0 * v) * vig;
                [r as u8, g as u8, b as u8]
            }
            BackdropMode::Infinite => {
                if v < 0.56 {
                    let t = v / 0.56;
                    [
                        (66.0 * (1.0 - t) + 178.0 * t) as u8,
                        (114.0 * (1.0 - t) + 196.0 * t) as u8,
                        (192.0 * (1.0 - t) + 220.0 * t) as u8,
                    ]
                } else {
                    let t = (v - 0.56) / 0.44;
                    [
                        (96.0 * (1.0 - t) + 52.0 * t) as u8,
                        (86.0 * (1.0 - t) + 46.0 * t) as u8,
                        (74.0 * (1.0 - t) + 42.0 * t) as u8,
                    ]
                }
            }
            BackdropMode::Grounded => {
                if v < 0.48 {
                    let t = v / 0.48;
                    [
                        (72.0 * (1.0 - t) + 186.0 * t) as u8,
                        (122.0 * (1.0 - t) + 202.0 * t) as u8,
                        (198.0 * (1.0 - t) + 224.0 * t) as u8,
                    ]
                } else {
                    let t = (v - 0.48) / 0.52;
                    let glow = (1.0 - ((u - 0.5).abs() * 2.2).min(1.0)) * (1.0 - t) * 18.0;
                    [
                        (82.0 * (1.0 - t) + 42.0 * t + glow) as u8,
                        (76.0 * (1.0 - t) + 39.0 * t + glow) as u8,
                        (68.0 * (1.0 - t) + 36.0 * t + glow) as u8,
                    ]
                }
            }
            BackdropMode::Color => [46, 49, 55],
            BackdropMode::Transparent => {
                if ((x / 8) + (y / 8)) % 2 == 0 {
                    [68, 72, 80]
                } else {
                    [44, 47, 54]
                }
            }
        };
        image::Rgba([rgb[0], rgb[1], rgb[2], 255])
    })
}

impl Art {
    fn load(scene: &UiScene) -> Self {
        let mut art = Self::default();
        let atlas = scene.image_atlas();
        let mut atlas = atlas.borrow_mut();
        let mut insert = |pixels: image::RgbaImage| {
            let (w, h) = pixels.dimensions();
            atlas
                .try_insert_icon_rgba8(w, h, pixels.as_raw())
                .ok()
                .map(|handle| ImageSource::new(handle, Vec2::new(w as f32, h as f32)))
        };
        // The atlas packs rows and grows horizontally only for a wider image.
        // Insert the wide sky strip first so two 240px cards fit on each row.
        if let Some(source) = insert(SkySettings::default().thumbnail()) {
            art.lights.insert(SKY_PRESET, source);
        }
        // Identical subjects and framing for all studio rigs.
        for (index, png) in [
            (
                0,
                include_bytes!("model_controls/studio/softbox.png").as_slice(),
            ),
            (
                1,
                include_bytes!("model_controls/studio/butterfly.png").as_slice(),
            ),
            (
                2,
                include_bytes!("model_controls/studio/rim.png").as_slice(),
            ),
            (
                7,
                include_bytes!("model_controls/studio/strip.png").as_slice(),
            ),
            (
                8,
                include_bytes!("model_controls/studio/highkey.png").as_slice(),
            ),
            (
                9,
                include_bytes!("model_controls/studio/rembrandt.png").as_slice(),
            ),
            (
                10,
                include_bytes!("model_controls/hdr/forest_slope.png").as_slice(),
            ),
            (
                11,
                include_bytes!("model_controls/hdr/venice_sunset.png").as_slice(),
            ),
            (
                12,
                include_bytes!("model_controls/hdr/lebombo.png").as_slice(),
            ),
        ] {
            if let Ok(image) = image::load_from_memory(png)
                && let Some(source) = insert(image.into_rgba8())
            {
                art.lights.insert(index, source);
            }
        }
        if let Ok(sheet) = image::load_from_memory(include_bytes!("model_controls/presets.png")) {
            let (w, h) = (sheet.width() / 3, sheet.height() / 3);
            for i in 0..3 {
                if let Some(source) = insert(sheet.view(i * w, h, w, h).to_image()) {
                    art.lights.insert(3 + i as usize, source);
                }
            }
        }
        for (slot, png) in art.stages.iter_mut().chain(&mut art.cameras).zip([
            include_bytes!("model_controls/stage/podium.png").as_slice(),
            include_bytes!("model_controls/stage/plane.png").as_slice(),
            include_bytes!("model_controls/stage/sweep.png").as_slice(),
            include_bytes!("model_controls/stage/corner.png").as_slice(),
            include_bytes!("model_controls/stage/square.png").as_slice(),
            include_bytes!("model_controls/stage/tiered.png").as_slice(),
            include_bytes!("model_controls/stage/stepped.png").as_slice(),
            include_bytes!("model_controls/stage/halo.png").as_slice(),
            include_bytes!("model_controls/stage/arch.png").as_slice(),
            include_bytes!("model_controls/camera/front.png").as_slice(),
            include_bytes!("model_controls/camera/three-quarter.png").as_slice(),
            include_bytes!("model_controls/camera/right.png").as_slice(),
        ]) {
            if let Ok(image) = image::load_from_memory(png) {
                *slot = insert(image.into_rgba8());
            }
        }
        for (slot, mode) in art.backdrops.iter_mut().zip([
            BackdropMode::Studio,
            BackdropMode::Infinite,
            BackdropMode::Grounded,
            BackdropMode::Color,
            BackdropMode::Transparent,
        ]) {
            *slot = insert(backdrop_thumbnail(mode));
        }
        art
    }
}

pub struct ModelControlsPanel {
    tabs: WidgetId,
    palette: Option<eui::ThemePalette>,
    scroll: WidgetId,
    groups: Option<WidgetId>,
    expansion: [BTreeMap<String, bool>; ControlTab::ALL.len()],
    document: Option<ExternalImageId>,
    state: ModelControlState,
    details: ModelControlDetails,
    bindings: Bindings,
    art: Art,
    material_images: material_images::MaterialImages,
}
impl ModelControlsPanel {
    pub fn new() -> (WidgetRef, Self) {
        let icons = [
            "cell/resources/light-spot",
            "cell/resources/light-sun",
            "cell/resources/material",
            "cell/resources/camera-planar",
            "cell/resources/camera",
            "cell/resources/animation",
        ];
        let mut tabs =
            SegmentedControl::from_items(ControlTab::ALL.into_iter().zip(icons).enumerate().map(
                |(i, (tab, icon))| {
                    SegmentItem::new(tab.labels().0)
                        .with_icon_ref(IconRef::from_static(icon))
                        .with_selection_value(UiActionValue::Index(i))
                },
            ));
        tabs.set_block(true);
        tabs.set_controlled(true);
        tabs.set_selected_index(ControlTab::Light as usize);
        tabs.set_enabled(false);
        tabs.set_semantics_label(Some("模型控制页".into()));
        tabs.set_theme_style(|_, style| {
            style.min_segment_size = Vec2::new(22., 32.);
            style.min_size = Vec2::new(0., 34.);
            style.control_padding = Vec2::splat(1.);
            style.segment_padding = Vec2::new(0.5, 2.);
            style.segment_spacing = 0.;
            style.font_size = 11.;
            style.icon_size = 12.;
            style.icon_gap = 2.;
        });
        let mut scroll = ScrollView::with_content(Box::new(Label::new("打开模型以查看控制面板")));
        scroll.set_allow_horizontal_scroll(false);
        scroll.set_padding(Vec2::ZERO);
        scroll.set_theme_style(|_, scroll_style| {
            scroll_style.background = None;
            scroll_style.border_color = None;
            scroll_style.border_width = 0.;
            scroll_style.corner_radii = math::CornerRadii::ZERO;
            scroll_style.shadow = None;
        });
        let panel = Self {
            tabs: tabs.id(),
            palette: None,
            scroll: scroll.id(),
            groups: None,
            expansion: Default::default(),
            document: None,
            state: ModelControlState::default(),
            details: ModelControlDetails::default(),
            bindings: Bindings::default(),
            art: Art::default(),
            material_images: Default::default(),
        };
        let mut dock = DockPanel::new();
        dock.set_padding(eui::Insets::default())
            .expect("zero panel insets");
        dock.set_top(DockItem::new(tabs, DockSize::Pixels(38.)).min_size(0.));
        dock.set_center(scroll);
        (Box::new(dock), panel)
    }

    pub fn sync(
        &mut self,
        scene: &mut UiScene,
        doc: Option<&ModelDocument>,
        lighting_status: &str,
        resolve_name: impl Fn(db::AssetId) -> Option<String>,
    ) {
        let id = doc.map(ModelDocument::image);
        if doc.is_none() && self.document.is_none() {
            return;
        }
        let state = doc
            .map(ModelDocument::control_state)
            .cloned()
            .unwrap_or_default();
        let mut details = doc.map(ModelDocument::control_details).unwrap_or_default();
        if state.tab == ControlTab::Light {
            details.lighting_status = lighting_status.to_owned();
        }
        for material in &mut details.materials {
            if let Some(name) = material.asset.and_then(&resolve_name) {
                material.name = name;
            }
            for map in &mut material.maps {
                if let Some(binding) = &mut map.binding
                    && let Some(name) = (binding.version.is_some())
                        .then(|| resolve_name(binding.asset))
                        .flatten()
                {
                    binding.name = name;
                }
            }
        }
        if let Some(material) = details.materials.get(state.material_slot) {
            if material.asset.is_none() || material.version.is_some() {
                details.material_sphere = Some(self.material_images.sphere);
            }
            for (index, map) in material.maps.iter().enumerate() {
                if map
                    .binding
                    .as_ref()
                    .is_some_and(|binding| binding.preview_available)
                {
                    details.material_maps[index] = Some(self.material_images.maps[index]);
                }
            }
        }
        self.sync_view(scene, id, state, details);
    }

    fn sync_view(
        &mut self,
        scene: &mut UiScene,
        id: Option<ExternalImageId>,
        state: ModelControlState,
        details: ModelControlDetails,
    ) {
        let new_doc = self.document != id;
        let theme = scene.theme();
        let palette_changed = self.palette != Some(theme.palette);
        if palette_changed {
            // Detached sidebars may have missed a Workbench theme change.
            scene.with_widget_mut_preserving_structure(self.tabs, |w| w.apply_theme(&theme));
            scene.with_widget_mut_preserving_structure(self.scroll, |w| theme.apply_to_subtree(w));
            self.palette = Some(theme.palette);
        }
        if !palette_changed && !new_doc && self.state == state && self.details == details {
            return;
        }
        let new_tab = new_doc || state.tab != self.state.tab;
        if new_tab {
            scene.with_widget_mut_preserving_structure(self.tabs, |w| {
                if let Some(t) = w.as_any_mut().downcast_mut::<SegmentedControl>() {
                    t.set_enabled(id.is_some());
                    t.set_selected_index(state.tab as usize);
                }
            });
        }
        // Keep slider capture, open color popups and numeric text drafts alive during value changes.
        let rebuild = new_tab
            || match state.tab {
                ControlTab::Light => {
                    state.light != self.state.light
                        || state.hdr_name != self.state.hdr_name
                        || state.backdrop.mode != self.state.backdrop.mode
                        || state.backdrop.ground_shadow != self.state.backdrop.ground_shadow
                        || state.backdrop.is_auto(BackdropField::CaptureHeight)
                            != self.state.backdrop.is_auto(BackdropField::CaptureHeight)
                        || state.backdrop.is_auto(BackdropField::Radius)
                            != self.state.backdrop.is_auto(BackdropField::Radius)
                        || details.trace_preview != self.details.trace_preview
                        || details.lighting_status != self.details.lighting_status
                }
                ControlTab::Ray | ControlTab::Camera => false,
                ControlTab::Material => {
                    details.materials != self.details.materials
                        || details.selection != self.details.selection
                        || state.material_slot != self.state.material_slot
                }
                ControlTab::Stage => state.stage != self.state.stage,
                ControlTab::Animation => details.clips != self.details.clips,
            };
        if rebuild {
            if self.art.lights.is_empty()
                && matches!(
                    state.tab,
                    ControlTab::Light | ControlTab::Stage | ControlTab::Camera
                )
            {
                self.art = Art::load(scene);
            }
            if new_doc {
                self.expansion = Default::default();
            } else if let Some(groups) = self.groups {
                let previous = &mut self.expansion[self.state.tab as usize];
                scene.with_widget(groups, |widget| {
                    let groups = widget.as_any().downcast_ref::<eui::Collapse>().unwrap();
                    previous.extend(
                        groups
                            .items()
                            .iter()
                            .map(|item| (item.key().to_owned(), item.is_expanded())),
                    );
                });
            }
            self.bindings.clear();
            let mut content = if id.is_some() {
                let (content, groups) = Page::build(
                    &state,
                    &details,
                    &self.art,
                    &theme,
                    &mut self.bindings,
                    &self.expansion[state.tab as usize],
                );
                self.groups = Some(groups);
                content
            } else {
                self.groups = None;
                Box::new(Label::new("打开模型以查看控制面板")) as WidgetRef
            };
            theme.apply_to_subtree(content.as_mut());
            scene.with_widget_mut(self.scroll, |w| {
                if let Some(scroll) = w.as_any_mut().downcast_mut::<ScrollView>() {
                    scroll.set_content(content);
                    if new_tab {
                        scroll.set_scroll_offset(Vec2::ZERO);
                    }
                }
            });
        } else {
            if state.tab == ControlTab::Camera {
                self.sync_camera_preset(scene, details.camera);
            }
            for &(id, binding) in &self.bindings {
                if state.tab == ControlTab::Light {
                    match binding {
                        Binding::GroundShadow
                            if state.backdrop.ground_shadow != self.state.backdrop.ground_shadow =>
                        {
                            scene.with_widget_mut_preserving_structure(id, |w| {
                                w.as_any_mut()
                                    .downcast_mut::<eui::Switch>()
                                    .unwrap()
                                    .set_checked(state.backdrop.ground_shadow);
                            });
                        }
                        Binding::BackdropColor
                            if state.backdrop.solid_color != self.state.backdrop.solid_color =>
                        {
                            scene.with_widget_mut_preserving_structure(id, |w| {
                                w.as_any_mut()
                                    .downcast_mut::<eui::ColorPicker>()
                                    .unwrap()
                                    .set_color(state.backdrop.solid_color);
                            });
                        }
                        Binding::BackdropSwatch(color)
                            if state.backdrop.solid_color != self.state.backdrop.solid_color
                                || palette_changed =>
                        {
                            scene.with_widget_mut_preserving_structure(id, |w| {
                                let button = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                                pages::sync_backdrop_swatch(
                                    button,
                                    color,
                                    color == state.backdrop.solid_color,
                                    theme.palette.accent,
                                );
                            });
                        }
                        Binding::SkyArc
                            if state.sky_time != self.state.sky_time
                                || state.sky != self.state.sky =>
                        {
                            scene.with_widget_mut_preserving_structure(id, |w| {
                                w.as_any_mut()
                                    .downcast_mut::<SkyArcControl>()
                                    .unwrap()
                                    .set_state(state.sky_time, state.sky);
                            });
                        }
                        Binding::EnvResolution
                            if state.env_resolution != self.state.env_resolution =>
                        {
                            scene.with_widget_mut_preserving_structure(id, |w| {
                                w.as_any_mut()
                                    .downcast_mut::<SegmentedControl>()
                                    .unwrap()
                                    .set_selected_index(state.env_resolution as usize);
                            });
                        }
                        _ => {}
                    }
                }
                if state.tab == ControlTab::Stage
                    && (state.stage_color != self.state.stage_color
                        || (palette_changed && matches!(binding, Binding::StageSwatch(_))))
                {
                    self.sync_stage_widget(scene, id, binding, state.stage_color);
                }
                if state.tab == ControlTab::Animation {
                    self.sync_animation_widget(scene, id, binding, &details, palette_changed);
                }
                if let Binding::Button(
                    action @ (ModelControlAction::TracePause | ModelControlAction::TraceCancel),
                ) = binding
                    && (details.trace_preview != self.details.trace_preview
                        || details.trace_paused != self.details.trace_paused
                        || details.trace_cancelled != self.details.trace_cancelled)
                {
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        let button = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                        pages::sync_trace_button(button, action, &details);
                    });
                }
                if matches!(binding, Binding::TraceProgress)
                    && details.trace_progress != self.details.trace_progress
                {
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        let bar = w.as_any_mut().downcast_mut::<eui::ProgressBar>().unwrap();
                        let (samples, target) = details.trace_progress;
                        bar.set_range(0., target.max(1) as f32);
                        bar.set_value(samples as f32);
                    });
                }
                let trace_text = match binding {
                    Binding::TraceStatus if details.trace_status != self.details.trace_status => {
                        Some(details.trace_status.clone())
                    }
                    Binding::TraceSamples
                        if details.trace_progress != self.details.trace_progress =>
                    {
                        Some(pages::trace_samples_label(details.trace_progress))
                    }
                    Binding::TraceSize if details.trace_size != self.details.trace_size => {
                        Some(pages::trace_size_label(details.trace_size))
                    }
                    _ => None,
                };
                if let Some(text) = trace_text {
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<Label>()
                            .unwrap()
                            .set_text(text)
                    });
                }
                if let Binding::Choice(field) = binding
                    && state.trace_choice(field) != self.state.trace_choice(field)
                {
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Select>()
                            .unwrap()
                            .set_selected(Some(state.trace_choice(field)));
                    });
                }
                if matches!(binding, Binding::ThumbnailView)
                    && details.thumbnail_view != self.details.thumbnail_view
                {
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Select>()
                            .unwrap()
                            .set_selected(Some(details.thumbnail_view.index()));
                    });
                }
                if let Binding::Scalar(scalar) = binding {
                    let value = scalar.read(&state, &details);
                    let dynamic_domain = match scalar {
                        Scalar::Camera(field) => {
                            let next = field.range_and_step(details.camera_range);
                            (next != field.range_and_step(self.details.camera_range))
                                .then_some(next)
                        }
                        Scalar::Backdrop(field) => {
                            let next = field.range(details.backdrop_scale.max(0.01));
                            (next != field.range(self.details.backdrop_scale.max(0.01))).then_some(
                                (
                                    next,
                                    if field == BackdropField::Exposure {
                                        0.1
                                    } else {
                                        0.01
                                    },
                                ),
                            )
                        }
                        _ => None,
                    };
                    if value == scalar.read(&self.state, &self.details) && dynamic_domain.is_none()
                    {
                        continue;
                    }
                    scene.with_widget_mut_preserving_structure(id, |w| {
                        if let Some(slider) = w.as_any_mut().downcast_mut::<Slider>() {
                            if let Some(((min, max), step)) = dynamic_domain {
                                slider.set_bounds(min, max);
                                slider.set_step(Some(step));
                            }
                            slider.set_value(value);
                        }
                        if let Some(number) = w.as_any_mut().downcast_mut::<InputNumber>()
                            && !number.has_unconfirmed_edit()
                        {
                            if let Some(((min, max), step)) = dynamic_domain {
                                number.set_bounds(Some(min.into()), Some(max.into()));
                                number.set_step(step.into());
                            }
                            if number.value() != f64::from(value) {
                                number.set_value(value.into());
                            }
                        }
                    });
                }
            }
        }
        self.document = id;
        self.state = state;
        self.details = details;
    }

    pub fn action(&self, event: &UiAction) -> Option<ModelControlAction> {
        if event.source == self.tabs {
            return Some(match (&event.kind, &event.value) {
                (UiActionKind::SelectionChanged, UiActionValue::Index(i)) => ControlTab::ALL
                    .get(*i)
                    .copied()
                    .map_or(ModelControlAction::Handled, ModelControlAction::Tab),
                _ => ModelControlAction::Handled,
            });
        }
        self.bindings
            .iter()
            .find(|(id, _)| *id == event.source)
            .map(|(_, binding)| binding.action(event, self.details.active_clip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_cards_adapt_to_lighting_and_keep_numeric_widgets_on_edits() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let doc = Some(ExternalImageId::new());
        let mut state = ModelControlState::default();
        let mut details = ModelControlDetails {
            backdrop_scale: 1.,
            ..Default::default()
        };
        let backdrop_cards = |panel: &ModelControlsPanel| {
            panel
                .bindings
                .iter()
                .filter_map(|(_, b)| match b {
                    Binding::Button(ModelControlAction::BackdropMode(m)) => Some(*m),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let projection_count = |panel: &ModelControlsPanel| {
            panel
                .bindings
                .iter()
                .filter(|(_, b)| {
                    matches!(
                        b,
                        Binding::Scalar(Scalar::Backdrop(field))
                            if *field != BackdropField::Exposure
                    )
                })
                .count()
        };
        // Studio lighting shows Studio / Color / Transparent + ground shadow toggle.
        panel.sync_view(&mut scene, doc, state.clone(), details.clone());
        assert_eq!(backdrop_cards(&panel), BackdropMode::STUDIO_CARDS);
        assert!(panel.bindings.iter().any(|(_, b)| matches!(b, Binding::GroundShadow)));
        // HDR lighting switches to Infinite / Grounded / Color / Transparent.
        state.light = 10;
        panel.sync_view(&mut scene, doc, state.clone(), details.clone());
        assert_eq!(backdrop_cards(&panel), BackdropMode::ENV_CARDS);
        assert_eq!(projection_count(&panel), 0);
        // Grounded shows CaptureHeight & Radius (with sliders) + 3 offsets = 7 scalar widgets.
        state.backdrop.mode = BackdropMode::Grounded;
        panel.sync_view(&mut scene, doc, state.clone(), details.clone());
        assert!(projection_count(&panel) >= 5);
        let groups = panel.groups;
        details.backdrop_scale = 3.;
        state.backdrop.set(BackdropField::CenterX, 1., 3.);
        panel.sync_view(&mut scene, doc, state.clone(), details.clone());
        assert_eq!(panel.groups, groups);
        // Transparent hides projection sliders and shows GroundShadow switch.
        state.backdrop.mode = BackdropMode::Transparent;
        panel.sync_view(&mut scene, doc, state, details);
        assert_eq!(projection_count(&panel), 0);
        assert!(panel.bindings.iter().any(|(_, b)| matches!(b, Binding::GroundShadow)));
    }

    #[test]
    fn model_controls_retheme_mounted_and_new_pages_in_place() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let doc = Some(ExternalImageId::new());
        let state = ModelControlState {
            tab: ControlTab::Ray,
            ..Default::default()
        };
        scene.set_theme(eui::Theme::light()).unwrap();
        panel.sync_view(&mut scene, doc, state.clone(), Default::default());
        let groups = panel.groups.unwrap();
        let number = panel
            .bindings
            .iter()
            .find_map(|&(id, b)| matches!(b, Binding::Scalar(Scalar::Bounces)).then_some(id))
            .unwrap();
        for theme in [eui::Theme::light(), eui::Theme::dark()] {
            scene.set_theme(theme).unwrap();
            panel.sync_view(&mut scene, doc, state.clone(), Default::default());
            assert_eq!(panel.groups, Some(groups));
            scene
                .with_widget(groups, |w| {
                    let s = w.as_any().downcast_ref::<eui::Collapse>().unwrap().style();
                    assert_eq!(s.header_background, theme.palette.field);
                    assert_eq!(s.text_color, theme.palette.text);
                })
                .unwrap();
            scene
                .with_widget(number, |w| {
                    let s = w.as_any().downcast_ref::<InputNumber>().unwrap().style();
                    assert_eq!(s.background_color, theme.palette.field);
                    assert_eq!(s.size, Vec2::new(90., 26.));
                })
                .unwrap();
        }
    }

    #[test]
    fn model_inspector_retains_folded_sections_through_rebuild_and_tab_switch() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let doc = Some(ExternalImageId::new());
        let mut state = ModelControlState::default();
        let data = ModelControlDetails::default();
        panel.sync_view(&mut scene, doc, state.clone(), data.clone());
        let groups = panel.groups.unwrap();
        scene
            .with_widget_mut(groups, |widget| {
                let groups = widget.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
                assert!(groups.set_expanded("光照调整", false));
            })
            .unwrap();
        state.light = 1;
        for tab in [ControlTab::Light, ControlTab::Ray, ControlTab::Light] {
            state.tab = tab;
            panel.sync_view(&mut scene, doc, state.clone(), data.clone());
            scene
                .with_widget(panel.groups.unwrap(), |widget| {
                    let groups = widget.as_any().downcast_ref::<eui::Collapse>().unwrap();
                    let expected = if tab == ControlTab::Light {
                        "光照调整"
                    } else {
                        "高级参数"
                    };
                    let group = groups
                        .items()
                        .iter()
                        .find(|item| item.key() == expected)
                        .unwrap();
                    assert!(!group.is_expanded());
                })
                .unwrap();
        }
    }

    #[test]
    fn trace_progress_and_settings_update_the_existing_controls() {
        let (root, mut panel) = ModelControlsPanel::new();
        let doc = Some(ExternalImageId::new());
        let mut scene = UiScene::from_boxed(root);
        let mut state = ModelControlState {
            tab: ControlTab::Ray,
            ..Default::default()
        };
        let mut data = ModelControlDetails {
            trace_progress: (0, 64),
            ..Default::default()
        };
        panel.sync_view(&mut scene, doc, state.clone(), data.clone());
        let bound_id = |matches: fn(Binding) -> bool| {
            panel
                .bindings
                .iter()
                .find_map(|&(id, binding)| matches(binding).then_some(id))
                .unwrap()
        };
        let bar = bound_id(|b| matches!(b, Binding::TraceProgress));
        let count = bound_id(|b| matches!(b, Binding::TraceSamples));
        let size = bound_id(|b| matches!(b, Binding::TraceSize));
        let target = bound_id(|b| matches!(b, Binding::Choice(TraceField::Samples)));
        let trace_readout = |scene: &UiScene| {
            let progress = scene
                .with_widget(bar, |w| {
                    w.as_any()
                        .downcast_ref::<eui::ProgressBar>()
                        .unwrap()
                        .percent()
                })
                .unwrap();
            let read = |id| {
                scene
                    .with_widget(id, |w| {
                        w.as_any()
                            .downcast_ref::<Label>()
                            .unwrap()
                            .text()
                            .to_owned()
                    })
                    .unwrap()
            };
            (progress, read(count), read(size))
        };

        data.trace_preview = true;
        data.trace_progress = (16, 64);
        data.trace_size = Some([400, 300]);
        panel.sync_view(&mut scene, doc, state.clone(), data.clone());
        assert_eq!(
            trace_readout(&scene),
            (25., "16 / 64 轮".into(), "400 × 300 px".into())
        );

        let final_denoise = panel.bindings.iter().find_map(|&(id, binding)| {
            matches!(binding, Binding::Choice(TraceField::FinalDenoise)).then_some(id)
        });
        #[cfg(feature = "pathtrace")]
        assert_eq!(
            final_denoise.is_some(),
            crate::trace_recipe_preview::model_oidn_available()
        );
        #[cfg(not(feature = "pathtrace"))]
        assert!(final_denoise.is_none());
        if let Some(id) = final_denoise {
            for index in [1, 0, 1] {
                state.apply(&ModelControlAction::TraceChoice(
                    TraceField::FinalDenoise,
                    index,
                ));
                panel.sync_view(&mut scene, doc, state.clone(), data.clone());
                assert_eq!(
                    scene.with_widget(id, |w| w
                        .as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .selected()),
                    Some(Some(index))
                );
                assert_eq!(trace_readout(&scene).1, "16 / 64 轮");
            }
        }

        state.apply(&ModelControlAction::TraceChoice(TraceField::Samples, 0));
        data.trace_progress = (0, 16);
        data.trace_size = None;
        panel.sync_view(&mut scene, doc, state, data);
        assert_eq!(trace_readout(&scene), (0., "0 / 16 轮".into(), "—".into()));
        assert_eq!(
            scene.with_widget(target, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .selected()),
            Some(Some(0))
        );

        let find_bound = |pred: fn(Binding) -> bool| {
            panel
                .bindings
                .iter()
                .find_map(|(id, b)| pred(*b).then_some(*id))
                .unwrap()
        };
        let denoise = find_bound(|b| matches!(b, Binding::Choice(TraceField::Denoise)));
        let clamp = find_bound(|b| matches!(b, Binding::Choice(TraceField::ClampIndirect)));
        let sampling = find_bound(|b| matches!(b, Binding::Choice(TraceField::Sampling)));
        let glossy = find_bound(|b| matches!(b, Binding::Scalar(Scalar::FilterGlossy)));
        assert_eq!(
            scene.with_widget(denoise, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .selected()),
            Some(Some(2))
        );
        assert_eq!(
            scene.with_widget(clamp, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .selected()),
            Some(Some(2))
        );
        assert_eq!(
            scene.with_widget(sampling, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .selected()),
            Some(Some(1))
        );
        assert!(
            scene
                .with_widget(glossy, |w| w.as_any().is::<Slider>()
                    || w.as_any().is::<InputNumber>())
                .unwrap()
        );
    }

    #[test]
    fn camera_preset_follows_orbit_changes_without_replacing_sliders() {
        let (root, mut panel) = ModelControlsPanel::new();
        let doc = Some(ExternalImageId::new());
        let mut scene = UiScene::from_boxed(root);
        let state = ModelControlState {
            tab: ControlTab::Camera,
            ..Default::default()
        };
        let mut data = ModelControlDetails {
            camera: [45., 0., 0., 4., 0.],
            camera_range: [(0.2, 10.), (-2., 2.)],
            ..Default::default()
        };
        panel.sync_view(&mut scene, doc, state.clone(), data.clone());
        let control_id = |n| {
            panel
                .bindings
                .iter()
                .find_map(|(id, b)| {
                    matches!(b,Binding::Button(ModelControlAction::CameraPreset(i)) if *i==n)
                        .then_some(*id)
                })
                .unwrap()
        };
        let front = control_id(0);
        let diagonal = control_id(1);
        let heading = panel
            .bindings
            .iter()
            .find_map(|&(id, b)| matches!(b, Binding::CameraHeading).then_some(id))
            .unwrap();
        let title = |scene: &UiScene| {
            scene
                .with_widget(heading, |w| {
                    w.as_any()
                        .downcast_ref::<Label>()
                        .unwrap()
                        .text()
                        .to_owned()
                })
                .unwrap()
        };
        let slider = panel
            .bindings
            .iter()
            .find_map(|(id, b)| {
                (matches!(b, Binding::Scalar(Scalar::Camera(CameraField::Yaw)))
                    && scene.with_widget(*id, |w| w.as_any().is::<Slider>()) == Some(true))
                .then_some(*id)
            })
            .unwrap();
        fn color(scene: &UiScene, id: WidgetId) -> Color32 {
            scene
                .with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Button>()
                        .unwrap()
                        .style()
                        .normal
                        .border_color
                        .unwrap()
                })
                .unwrap()
        }
        let on = color(&scene, front);
        let off = color(&scene, diagonal);
        assert_ne!(on, off);
        assert_eq!(title(&scene), "正面机位");
        data.camera[1] = 45.;
        data.camera[2] = 18.;
        panel.sync_view(&mut scene, doc, state.clone(), data.clone());
        assert_eq!((color(&scene, front), color(&scene, diagonal)), (off, on));
        assert_eq!(title(&scene), "四分之三机位");
        data.camera[1] = 60.;
        panel.sync_view(&mut scene, doc, state, data);
        assert_eq!((color(&scene, front), color(&scene, diagonal)), (off, off));
        assert_eq!(title(&scene), "自由机位");
        assert_eq!(
            scene.with_widget(slider, |w| w
                .as_any()
                .downcast_ref::<Slider>()
                .unwrap()
                .value()),
            Some(60.)
        );
    }

    #[test]
    fn expanding_camera_distance_updates_the_existing_number_and_slider() {
        let (root, mut panel) = ModelControlsPanel::new();
        let doc = Some(ExternalImageId::new());
        let mut scene = UiScene::from_boxed(root);
        let state = ModelControlState {
            tab: ControlTab::Camera,
            ..Default::default()
        };
        let mut data = ModelControlDetails {
            camera: [50., 0., 0., 4., 0.],
            camera_range: [(0.1, 10.), (-2., 2.)],
            ..Default::default()
        };
        panel.sync_view(&mut scene, doc, state.clone(), data.clone());
        let controls: Vec<_> = panel
            .bindings
            .iter()
            .filter_map(|(id, binding)| {
                matches!(
                    binding,
                    Binding::Scalar(Scalar::Camera(CameraField::Distance))
                )
                .then_some(*id)
            })
            .collect();
        assert_eq!(controls.len(), 2);

        data.camera[3] = 12.;
        data.camera_range[0].1 = 12.;
        panel.sync_view(&mut scene, doc, state, data);
        for id in controls {
            scene
                .with_widget(id, |widget| {
                    if let Some(slider) = widget.as_any().downcast_ref::<Slider>() {
                        assert_eq!(slider.value(), 12.);
                        assert_eq!(slider.normalize_value(14.), 12.);
                    } else {
                        let number = widget.as_any().downcast_ref::<InputNumber>().unwrap();
                        assert_eq!(number.value(), 12.);
                        assert_eq!(number.normalize_value(14.), 12.);
                    }
                })
                .expect("distance control identity survives bounds changes");
        }
    }

    #[test]
    fn lighting_cards_fit_narrow_sidebar_and_the_image_activates_its_preset() {
        let (root, mut panel) = ModelControlsPanel::new();
        let (_, model) = ModelDocument::new();
        let mut scene = UiScene::from_boxed(root);
        scene.set_root_slot_layout(true);
        panel.sync(&mut scene, Some(&model), "", |_| None);
        for width in [240., 380.] {
            scene.update(Vec2::new(width, 810.), eui::UiInput::default());
            scene
                .with_widget(panel.tabs, |widget| {
                    let tabs = widget.as_any().downcast_ref::<SegmentedControl>().unwrap();
                    for tab in tabs.segments() {
                        assert_eq!(
                            tabs.display_label(tab.id),
                            Some(tab.label.as_str()),
                            "width {width}"
                        );
                    }
                })
                .unwrap();
            let mut previous = 0.;
            let mut lights = Vec::new();
            for (id, binding) in &panel.bindings {
                if let Binding::Button(ModelControlAction::Light(index)) = binding {
                    let bounds = scene.with_widget(*id, |w| w.bounds()).unwrap();
                    assert!(
                        bounds.width() > 55. && bounds.height() > 65.,
                        "card {index} {bounds:?}"
                    );
                    if lights.len() % 3 == 0 {
                        previous = 0.;
                    }
                    lights.push(*index);
                    assert!(panel.art.lights.contains_key(index));
                    assert!(
                        bounds.min.x >= previous && bounds.max.x <= width,
                        "card {index} {bounds:?}"
                    );
                    previous = bounds.max.x;
                    let hit = scene.hit_test_widget(bounds.min + Vec2::splat(12.));
                    assert_eq!(hit, Some(*id), "card image {index}");
                    assert_eq!(
                        panel.action(&UiAction::new(*id, UiActionKind::Activated)),
                        Some(ModelControlAction::Light(*index))
                    );
                }
            }
            assert_eq!(lights, [0, 1, 2, 7, 8, 9, 10, 11, 12, 3, 4, 5, SKY_PRESET]);
        }
    }
}
