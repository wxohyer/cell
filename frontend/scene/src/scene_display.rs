//! Scene 显示控件投影 ScenePreview 的唯一临时显示请求。
//! Widget 不持有作者正文、Undo 栈、执行时钟或第二份设置权威。
use cell_3d::display::{
    DisplayPreset, DisplayRequest, LightingSource, QualityProfile, ShadingMode, ViewPurpose,
};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    DeclarativeUi, Theme, UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    WidgetFactoryRegistry, WidgetId, WidgetRef,
};
use render::three_d::{DirectionalShadowStatus, ResolvedRenderPlan};

thread_local! {
    static DISPLAY_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "display", 1,
        include_str!("../ui/display.eui.xml"),
        include_str!("../ui/display.eui.css"),
    ).expect("valid Scene display template");
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DisplayIntent {
    Preset(DisplayPreset),
    HighStudio,
    Shading(ShadingMode),
    Lighting(LightingSource),
    ExposureEv(f32),
    StudioIntensity(f32),
    Environment(bool),
    EnvironmentIntensity(f32),
    EnvironmentRotationDegrees(f32),
    Background(bool),
    Shadows(bool),
    Quality(QualityProfile),
}
// A named combination of existing view flags. A tier change alone must never
// replace authored lights or turn on a previously disabled environment.
fn high_studio() -> DisplayRequest {
    DisplayRequest {
        quality: QualityProfile::High,
        shadows: true,
        ..DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::SceneEdit)
    }
}

impl DisplayIntent {
    pub fn apply(self, mut request: DisplayRequest) -> Result<DisplayRequest, String> {
        match self {
            Self::Preset(preset) => {
                request = DisplayRequest::preset(preset, ViewPurpose::SceneEdit)
            }
            Self::HighStudio => request = high_studio(),
            Self::Shading(mode) => request.shading = mode,
            Self::Lighting(source) => request.lighting = source,
            Self::ExposureEv(ev) => {
                if !ev.is_finite() || !(-4. ..=4.).contains(&ev) {
                    return Err("曝光范围为 -4 到 +4 EV".into());
                }
                request.exposure = 2f32.powf(ev);
            }
            Self::StudioIntensity(value) => request.studio_light_intensity = value,
            Self::Environment(value) => request.studio_ibl = value,
            Self::EnvironmentIntensity(value) => request.environment_intensity = value,
            Self::EnvironmentRotationDegrees(value) => {
                if !value.is_finite() || !(0. ..=360.).contains(&value) {
                    return Err("环境角度范围为 0 到 360°".into());
                }
                request.environment_rotation_radians = value.to_radians();
            }
            Self::Background(value) => request.environment_background = value,
            Self::Shadows(value) => request.shadows = value,
            Self::Quality(quality) => request.quality = quality,
        }
        request.purpose = ViewPurpose::SceneEdit;
        ResolvedRenderPlan::resolve(request, Default::default(), Default::default())
            .map_err(|e| e.to_string())?;
        Ok(request)
    }
}
/// 保留显示设置模板与控件句柄，将局部选项映射为唯一 ScenePreview 显示请求。
pub struct DisplayControls {
    template: TemplateInstance,
    panel: WidgetId,
    preset: WidgetId,
    shading: WidgetId,
    lighting: WidgetId,
    exposure: WidgetId,
    studio_intensity: WidgetId,
    environment: WidgetId,
    environment_intensity: WidgetId,
    rotation: WidgetId,
    background: WidgetId,
    shadows: WidgetId,
    quality: WidgetId,
    status: WidgetId,
    shadow_status: WidgetId,
}
impl DisplayControls {
    pub fn panel_id(&self) -> WidgetId {
        self.panel
    }
    pub fn new() -> (WidgetRef, Self) {
        Self::new_with_theme(&Theme::default())
    }

