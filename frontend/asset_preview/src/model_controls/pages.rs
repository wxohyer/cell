//! Native EUI composition for each model control page.
use super::*;
use cell_3d::asset::TextureUsage;
use eui::BoundedSemanticsWidget;
use eui::{
    Align, Button, Checkbox, Collapse, CollapseItem, ColorPicker, ExternalImage, FontWeight, HBox,
    Image, ImageDrawType, ImageFit, LinearSlot, OverlayPanel, OverlaySlot, ProgressBar, Select,
    SizeBox, VBox,
    layout::LinearDistribution,
    widgets::{Typography, TypographyEllipsis},
};

// Stable preview IDs are shared with model.preview.control. Slot 6 is local HDR.
const LIGHTS: [(&str, &str); 14] = [
    ("柔光三点", "宽幅主光与冷色补光，显出结构层次"),
    ("蝴蝶光", "上下柔光包围，适合陶瓷与柔和曲面"),
    ("冷暖轮廓", "琥珀与蓝色逆光，勾勒剪影"),
    ("阴天柔光", "大面积漫射天光，弱化硬阴影"),
    ("日出", "低角度暖光与冷色天空"),
    ("天窗", "顶部窗光与室内反射，突出体积"),
    ("自定义全景", "使用本地 HDR 或 EXR 环境"),
    ("金属条光", "窄长高光，适合拉丝金属与倒角"),
    ("高调白棚", "四面柔光，适合浅色产品展示"),
    ("伦勃朗", "斜上方暖光，保留深色阴影"),
    ("林间晨光", "松林漫射与斑驳日光，适合自然材质"),
    ("水城暮色", "暖色夕阳与冷色水面，拉开金属明暗"),
    ("纱帘日光", "室内侧窗与柔和反射，适合家具和瓷器"),
    ("程序化天空", "调节太阳与大气，旋转环境改变光线方位"),
];

pub(super) type Bindings = Vec<(WidgetId, Binding)>;
pub(super) struct Page<'a> {
    state: &'a ModelControlState,
    data: &'a ModelControlDetails,
    art: &'a Art,
    bindings: &'a mut Bindings,
    body: VBox,
    groups: Collapse,
    expansion: &'a BTreeMap<String, bool>,
}

fn label(text: impl Into<String>, size: f32, semibold: bool) -> Label {
    let mut label = Label::new(text);
    let style = label.style_mut();
    style.font_size = size;
    style.line_height = 1.35;
    style.padding = Vec2::ZERO;
    if semibold {
        style.font_weight = FontWeight::SEMIBOLD;
    }
    label
}

fn sized(widget: impl Widget + 'static, width: Option<f32>, height: f32) -> SizeBox {
    let mut wrapper = SizeBox::new().with_child(widget);
    wrapper.set_padding(Vec2::ZERO);
    wrapper.set_width(width);
    wrapper.set_height(Some(height));
    wrapper
}

