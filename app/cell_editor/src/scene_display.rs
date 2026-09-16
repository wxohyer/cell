//! Scene display controls are a projection of ScenePreview's single transient request.
//! Widgets hold no author document, undo stack, execution clock or second settings authority.
use cell_3d::display::{
    DisplayPreset, DisplayRequest, LightingSource, QualityProfile, ShadingMode, ViewPurpose,
};
use eui::{
    DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId,
    WidgetRef,
};
use math::Vec2;
use render::three_d::{DirectionalShadowStatus, ResolvedRenderPlan};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DisplayIntent {
    Preset(DisplayPreset),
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
impl DisplayIntent {
    pub fn apply(self, mut request: DisplayRequest) -> Result<DisplayRequest, String> {
        match self {
            Self::Preset(preset) => {
                request = DisplayRequest::preset(preset, ViewPurpose::SceneEdit)
            }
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
#[derive(Clone, Copy)]
pub(crate) struct DisplayControls {
    #[cfg(test)]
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
fn select(options: &[(&str, &str)]) -> eui::Select {
    let mut control = eui::Select::from_options(
        options
            .iter()
            .map(|(key, label)| {
                eui::SelectOption::new(*key, *label).with_disabled(*key == "custom")
            })
            .collect(),
    );
    control.style_mut().size = Vec2::new(158., 28.);
    control.style_mut().font_size = 11.;
    control.style_mut().popup_width = 220.;
    control
}
fn number(value: f64, min: f64, max: f64, step: f64) -> eui::InputNumber {
    let mut input = eui::InputNumber::new();
    input.set_bounds(Some(min), Some(max));
    input.set_step(step);
    input.set_value(value);
    input.style_mut().size = Vec2::new(158., 28.);
    input.style_mut().font_size = 11.;
    input
}
fn row(body: &mut eui::VBox, label: &str, control: impl Widget + 'static) -> WidgetId {
    let id = control.id();
    let mut row = eui::HBox::new();
    row.set_spacing(6.);
    let mut title = eui::Label::new(label);
    title.style_mut().font_size = 11.;
    title.style_mut().min_size = Some(Vec2::new(78., 28.));
    row.push(title);
    row.push(control);
    body.push(row);
    id
}
fn checkbox(body: &mut eui::VBox, label: &str) -> WidgetId {
    let control = eui::Checkbox::new(label);
    let id = control.id();
    body.push(control);
    id
}
impl DisplayControls {
    pub fn new() -> (WidgetRef, Self) {
        let mut body = eui::VBox::new();
        body.set_spacing(4.);
        body.set_padding(Vec2::new(2., 4.));
        let preset = row(
            &mut body,
            "预设",
            select(&[
                ("fast", "Edit Fast"),
                ("preview", "Edit Preview"),
                ("studio", "工作室预览"),
                ("custom", "自定义"),
            ]),
        );
        let shading = row(
            &mut body,
            "着色",
            select(&[
                ("flat", "纯色 · Flat Color"),
                ("texture", "无光照纹理"),
                ("pbr", "PBR 光照"),
            ]),
        );
        let lighting = row(
            &mut body,
            "直接光",
            select(&[
                ("scene", "场景灯光"),
                ("studio", "工作室灯光"),
                ("none", "关闭直接光"),
            ]),
        );
        let exposure = row(&mut body, "曝光 EV", number(0., -4., 4., 0.5));
        let studio_intensity = row(&mut body, "工作室强度", number(1., 0., 16., 0.5));
        let environment = checkbox(&mut body, "环境照明（IBL）");
        let environment_intensity = row(&mut body, "环境强度", number(1., 0., 16., 0.5));
        let rotation = row(&mut body, "环境角度 °", number(0., 0., 360., 45.));
        let background = checkbox(&mut body, "显示环境背景");
        let shadows = checkbox(&mut body, "方向光阴影");
        let quality = row(
            &mut body,
            "质量",
            select(&[
                ("low", "低 · 阴影 512"),
                ("balanced", "标准 · 阴影 1024"),
                ("high", "高 · 阴影 2048"),
            ]),
        );
        let mut text = eui::Label::new("仅此视图 · 不改变播放状态");
        text.style_mut().font_size = 11.;
        let status = text.id();
        body.push(text);
        let mut text = eui::Label::new("阴影：等待首帧");
        text.style_mut().font_size = 11.;
        let shadow_status = text.id();
        body.push(text);
        let mut scroll = eui::widgets::ScrollView::with_content(Box::new(body));
        scroll.set_allow_horizontal_scroll(false);
        scroll.set_padding(Vec2::ZERO);
        scroll.style_mut().border_width = 0.;
        scroll.style_mut().border_color = None;
        scroll.style_mut().shadow = None;
        let mut sized = eui::SizeBox::new();
        sized.set_padding(Vec2::ZERO);
        sized.set_width(Some(264.));
        sized.set_max_height(Some(220.));
        sized.set_child(Box::new(scroll));
        let mut panel = eui::Collapse::new();
        panel.set_size(eui::CollapseSize::Small);
        let mut item = eui::CollapseItem::new("display", "显示设置", sized);
        item.set_extra("仅此视图");
        panel.add_item(item).expect("single display group");
        #[cfg(test)]
        let panel_id = panel.id();
        (
            Box::new(panel),
            Self {
                #[cfg(test)]
                panel: panel_id,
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
    #[cfg(test)]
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
        } else if action.kind == UiActionKind::ValueChanged {
            match action.value {
                UiActionValue::Bool(value) => Some(Ok(if id == self.environment {
                    DisplayIntent::Environment(value)
                } else if id == self.background {
                    DisplayIntent::Background(value)
                } else if id == self.shadows {
                    DisplayIntent::Shadows(value)
                } else {
                    return None;
                })),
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
        preparing: bool,
    ) {
        let lit = request.shading == ShadingMode::SceneLit;
        let presets = [
            ("fast", DisplayPreset::EditFast),
            ("preview", DisplayPreset::EditPreview),
            ("studio", DisplayPreset::AssetStudio),
        ];
        let preset = presets
            .into_iter()
            .find(|(_, p)| DisplayRequest::preset(*p, ViewPurpose::SceneEdit) == request)
            .map_or("custom", |(key, _)| key);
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
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(text)
            });
        let status = shadow_label(shadow, preparing);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.shadow_status, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(status)
            });
    }
}
fn shadow_label(status: Option<DirectionalShadowStatus>, preparing: bool) -> String {
    if preparing {
        return "阴影：等待显示资源".into();
    }
    match status {
        None => "阴影：等待首帧".into(),
        Some(DirectionalShadowStatus::Disabled) => "阴影：已关闭".into(),
        Some(DirectionalShadowStatus::Active { resolution }) => {
            format!("阴影：已启用 · {resolution}")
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
    fn controls_emit_semantic_intents_and_collapse_without_hiding_state() {
        let (mut panel, controls) = DisplayControls::new();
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
        let collapse = panel.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
        assert!(!collapse.items()[0].is_expanded());
        assert!(collapse.set_expanded("display", true));
        assert!(collapse.items()[0].is_expanded());
        collapse.update_frame(
            1.,
            eui::MotionTheme {
                reduced_motion: true,
                ..Default::default()
            },
        );
        assert!(
            collapse.preferred_size().y <= 300.,
            "expanded settings must remain scrollable in a small scene viewport"
        );
        assert!(collapse.set_expanded("display", false));
        assert!(!collapse.items()[0].is_expanded());
    }
    #[test]
    fn status_reports_actual_shadow_outcome_and_no_speculative_feature() {
        assert!(
            shadow_label(Some(DirectionalShadowStatus::NoDirectionalLight), false)
                .contains("无方向光")
        );
        assert!(shadow_label(Some(DirectionalShadowStatus::Budget), false).contains("预算不足"));
        assert!(!shadow_label(None, false).contains("已启用"));
    }
}