    pub fn new_with_theme(theme: &Theme) -> (WidgetRef, Self) {
        let mut template = DISPLAY_TEMPLATE.with(|parsed| {
            parsed
                .instantiate(&WidgetFactoryRegistry::new(), theme)
                .expect("Scene display build")
        });
        let id = |name| template.id(name).expect("declared Scene display control");
        let [
            panel,
            preset,
            shading,
            lighting,
            exposure,
            studio_intensity,
            environment,
            environment_intensity,
            rotation,
            background,
            shadows,
            quality,
            status,
            shadow_status,
        ] = [
            id("scene-display-panel"),
            id("scene-display-preset"),
            id("scene-display-shading"),
            id("scene-display-lighting"),
            id("scene-display-exposure"),
            id("scene-display-studio-intensity"),
            id("scene-display-environment"),
            id("scene-display-environment-intensity"),
            id("scene-display-rotation"),
            id("scene-display-background"),
            id("scene-display-shadows"),
            id("scene-display-quality"),
            id("scene-display-status"),
            id("scene-display-shadow-status"),
        ];
        let root = template.take_root();
        (
            root,
            Self {
                template,
                panel,
                preset,
                shading,
                lighting,
                exposure,
                studio_intensity,
                environment,
                environment_intensity,
                rotation,
                background,
                shadows,
                quality,
                status,
                shadow_status,
            },
        )
    }