fn block(column: &mut VBox, widget: impl Widget + 'static, height: f32) {
    column
        .add_child_with_slot(
            Box::new(sized(widget, None, height)),
            LinearSlot {
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("valid vertical row");
}

fn flexible(row: &mut HBox, widget: impl Widget + 'static, height: f32) {
    row.add_child_with_slot(
        Box::new(sized(widget, None, height)),
        LinearSlot {
            grow: 1.,
            cross_align: Align::Center,
            ..Default::default()
        },
    )
    .expect("valid flexible column");
}

fn texture_name(text: &str) -> Typography {
    let mut name = Typography::text(text);
    name.set_ellipsis(Some(TypographyEllipsis::default()));
    let style = name.style_mut();
    style.font_size = 12.;
    style.line_height = 1.3;
    style.inline_padding = Vec2::ZERO;
    name
}

fn field_label(title: &str) -> HBox {
    field_row(label(title, 12., false))
}

fn field_row(caption: Label) -> HBox {
    let mut row = HBox::new();
    row.set_padding(Vec2::ZERO);
    row.set_spacing(5.);
    row.push(sized(caption, Some(84.), 26.));
    row
}

fn button(text: impl Into<String>, selected: bool) -> Button {
    let mut b = Button::new(text);
    let style = b.style_mut();
    style.font_size = 12.;
    style.padding = Vec2::new(4., 2.);
    style.min_size = Vec2::new(0., 24.);
    set_button_selected(&mut b, selected);
    b
}

pub(super) fn set_button_selected(b: &mut Button, selected: bool) {
    let style = b.style_mut();
    if selected {
        style.normal.background = Color32::from_rgb(48, 73, 67);
        style.normal.border_color = Some(Color32::from_rgb(117, 175, 152));
        style.normal.text_color = Color32::from_rgb(206, 243, 224);
    } else {
        style.normal = eui::ButtonStyle::default().normal;
    }
}

pub(super) fn clip_playing(details: &ModelControlDetails, index: usize) -> bool {
    details.active_clip == Some(index) && details.playing
}

pub(super) fn set_clip_play_button(button: &mut Button, name: &str, playing: bool) {
    let (verb, icon) = if playing {
        ("暂停", "cell/actions/pause")
    } else {
        ("播放", "cell/actions/play")
    };
    button.set_icon_ref(Some(IconRef::from_static(icon)));
    button.set_semantics_label(Some(format!("{verb} {name}")));
}

pub(super) fn sync_trace_button(
    button: &mut Button,
    action: ModelControlAction,
    details: &ModelControlDetails,
) {
    match action {
        ModelControlAction::TracePause => {
            button.set_label(if details.trace_paused {
                "恢复采样"
            } else {
                "暂停采样"
            });
            button.set_enabled(details.trace_preview && !details.trace_cancelled);
        }
        ModelControlAction::TraceCancel => {
            button.set_label(if details.trace_cancelled {
                "重新采样"
            } else {
                "取消采样"
            });
            button.set_enabled(details.trace_preview);
        }
        _ => unreachable!(),
    }
}

fn clip_duration(details: &ModelControlDetails) -> f64 {
    details
        .active_clip
        .and_then(|index| details.clips.get(index))
        .map_or(0., |clip| clip.1)
}

pub(super) fn clip_progress(details: &ModelControlDetails) -> f32 {
    let duration = clip_duration(details);
    if duration > 0. {
        (details.clip_time / duration).clamp(0., 1.) as f32
    } else {
        0.
    }
}

pub(super) fn clip_time_label(details: &ModelControlDetails) -> String {
    format!("{:.2} / {:.2} s", details.clip_time, clip_duration(details))
}

pub(super) fn trace_samples_label((completed, target): (u32, u32)) -> String {
    format!("{completed} / {target} SPP")
}

pub(super) fn trace_size_label(size: Option<[u32; 2]>) -> String {
    match size {
        Some([width, height]) => format!("{width} × {height} px"),
        None => "—".into(),
    }
}

pub(super) fn clip_speed_index(details: &ModelControlDetails) -> usize {
    SPEEDS
        .iter()
        .position(|&speed| speed == details.speed)
        .unwrap_or(2)
}

fn inspector_groups() -> Collapse {
    let theme = eui::Theme::default();
    let mut groups = Collapse::new();
    groups.set_bordered(false);
    let style = groups.style_mut();
    style.min_width = 0.;
    style.header_height = 30.;
    style.header_padding = Vec2::new(10., 6.);
    style.body_padding = Vec2::new(12., 6.);
    style.font_size = 12.;
    style.arrow_size = 10.;
    style.arrow_stroke_width = 1.;
    style.corner_radii = math::CornerRadii::ZERO;
    style.border_width = 0.;
    style.background = Color32::transparent();
    style.header_background = theme.palette.field;
    style.header_hover_background = theme.palette.elevated;
    style.body_background = Color32::transparent();
    groups
}

impl<'a> Page<'a> {
    pub(super) fn build(
        state: &'a ModelControlState,
        data: &'a ModelControlDetails,
        art: &'a Art,
        bindings: &'a mut Bindings,
        expansion: &'a BTreeMap<String, bool>,
    ) -> (WidgetRef, WidgetId) {
        let mut body = VBox::new();
        body.set_padding(Vec2::ZERO);
        body.set_spacing(0.);
        if state.tab != ControlTab::Light {
            let mut title = label(state.tab.labels().1, 12., false);
            title.style_mut().padding.x = 12.;
            title.style_mut().text_color = eui::Theme::default().palette.muted;
            block(&mut body, title, 30.);
        }
        let mut page = Self {
            state,
            data,
            art,
            bindings,
            body,
            groups: inspector_groups(),
            expansion,
        };
        match state.tab {
            ControlTab::Light => page.lighting(),
            ControlTab::Material => page.material(),
            ControlTab::Stage => page.stage(),
            ControlTab::Camera => page.camera(),
            ControlTab::Animation => page.animation(),
            ControlTab::Ray => page.trace(),
        }
        let groups = page.groups.id();
        page.body
            .add_child_with_slot(
                Box::new(page.groups),
                LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("valid model inspector");
        (Box::new(page.body), groups)
    }

    fn note(&mut self, text: impl Into<String>) {
        block(&mut self.body, label(text, 12., false), 23.);
    }

    fn command(
        &mut self,
        text: &str,
        icon: Option<&'static str>,
        selected: bool,
        action: ModelControlAction,
    ) -> Button {
        let mut b = button(text, selected);
        if let Some(icon) = icon {
            b = b.with_icon_ref(IconRef::from_static(icon));
        }
        self.bindings.push((b.id(), Binding::Button(action)));
        b
    }

    fn scalar(
        &mut self,
        title: &str,
        kind: Scalar,
        range: (f32, f32),
        step: f32,
        format: &str,
        with_slider: bool,
    ) {
        let val = kind.read(self.state, self.data);
        let mut caption = label(title, 12., false);
        let accessible_label = caption.field_label();
        let mut row = field_row(caption);
        if with_slider {
            let mut slider = Slider::new(range.0, range.1);
            slider.set_step(Some(step));
            slider.set_value(val);
            slider.style_mut().preferred_size = Vec2::new(80., 26.);
            self.bindings.push((slider.id(), Binding::Scalar(kind)));
            flexible(&mut row, slider, 26.);
        }
        let mut number = InputNumber::new();
        number.set_field_label(accessible_label);
        number.set_bounds(Some(range.0.into()), Some(range.1.into()));
        number.set_step(step.into());
        number.set_format(format);
        number.set_value(val.into());
        let width = if with_slider { 66. } else { 90. };
        let style = number.style_mut();
        style.size = Vec2::new(width, 26.);
        style.font_size = 12.;
        style.spinner_width = 12.;
        self.bindings.push((number.id(), Binding::Scalar(kind)));
        row.push(sized(number, Some(width), 26.));
        block(&mut self.body, row, 28.);
    }

    fn select(&mut self, title: &str, choices: &[&str], index: usize, binding: Binding) {
        let mut caption = label(title, 12., false);
        let accessible_label = caption.field_label();
        let mut row = field_row(caption);
        let mut select = Select::new(choices.iter().map(|s| s.to_string()).collect());
        select.set_field_label(accessible_label);
        select.set_selected(Some(index));
        let style = select.style_mut();
        style.size = Vec2::new(190., 26.);
        style.popup_width = 190.;
        style.font_size = 12.;
        style.padding = Vec2::new(5., 2.);
        self.bindings.push((select.id(), binding));
        flexible(&mut row, select, 26.);
        block(&mut self.body, row, 28.);
    }

    fn preset_row<const N: usize>(&mut self, labels: [&str; N], start: usize, stage: bool) {
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(5.);
        for (i, name) in labels.into_iter().enumerate() {
            let index = start + i;
            let (source, selected, action) = if stage {
                (
                    self.art.stages[i],
                    self.state.stage == i,
                    ModelControlAction::Stage(i),
                )
            } else {
                (
                    self.art.lights.get(&index).copied(),
                    self.state.light == index,
                    ModelControlAction::Light(index),
                )
            };
            let mut card = VBox::new();
            card.set_padding(Vec2::ZERO);
            card.set_spacing(0.);
            let mut image = Image::new(source);
            image.style_mut().draw = ImageDrawType::Simple(if stage {
                ImageFit::Contain
            } else {
                ImageFit::Cover
            });
            image.style_mut().background = Some(Color32::from_rgb(48, 57, 53));
            image.style_mut().desired_size = Some(Vec2::new(512., 51.));
            block(&mut card, image, 51.);
            let mut caption = label(name, 11., false);
            caption.style_mut().padding = Vec2::new(4., 2.);
            if !stage {
                let style = caption.style_mut();
                style.text_align = eui::widgets::HorizontalAlignment::Center;
                style.font_weight = FontWeight::SEMIBOLD;
                style.background = Some(if selected {
                    Color32::from_rgb(68, 52, 34)
                } else {
                    Color32::from_rgb(29, 36, 46)
                });
                style.text_color = if selected {
                    Color32::from_rgb(255, 221, 167)
                } else {
                    Color32::from_rgb(214, 222, 232)
                };
            }
            block(&mut card, caption, 21.);
            let mut overlay = OverlayPanel::new();
            let fill = OverlaySlot {
                horizontal: Align::Stretch,
                vertical: Align::Stretch,
                ..Default::default()
            };
            overlay.push(card, fill).expect("card background");
            let mut hit = self.command("", None, false, action);
            hit.set_semantics_label(Some(name.to_owned()));
            let style = hit.style_mut();
            style.normal.background = Color32::transparent();
            style.normal.border_color = Some(if selected {
                Color32::from_rgb(134, 200, 172)
            } else {
                Color32::from_rgb(68, 77, 72)
            });
            style.border_width = if selected { 2. } else { 1. };
            style.hover.background = Color32::from_rgba_unmultiplied(128, 180, 150, 25);
            style.pressed.background = Color32::from_rgba_unmultiplied(128, 180, 150, 48);
            style.focus.background = Color32::transparent();
            style.shadow = None;
            if !stage {
                let gold = Color32::from_rgb(237, 184, 110);
                let border = if selected {
                    gold
                } else {
                    Color32::from_rgb(55, 65, 78)
                };
                style.normal.border_color = Some(border);
                style.focus.border_color = Some(border);
                style.hover.border_color = Some(gold);
                style.hover.background = Color32::from_rgba_unmultiplied(255, 222, 170, 22);
                style.pressed.background = Color32::from_rgba_unmultiplied(255, 222, 170, 44);
            }
            overlay.push(hit, fill).expect("card button");
            flexible(&mut row, overlay, 72.);
        }
        block(&mut self.body, row, 72.);
    }

    fn lighting(&mut self) {
        let (name, description) = LIGHTS[self.state.light];
        let mut summary = HBox::new();
        summary.set_padding(Vec2::new(12., 0.));
        let mut heading = label(name, 15., true);
        heading.style_mut().text_color = Color32::from_rgb(255, 218, 163);
        flexible(&mut summary, heading, 28.);
        let mut reset = self.command(
            "重置",
            Some("cell/actions/reset"),
            false,
            ModelControlAction::ResetLighting,
        );
        reset.set_semantics_label(Some("重置当前布光参数".into()));
        summary.push(sized(reset, Some(66.), 25.));
        block(&mut self.body, summary, 36.);
        let mut note = label(description, 11., false);
        note.style_mut().padding.x = 12.;
        note.style_mut().text_color = eui::Theme::default().palette.muted;
        block(&mut self.body, note, 23.);
        let names = |start: usize| -> [&str; 3] { std::array::from_fn(|i| LIGHTS[start + i].0) };
        self.group("影棚布光", true, |page| {
            page.preset_row(names(0), 0, false);
            page.preset_row(names(7), 7, false);
        });
        self.group("HDR 全景环境", true, |page| {
            page.preset_row(names(10), 10, false);
            page.preset_row(names(3), 3, false);
            page.preset_row([LIGHTS[SKY_PRESET].0], SKY_PRESET, false);
            let import = page.command(
                "导入 HDR / EXR",
                Some("cell/actions/add"),
                false,
                ModelControlAction::ImportHdr,
            );
            block(&mut page.body, import, 28.);
            if let Some(name) = &page.state.hdr_name {
                let custom = page.command(
                    name,
                    None,
                    page.state.light == 6,
                    ModelControlAction::Light(6),
                );
                block(&mut page.body, custom, 28.);
            }
            if !page.data.lighting_status.is_empty() {
                page.note(page.data.lighting_status.clone());
            }
        });
        if self.state.light == SKY_PRESET {
            self.group("太阳与大气", true, |page| {
                for field in SkyField::ALL {
                    let (label, step, format) = match field {
                        SkyField::Elevation => ("太阳高度（°）", 1., "0"),
                        SkyField::Size => ("太阳直径（°）", 0.5, "0.0"),
                        SkyField::Sun => ("太阳强度", 0.05, "0.00"),
                        SkyField::Sky => ("天空亮度", 0.05, "0.00"),
                        SkyField::Haze => ("雾霭", 0.01, "0.00"),
                        SkyField::Warmth => ("冷暖", 0.01, "0.00"),
                        SkyField::Ground => ("地面反射率", 0.01, "0.00"),
                    };
                    page.scalar(label, Scalar::Sky(field), field.range(), step, format, true);
                }
            });
        }
        self.group("光照调整", true, |page| {
            let studio = crate::model_lighting::studio_profile(page.state.light).is_some();
            page.scalar("曝光（EV）", Scalar::Exposure, (-4., 4.), 0.1, "0.0", true);
            page.scalar(
                if studio {
                    "灯组强度"
                } else {
                    "环境强度"
                },
                Scalar::Intensity,
                (0., 4.),
                0.05,
                "0.00",
                true,
            );
            if studio {
                page.scalar("辅光倍率", Scalar::StudioFill, (0., 2.), 0.05, "0.00", true);
            }
            page.scalar(
                if studio {
                    "灯组旋转（°）"
                } else {
                    "环境旋转（°）"
                },
                Scalar::Rotation,
                (-180., 180.),
                1.,
                "0",
                true,
            );
        });
    }

    fn stage(&mut self) {
        self.group("表面形状", true, |page| {
            page.preset_row(["圆形展台", "平面地面", "弧形摄影棚"], 0, true);
        });
        self.group("表面外观", true, |page| {
            let mut row = field_label("表面颜色");
            let mut color = ColorPicker::new();
            color.set_color(page.state.stage_color);
            color.set_show_alpha(false);
            color.set_show_text(true);
            page.bindings.push((color.id(), Binding::Color));
            flexible(&mut row, color, 28.);
            block(&mut page.body, row, 28.);
        });
    }

    fn material(&mut self) {
        if self.data.selection.is_empty() && self.data.materials.is_empty() {
            self.group("材质槽", true, |page| {
                page.note("在左侧层级树中选择网格以查看材质。")
            });
            return;
        }
        if !self.data.selection.is_empty() {
            let mut selection = texture_name(&self.data.selection);
            selection.style_mut().inline_padding.x = 12.;
            block(&mut self.body, selection, 22.);
        }
        let active = self
            .state
            .material_slot
            .min(self.data.materials.len().saturating_sub(1));
        let Some(material) = self.data.materials.get(active) else {
            self.group("材质槽", true, |page| {
                page.note("当前节点没有已分配的材质槽。")
            });
            return;
        };
        if let Some(id) = self.data.material_sphere {
            self.group("材质预览", true, |page| {
                let mut sphere = ExternalImage::new(id);
                sphere.set_desired_size(Some(Vec2::splat(118.)));
                sphere.set_alt(format!("{}的材质球预览", material.name));
                page.bindings.push((sphere.id(), Binding::MaterialSphere));
                let mut row = HBox::new();
                row.set_padding(Vec2::ZERO);
                row.set_distribution(LinearDistribution::Center);
                row.push(sized(sphere, Some(118.), 118.));
                block(&mut page.body, row, 118.);
            });
        }
        self.group("材质槽", true, |page| {
            for (i, material) in page.data.materials.iter().enumerate() {
                let label = format!("{:02}  {}", i + 1, material.name);
                let mut b = page.command(&label, None, i == active, ModelControlAction::Slot(i));
                b.set_semantics_label(Some(format!("{} · 槽 {}", material.name, i + 1)));
                block(&mut page.body, b, 30.);
            }
        });
        if material.asset.is_some() && material.version.is_none() {
            self.group("PBR 通道", true, |page| {
                page.note("无法读取此材质的原始绑定。")
            });
            return;
        }
        self.group("PBR 通道", true, |page| {
            for (index, map) in material.maps.iter().enumerate() {
                let optional = !matches!(
                    map.usage,
                    TextureUsage::BaseColor
                        | TextureUsage::MetallicRoughness
                        | TextureUsage::Normal
                        | TextureUsage::Occlusion
                        | TextureUsage::Emissive
                );
                if !optional || map.binding.is_some() {
                    page.material_map(index, map);
                }
            }
        });
    }

    fn material_map(&mut self, index: usize, map: &ControlMaterialMap) {
        let mut copy = VBox::new();
        copy.set_padding(Vec2::ZERO);
        copy.set_spacing(1.);
        let caption = map.factor.as_ref().map_or_else(
            || map.label().to_string(),
            |factor| format!("{} · {factor}", map.label()),
        );
        block(&mut copy, label(caption, 12., true), 17.);
        let Some(binding) = &map.binding else {
            let mut status = label("未绑定贴图", 11., false);
            status.style_mut().text_color = Color32::from_rgb(133, 160, 151);
            block(&mut copy, status, 15.);
            block(&mut self.body, copy, 34.);
            return;
        };
        block(&mut copy, texture_name(&binding.name), 16.);
        let mut metadata = label(
            format!("UV{} · {}", binding.uv_set, binding.channel_label()),
            11.,
            false,
        );
        metadata.style_mut().text_color = Color32::from_rgb(133, 166, 157);
        block(&mut copy, metadata, 16.);
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(8.);
        let height = if let Some(id) = self.data.material_maps[index] {
            let mut image = ExternalImage::new(id);
            image.set_desired_size(Some(Vec2::splat(44.)));
            image.set_alt(binding.name.clone());
            self.bindings
                .push((image.id(), Binding::MaterialMap(index)));
            row.push(sized(image, Some(44.), 44.));
            52.
        } else {
            let msg = if binding.version.is_none() {
                "原始贴图不可用"
            } else {
                "缩略图不可用"
            };
            let mut status = label(msg, 11., false);
            status.style_mut().text_color = Color32::from_rgb(193, 154, 108);
            block(&mut copy, status, 15.);
            68.
        };
        flexible(&mut row, copy, height);
        block(&mut self.body, row, height);
    }

    fn camera(&mut self) {
        self.group("观察机位", true, |page| {
            let mut views = HBox::new();
            views.set_padding(Vec2::ZERO);
            views.set_spacing(4.);
            for (i, (name, _, _)) in CAMERA_PRESETS.into_iter().enumerate() {
                let selected = camera_preset_selected(i, page.data.camera);
                let b = page.command(name, None, selected, ModelControlAction::CameraPreset(i));
                flexible(&mut views, b, 28.);
            }
            block(&mut page.body, views, 28.);
        });
        self.group("镜头", true, |page| {
            page.camera_parameter("垂直视场角（°）", CameraField::Fov, "0.0");
        });
        self.group("轨道", true, |page| {
            page.camera_parameter("方位角（°）", CameraField::Yaw, "0.0");
            page.camera_parameter("仰角（°）", CameraField::Pitch, "0.0");
            page.camera_parameter("观察距离", CameraField::Distance, "0.0000");
            page.camera_parameter("目标高度", CameraField::Height, "0.0000");
            let reset = page.command(
                "恢复默认相机",
                Some("cell/actions/reset"),
                false,
                ModelControlAction::ResetCamera,
            );
            block(&mut page.body, reset, 28.);
        });
    }

    fn group(&mut self, title: &str, expanded: bool, build: impl FnOnce(&mut Self)) {
        let mut content = VBox::new();
        content.set_padding(Vec2::ZERO);
        content.set_spacing(6.);
        let outer = std::mem::replace(&mut self.body, content);
        build(self);
        let content = std::mem::replace(&mut self.body, outer);
        let expanded = self.expansion.get(title).copied().unwrap_or(expanded);
        self.groups
            .add_item(CollapseItem::new(title, title, content).with_expanded(expanded))
            .expect("unique model inspector section");
    }

    fn camera_parameter(&mut self, title: &str, field: CameraField, format: &str) {
        let (range, step) = field.range_and_step(self.data.camera_range);
        self.scalar(title, Scalar::Camera(field), range, step, format, true);
    }

    fn animation(&mut self) {
        self.group("模型自带片段", true, |page| {
            if page.data.clips.is_empty() {
                page.note("这个模型没有动画片段。");
                return;
            }
            for (i, (name, duration)) in page.data.clips.iter().enumerate() {
                let mut select = page.command(
                    &format!("{name}    {duration:.2} s"),
                    None,
                    page.data.active_clip == Some(i),
                    ModelControlAction::SelectClip(i),
                );
                select.set_semantics_label(Some(format!("选择 {name}")));
                let mut play = page.command("", None, false, ModelControlAction::PlayClip(i));
                set_clip_play_button(&mut play, name, clip_playing(page.data, i));
                play.set_enabled(*duration > 0.);
                let mut row = HBox::new();
                row.set_padding(Vec2::ZERO);
                row.set_spacing(5.);
                flexible(&mut row, select, 34.);
                row.push(sized(play, Some(36.), 34.));
                block(&mut page.body, row, 34.);
            }
        });
        if self.data.clips.is_empty() {
            return;
        }
        self.group("播放设置", true, |page| {
            let mut time = field_label("播放进度");
            let value = label(clip_time_label(page.data), 12., false);
            page.bindings.push((value.id(), Binding::ClipTime));
            flexible(&mut time, value, 24.);
            block(&mut page.body, time, 24.);
            let mut bar = ProgressBar::new(0., 1.);
            bar.set_show_info(false);
            bar.set_animate(false);
            bar.set_value(clip_progress(page.data));
            page.bindings.push((bar.id(), Binding::ClipProgress));
            block(&mut page.body, bar, 10.);
            page.select(
                "速度",
                &["0.25×", "0.5×", "1×", "2×"],
                clip_speed_index(page.data),
                Binding::Speed,
            );
            let mut looping = Checkbox::new("循环当前片段");
            looping.set_checked(page.data.looping);
            page.bindings.push((looping.id(), Binding::Loop));
            block(&mut page.body, looping, 28.);
        });
    }

    fn trace_select(&mut self, field: TraceField) {
        let (name, choices) = field.choices();
        self.select(
            name,
            choices,
            self.state.trace_choice(field),
            Binding::Choice(field),
        );
    }

    fn trace(&mut self) {
        self.group("采样设置", true, |page| {
            page.trace_select(TraceField::Samples);
            page.scalar("最大反弹次数", Scalar::Bounces, (1., 32.), 1., "0", false);
            page.trace_select(TraceField::Scale);
            page.trace_select(TraceField::Batch);
        });
        self.group("降噪与抗噪", true, |page| {
            page.trace_select(TraceField::Denoise);
            page.scalar(
                "高光抗火萤",
                Scalar::FilterGlossy,
                (0., 1.),
                0.05,
                "2",
                false,
            );
            page.trace_select(TraceField::ClampIndirect);
            page.trace_select(TraceField::Sampling);
        });
        self.group("显示设置", true, |page| {
            page.trace_select(TraceField::Display);
        });
        self.group("采样状态", true, |page| {
            let mut row = field_label("采样进度");
            let count = label(trace_samples_label(page.data.trace_progress), 12., false);
            page.bindings.push((count.id(), Binding::TraceSamples));
            flexible(&mut row, count, 24.);
            block(&mut page.body, row, 24.);
            let (samples, target) = page.data.trace_progress;
            let mut progress = ProgressBar::new(0., target.max(1) as f32);
            progress.set_value(samples as f32);
            progress.set_show_info(false);
            progress.set_animate(false);
            progress
                .set_info_text(Some("光追采样进度".into()))
                .expect("valid progress label");
            page.bindings.push((progress.id(), Binding::TraceProgress));
            block(&mut page.body, progress, 8.);
            let status = label(&page.data.trace_status, 12., false);
            page.bindings.push((status.id(), Binding::TraceStatus));
            block(&mut page.body, status, 26.);
            let mut controls = HBox::new();
            controls.set_spacing(5.);
            for action in [
                ModelControlAction::TracePause,
                ModelControlAction::TraceCancel,
            ] {
                let mut button = page.command("", None, false, action);
                sync_trace_button(&mut button, action, page.data);
                flexible(&mut controls, button, 26.);
            }
            block(&mut page.body, controls, 26.);
            let mut row = field_label("采样分辨率");
            let size = label(trace_size_label(page.data.trace_size), 12., false);
            page.bindings.push((size.id(), Binding::TraceSize));
            flexible(&mut row, size, 24.);
            block(&mut page.body, row, 24.);
        });
        self.group("高级参数", false, |page| {
            for f in [
                TraceField::Normal,
                TraceField::Mask,
                TraceField::Diagnostic,
                TraceField::Background,
            ] {
                page.trace_select(f);
            }
        });
    }
}