    pub fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    /// 用于跨 crate Workbench 集成测试的稳定控件身份。
    pub fn test_ids(&self) -> [(&'static str, WidgetId); 12] {
        [
            ("panel", self.panel),
            ("preset", self.preset),
            ("shading", self.shading),
            ("lighting", self.lighting),
            ("exposure", self.exposure),
            ("studio_intensity", self.studio_intensity),
            ("environment", self.environment),
            ("environment_intensity", self.environment_intensity),
            ("rotation", self.rotation),
            ("background", self.background),
            ("shadows", self.shadows),
            ("quality", self.quality),
        ]
    }
    pub fn action(&self, action: &UiAction) -> Option<Result<DisplayIntent, String>> {
        let id = action.source;
        if action.kind == UiActionKind::SelectionChanged {
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return None;
            };
            let intent = if id == self.preset {
                match key.as_str() {
                    "fast" => DisplayIntent::Preset(DisplayPreset::EditFast),
                    "preview" => DisplayIntent::Preset(DisplayPreset::EditPreview),
                    "studio" => DisplayIntent::Preset(DisplayPreset::AssetStudio),
                    "studio-high" => DisplayIntent::HighStudio,
                    _ => return None,
                }
            } else if id == self.shading {
                DisplayIntent::Shading(match key.as_str() {
                    "flat" => ShadingMode::FlatColor,
                    "texture" => ShadingMode::UnlitTextured,
                    "pbr" => ShadingMode::SceneLit,
                    _ => return Some(Err("未知着色方式".into())),
                })
            } else if id == self.lighting {
                DisplayIntent::Lighting(match key.as_str() {
                    "scene" => LightingSource::Scene,
                    "studio" => LightingSource::StudioLights,
                    "none" => LightingSource::None,
                    _ => return Some(Err("未知光源方式".into())),
                })
            } else if id == self.quality {
                DisplayIntent::Quality(match key.as_str() {
                    "low" => QualityProfile::Low,
                    "balanced" => QualityProfile::Balanced,
                    "high" => QualityProfile::High,
                    _ => return Some(Err("未知质量档位".into())),
                })
            } else {
                return None;
            };
            Some(Ok(intent))
        } else if matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
        ) {
            match action.value {
                UiActionValue::Bool(value) if action.kind == UiActionKind::ValueChanged => {
                    Some(Ok(if id == self.environment {
                        DisplayIntent::Environment(value)
                    } else if id == self.background {
                        DisplayIntent::Background(value)
                    } else if id == self.shadows {
                        DisplayIntent::Shadows(value)
                    } else {
                        return None;
                    }))
                }
                UiActionValue::Number(value) => {
                    let value = value as f32;
                    Some(Ok(if id == self.exposure {
                        DisplayIntent::ExposureEv(value)
                    } else if id == self.studio_intensity {
                        DisplayIntent::StudioIntensity(value)
                    } else if id == self.environment_intensity {
                        DisplayIntent::EnvironmentIntensity(value)
                    } else if id == self.rotation {
                        DisplayIntent::EnvironmentRotationDegrees(value)
                    } else {
                        return None;
                    }))
                }
                _ => None,
            }
        } else {
            None
        }
    }
    pub fn sync(
        &self,
        ui: &mut DeclarativeUi,
        request: DisplayRequest,
        shadow: Option<DirectionalShadowStatus>,
        point_lights: u32,
        preparing: bool,
    ) {
        let lit = request.shading == ShadingMode::SceneLit;
        let presets = [
            ("fast", DisplayPreset::EditFast),
            ("preview", DisplayPreset::EditPreview),
            ("studio", DisplayPreset::AssetStudio),
        ];
        let preset = if request == high_studio() {
            "studio-high"
        } else {
            presets
                .into_iter()
                .find(|(_, p)| DisplayRequest::preset(*p, ViewPurpose::SceneEdit) == request)
                .map_or("custom", |(key, _)| key)
        };
        for (id, value, enabled) in [
            (self.preset, preset, true),
            (
                self.shading,
                match request.shading {
                    ShadingMode::FlatColor => "flat",
                    ShadingMode::UnlitTextured => "texture",
                    ShadingMode::SceneLit => "pbr",
                },
                true,
            ),
            (
                self.lighting,
                match request.lighting {
                    LightingSource::Scene => "scene",
                    LightingSource::StudioLights => "studio",
                    LightingSource::None => "none",
                },
                lit,
            ),
            (
                self.quality,
                match request.quality {
                    QualityProfile::Low => "low",
                    QualityProfile::Balanced => "balanced",
                    QualityProfile::High => "high",
                },
                true,
            ),
        ] {
            let changed = ui
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    let control = w.as_any().downcast_ref::<eui::Select>().unwrap();
                    // custom 预设是禁用的展示选项；
                    // 比较 set_value 实际可安装的选择。
                    let selected = control
                        .options()
                        .iter()
                        .any(|option| option.value() == value && !option.is_disabled())
                        .then_some(value);
                    control.value() != selected || control.is_enabled() != enabled
                })
                .unwrap_or(false);
            if !changed {
                continue;
            }
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let control = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                    control.set_value(Some(value));
                    control.set_enabled(enabled);
                });
        }
        for (id, value, enabled) in [
            (self.exposure, request.exposure.log2() as f64, lit),
            (
                self.studio_intensity,
                request.studio_light_intensity as f64,
                lit && request.lighting == LightingSource::StudioLights,
            ),
            (
                self.environment_intensity,
                request.environment_intensity as f64,
                lit && request.studio_ibl,
            ),
            (
                self.rotation,
                request
                    .environment_rotation_radians
                    .to_degrees()
                    .rem_euclid(360.) as f64,
                lit && request.studio_ibl,
            ),
        ] {
            let changed = ui
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    let control = w.as_any().downcast_ref::<eui::InputNumber>().unwrap();
                    (control.value() - control.normalize_value(value)).abs() > f64::EPSILON
                        || control.is_enabled() != enabled
                })
                .unwrap_or(false);
            if !changed {
                continue;
            }
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let control = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                    control.set_value(value);
                    control.set_enabled(enabled);
                });
        }
        for (id, value, enabled) in [
            (self.environment, request.studio_ibl, lit),
            (
                self.background,
                request.environment_background,
                lit && request.studio_ibl,
            ),
            (self.shadows, request.shadows, lit),
        ] {
            let changed = ui
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    let control = w.as_any().downcast_ref::<eui::Checkbox>().unwrap();
                    control.is_checked() != value || control.is_enabled() != enabled
                })
                .unwrap_or(false);
            if !changed {
                continue;
            }
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let control = w.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                    control.set_checked(value);
                    control.set_enabled(enabled);
                });
        }
        let text = if preparing {
            "正在准备显示资源 · 保留原画面"
        } else {
            "仅此视图 · 不改变播放状态"
        };
        let shadow = shadow_label(shadow, point_lights, preparing);
        for (id, text) in [(self.status, text), (self.shadow_status, shadow.as_str())] {
            let changed = ui
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    w.as_any().downcast_ref::<eui::Label>().unwrap().text() != text
                })
                .unwrap_or(false);
            if changed {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .unwrap()
                            .set_text(text);
                    });
            }
        }
    }
}
fn shadow_label(
    status: Option<DirectionalShadowStatus>,
    point_lights: u32,
    preparing: bool,
) -> String {
    if preparing {
        return "阴影：等待显示资源".into();
    }
    if point_lights > 0 {
        return match status {
            Some(DirectionalShadowStatus::Active { resolution }) => {
                format!("方向光 {resolution} · 火焰 {point_lights} 盏")
            }
            Some(DirectionalShadowStatus::EnvironmentVisibility { .. }) => {
                format!("环境遮蔽 · 火焰 {point_lights} 盏")
            }
            _ => format!("火焰阴影 · {point_lights} 盏"),
        };
    }
    match status {
        None => "阴影：等待首帧".into(),
        Some(DirectionalShadowStatus::Disabled) => "阴影：已关闭".into(),
        Some(DirectionalShadowStatus::Active { resolution }) => {
            format!("阴影：已启用 · {resolution}")
        }
        Some(DirectionalShadowStatus::EnvironmentVisibility { resolution }) => {
            format!("阴影：环境遮蔽 · {resolution}")
        }
        Some(DirectionalShadowStatus::NoDirectionalLight) => "阴影：无方向光 · 可选工作室".into(),
        Some(DirectionalShadowStatus::NoCasters) => "阴影：没有投影物体".into(),
        Some(DirectionalShadowStatus::NoReceivers) => "阴影：没有接收物体".into(),
        Some(DirectionalShadowStatus::Budget) => "阴影：预算不足，保留基础画面".into(),
        Some(DirectionalShadowStatus::DeviceLimits) => "阴影：设备限制".into(),
        Some(DirectionalShadowStatus::BoundsBudget) => "阴影：包围盒计算超限".into(),
        Some(DirectionalShadowStatus::InvalidBounds) => "阴影：包围盒不可用".into(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use eui::Widget;
    #[test]
    fn unchanged_projection_stays_clean_and_changed_or_rejected_values_reconcile() {
        let (root, controls) = DisplayControls::new();
        let mut ui = DeclarativeUi::new_with_theme(
            "<OverlayPanel id=\"fixture\"/>",
            "",
            &WidgetFactoryRegistry::new(),
            Default::default(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let parent = ui.output().id("fixture").unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(parent, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::OverlayPanel>()
                .unwrap()
                .add_child(root, Default::default())
                .unwrap();
        });
        let size = math::Vec2::new(600., 800.);
        let request = DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::SceneEdit);
        controls.sync(&mut ui, request, None, 0, false);
        for _ in 0..3 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        for _ in 0..8 {
            controls.sync(&mut ui, request, None, 0, false);
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert!(!frame.mesh_changed);
            assert_eq!(frame.timings.layout_passes, 0);
        }
        let changed = DisplayIntent::ExposureEv(1.5).apply(request).unwrap();
        controls.sync(
            &mut ui,
            changed,
            Some(DirectionalShadowStatus::NoCasters),
            0,
            true,
        );
        assert_eq!(
            ui.runtime().scene().with_widget(controls.exposure, |w| {
                w.as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value()
            }),
            Some(1.5)
        );
        assert_eq!(
            ui.runtime().scene().with_widget(controls.status, |w| {
                w.as_any()
                    .downcast_ref::<eui::Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            }),
            Some("正在准备显示资源 · 保留原画面".into())
        );
        // 即使请求未变化，被拒绝的本地选择仍须恢复。
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(controls.shading, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Select>()
                    .unwrap()
                    .set_value(Some("flat"));
            });
        controls.sync(
            &mut ui,
            changed,
            Some(DirectionalShadowStatus::NoCasters),
            0,
            false,
        );
        assert_eq!(
            ui.runtime().scene().with_widget(controls.shading, |w| {
                w.as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .map(str::to_owned)
            }),
            Some(Some("pbr".into()))
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(controls.shadow_status, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Label>()
                        .unwrap()
                        .text()
                        .to_owned()
                }),
            Some("阴影：没有投影物体".into())
        );
        // 曝光不匹配任何预设时，预设选择器保持空值，
        // 不能每帧尝试安装禁用的 custom 选项。
        for _ in 0..3 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        for _ in 0..8 {
            controls.sync(
                &mut ui,
                changed,
                Some(DirectionalShadowStatus::NoCasters),
                0,
                false,
            );
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert!(!frame.mesh_changed);
            assert_eq!(frame.timings.layout_passes, 0);
        }
    }
    #[test]
    fn intents_are_independent_view_requests_and_keep_scene_lights_explicit() {
        let initial = DisplayRequest::preset(DisplayPreset::EditPreview, ViewPurpose::SceneEdit);
        assert_eq!(initial.lighting, LightingSource::Scene);
        assert!(!initial.studio_ibl);
        let studio = DisplayIntent::Lighting(LightingSource::StudioLights)
            .apply(initial)
            .unwrap();
        let exposed = DisplayIntent::ExposureEv(2.).apply(studio).unwrap();
        assert_eq!(exposed.exposure, 4.);
        assert_eq!(exposed.purpose, ViewPurpose::SceneEdit);
        let environment = DisplayIntent::Environment(true).apply(exposed).unwrap();
        let environment = DisplayIntent::EnvironmentRotationDegrees(90.)
            .apply(environment)
            .unwrap();
        let plan = ResolvedRenderPlan::resolve(environment, Default::default(), Default::default())
            .unwrap();
        assert_eq!(
            plan.actual.environment_rotation_radians,
            std::f32::consts::FRAC_PI_2
        );
        assert!(plan.demand.pbr_maps);
        assert!(DisplayIntent::ExposureEv(f32::NAN).apply(initial).is_err());
        assert!(
            DisplayIntent::EnvironmentIntensity(17.)
                .apply(initial)
                .is_err()
        );
        assert!(DisplayIntent::StudioIntensity(-1.).apply(initial).is_err());
    }
    #[test]
    fn only_the_explicit_high_studio_preset_switches_the_lighting_rig() {
        let initial = DisplayRequest::preset(DisplayPreset::EditPreview, ViewPurpose::SceneEdit);
        let high = DisplayIntent::Quality(QualityProfile::High)
            .apply(initial)
            .unwrap();
        assert_eq!(
            high,
            DisplayRequest {
                quality: QualityProfile::High,
                ..initial
            }
        );
        assert_eq!(high.lighting, LightingSource::Scene);
        assert!(!high.studio_ibl);
        let (_panel, controls) = DisplayControls::new();
        let action = UiAction::new(controls.preset, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 3,
                key: Some(UiSelectionKey::Text("studio-high".into())),
            },
        );
        let studio = controls
            .action(&action)
            .unwrap()
            .unwrap()
            .apply(initial)
            .unwrap();
        assert_eq!(studio.quality, QualityProfile::High);
        assert_eq!(studio.shading, ShadingMode::SceneLit);
        assert_eq!(studio.lighting, LightingSource::StudioLights);
        assert!(studio.studio_ibl && studio.shadows);
        assert!(!studio.environment_background);
        assert_eq!(
            DisplayIntent::Preset(DisplayPreset::EditPreview)
                .apply(studio)
                .unwrap(),
            initial
        );
    }
    #[test]
    fn controls_emit_semantic_intents_and_collapse_without_hiding_state() {
        let (panel, controls) = DisplayControls::new();
        let action = UiAction::new(controls.lighting, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("studio".into())),
            },
        );
        assert_eq!(
            controls.action(&action).unwrap().unwrap(),
            DisplayIntent::Lighting(LightingSource::StudioLights)
        );
        let action = UiAction::new(controls.exposure, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Number(1.5));
        assert_eq!(
            controls.action(&action).unwrap().unwrap(),
            DisplayIntent::ExposureEv(1.5)
        );
        let unrelated = UiAction::new(WidgetId::new_v4(), UiActionKind::ValueChanged)
            .with_value(UiActionValue::Bool(true));
        assert!(controls.action(&unrelated).is_none());
        let mut scene = eui::UiScene::from_boxed(panel);
        scene.set_motion_theme(eui::MotionTheme {
            reduced_motion: true,
            ..Default::default()
        });
        let collapse = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<eui::Collapse>()
            .unwrap();
        assert!(collapse.items()[0].is_expanded());
        scene.update(
            math::Vec2::new(400., 800.),
            eui::UiInput {
                delta_seconds: 1.,
                ..Default::default()
            },
        );
        let collapse = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<eui::Collapse>()
            .unwrap();
        assert!(
            collapse.preferred_size().y <= 300.,
            "expanded settings must remain scrollable in a small scene viewport"
        );
        assert!(collapse.set_expanded("display", false));
        assert!(!collapse.items()[0].is_expanded());
    }
    #[test]
    fn status_reports_actual_shadow_outcome_and_no_speculative_feature() {
        assert_eq!(
            shadow_label(Some(DirectionalShadowStatus::NoDirectionalLight), 2, false),
            "火焰阴影 · 2 盏"
        );
        assert_eq!(
            shadow_label(
                Some(DirectionalShadowStatus::Active { resolution: 2048 }),
                1,
                false
            ),
            "方向光 2048 · 火焰 1 盏"
        );
        assert!(!shadow_label(None, 2, true).contains("火焰"));
        assert!(
            shadow_label(Some(DirectionalShadowStatus::NoDirectionalLight), 0, false)
                .contains("无方向光")
        );
        assert!(shadow_label(Some(DirectionalShadowStatus::Budget), 0, false).contains("预算不足"));
        assert!(!shadow_label(None, 0, false).contains("已启用"));
    }
}
