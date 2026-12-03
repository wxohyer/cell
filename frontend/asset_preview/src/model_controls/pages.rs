//! Native EUI composition for each model control page.
use super::*;
use cell_3d::asset::TextureUsage;
use eui::{
    Align, Button, Checkbox, Collapse, CollapseItem, ColorPicker, Divider, DividerOrientation,
    ExternalImage, FontRole, FontWeight, HBox, Image, ImageDrawType, ImageFit, LinearSlot,
    OverlayPanel, OverlaySlot, ProgressBar, Select, SizeBox, VBox,
    layout::LinearDistribution,
    widgets::{Typography, TypographyEllipsis},
};

pub(super) type Bindings = Vec<(WidgetId, Binding)>;
pub(super) struct Page<'a> {
    state: &'a ModelControlState,
    data: &'a ModelControlDetails,
    art: &'a Art,
    bindings: &'a mut Bindings,
    body: VBox,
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

impl<'a> Page<'a> {
    pub(super) fn build(
        state: &'a ModelControlState,
        data: &'a ModelControlDetails,
        art: &'a Art,
        bindings: &'a mut Bindings,
    ) -> WidgetRef {
        let mut body = VBox::new();
        if state.tab == ControlTab::Camera {
            body.set_padding(Vec2::ZERO);
            body.set_spacing(0.);
            let mut title = label(state.tab.labels().2, 12., false);
            title.style_mut().padding.x = 12.;
            title.style_mut().text_color = eui::Theme::default().palette.muted;
            block(&mut body, title, 30.);
        } else {
            body.set_padding(Vec2::new(12., 14.));
            body.set_spacing(6.);
            let (_, english, title) = state.tab.labels();
            let mut eyebrow = label(english, 10., true);
            eyebrow.style_mut().font_role = FontRole::Code;
            eyebrow.style_mut().text_color = Color32::from_rgb(133, 166, 157);
            block(&mut body, eyebrow, 14.);
            block(&mut body, label(title, 19., true), 32.);
        }
        let mut page = Self {
            state,
            data,
            art,
            bindings,
            body,
        };
        match state.tab {
            ControlTab::Light => page.lighting(),
            ControlTab::Material => page.material(),
            ControlTab::Stage => page.stage(),
            ControlTab::Camera => page.camera(),
            ControlTab::Animation => page.animation(),
            ControlTab::Ray => page.trace(),
        }
        Box::new(page.body)
    }

    fn section(&mut self, title: &str) {
        block(&mut self.body, label(title, 13., true), 24.);
    }
    fn note(&mut self, text: impl Into<String>) {
        block(&mut self.body, label(text, 12., false), 23.);
    }
    fn rule(&mut self) {
        block(
            &mut self.body,
            Divider::new(DividerOrientation::Horizontal),
            10.,
        );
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

    fn preset_row(&mut self, labels: [&str; 3], start: usize, stage: bool) {
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(5.);
        for (i, name) in labels.into_iter().enumerate() {
            let index = start + i;
            let (art_index, selected, action) = if stage {
                (6 + i, self.state.stage == i, ModelControlAction::Stage(i))
            } else {
                (
                    index,
                    self.state.light == index,
                    ModelControlAction::Light(index),
                )
            };
            let mut card = VBox::new();
            card.set_padding(Vec2::ZERO);
            card.set_spacing(0.);
            let mut image = Image::new(self.art.presets.get(art_index).copied().flatten());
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
            overlay.push(hit, fill).expect("card button");
            flexible(&mut row, overlay, 72.);
        }
        block(&mut self.body, row, 72.);
    }

    fn lighting(&mut self) {
        self.section("工作室布光");
        self.preset_row(["三点布光", "蝴蝶光", "轮廓光"], 0, false);
        self.section("程序化 HDR 环境");
        self.preset_row(["阴天柔光", "日出", "天窗"], 3, false);
        let import = self.command(
            "导入 HDR 全景图",
            Some("cell/actions/add"),
            false,
            ModelControlAction::ImportHdr,
        );
        block(&mut self.body, import, 28.);
        if let Some(name) = &self.state.hdr_name {
            let custom = self.command(
                name,
                None,
                self.state.light == 6,
                ModelControlAction::Light(6),
            );
            block(&mut self.body, custom, 28.);
        }
        self.rule();
        if !self.data.lighting_status.is_empty() {
            self.note(self.data.lighting_status.clone());
        }
        self.section("光照调整");
        self.scalar("曝光（EV）", Scalar::Exposure, (-2., 2.), 0.1, "0.0", true);
        self.scalar(
            "环境旋转（°）",
            Scalar::Rotation,
            (-180., 180.),
            1.,
            "0",
            true,
        );
        self.scalar("环境强度", Scalar::Intensity, (0., 3.), 0.05, "0.00", true);
    }

    fn stage(&mut self) {
        self.section("表面形状");
        self.preset_row(["圆形展台", "平面地面", "弧形摄影棚"], 0, true);
        self.rule();
        self.section("表面外观");
        let mut row = field_label("表面颜色");
        let mut color = ColorPicker::new();
        color.set_color(self.state.stage_color);
        color.set_show_alpha(false);
        color.set_show_text(true);
        self.bindings.push((color.id(), Binding::Color));
        flexible(&mut row, color, 28.);
        block(&mut self.body, row, 28.);
    }

    fn material(&mut self) {
        if self.data.selection.is_empty() && self.data.materials.is_empty() {
            self.note("在左侧层级树中选择网格以查看材质。");
            return;
        }
        if !self.data.selection.is_empty() {
            block(&mut self.body, texture_name(&self.data.selection), 22.);
        }
        let active = self
            .state
            .material_slot
            .min(self.data.materials.len().saturating_sub(1));
        let Some(material) = self.data.materials.get(active) else {
            self.note("当前节点没有已分配的材质槽。");
            return;
        };
        if let Some(id) = self.data.material_sphere {
            let mut sphere = ExternalImage::new(id);
            sphere.set_desired_size(Some(Vec2::splat(118.)));
            sphere.set_alt(format!("{}的材质球预览", material.name));
            self.bindings.push((sphere.id(), Binding::MaterialSphere));
            let mut row = HBox::new();
            row.set_padding(Vec2::ZERO);
            row.set_distribution(LinearDistribution::Center);
            row.push(sized(sphere, Some(118.), 118.));
            block(&mut self.body, row, 118.);
        }
        self.section("材质槽");
        for (i, material) in self.data.materials.iter().enumerate() {
            let label = format!("{:02}  {}", i + 1, material.name);
            let mut b = self.command(&label, None, i == active, ModelControlAction::Slot(i));
            b.set_semantics_label(Some(format!("{} · 槽 {}", material.name, i + 1)));
            block(&mut self.body, b, 30.);
        }
        self.rule();
        if material.asset.is_some() && material.version.is_none() {
            self.note("无法读取此材质的原始绑定。");
            return;
        }
        self.section("PBR 通道");
        for (index, map) in material.maps.iter().enumerate() {
            let optional = matches!(
                map.usage,
                TextureUsage::SpecularWeight | TextureUsage::SpecularColor
            );
            if !optional || map.binding.is_some() {
                self.material_map(index, map);
            }
        }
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

        self.camera_group(&mut groups, "presets", "观察机位", |page| {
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
        self.camera_group(&mut groups, "lens", "镜头", |page| {
            page.camera_parameter("垂直视场角（°）", CameraField::Fov, "0.0");
        });
        self.camera_group(&mut groups, "orbit", "轨道", |page| {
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
        self.body
            .add_child_with_slot(
                Box::new(groups),
                LinearSlot {
                    cross_align: Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("valid camera inspector");
    }

    fn camera_group(
        &mut self,
        groups: &mut Collapse,
        key: &str,
        title: &str,
        build: impl FnOnce(&mut Self),
    ) {
        let mut content = VBox::new();
        content.set_padding(Vec2::ZERO);
        content.set_spacing(6.);
        let outer = std::mem::replace(&mut self.body, content);
        build(self);
        let content = std::mem::replace(&mut self.body, outer);
        groups
            .add_item(CollapseItem::new(key, title, content).with_expanded(true))
            .expect("unique camera section");
    }

    fn camera_parameter(&mut self, title: &str, field: CameraField, format: &str) {
        let (range, step) = field.range_and_step(self.data.camera_range);
        self.scalar(title, Scalar::Camera(field), range, step, format, true);
    }

    fn animation(&mut self) {
        self.section("模型自带片段");
        if self.data.clips.is_empty() {
            self.note("这个模型没有动画片段。");
            return;
        }
        for (i, (name, duration)) in self.data.clips.iter().enumerate() {
            let mut select = self.command(
                &format!("{name}    {duration:.2} s"),
                None,
                self.data.active_clip == Some(i),
                ModelControlAction::SelectClip(i),
            );
            select.set_semantics_label(Some(format!("选择 {name}")));
            let mut play = self.command("", None, false, ModelControlAction::PlayClip(i));
            set_clip_play_button(&mut play, name, clip_playing(self.data, i));
            play.set_enabled(*duration > 0.);
            let mut row = HBox::new();
            row.set_padding(Vec2::ZERO);
            row.set_spacing(5.);
            flexible(&mut row, select, 34.);
            row.push(sized(play, Some(36.), 34.));
            block(&mut self.body, row, 34.);
        }
        self.rule();
        let mut time = field_label("播放进度");
        let value = label(clip_time_label(self.data), 12., false);
        self.bindings.push((value.id(), Binding::ClipTime));
        flexible(&mut time, value, 24.);
        block(&mut self.body, time, 24.);
        let mut bar = ProgressBar::new(0., 1.);
        bar.set_show_info(false);
        bar.set_animate(false);
        bar.set_value(clip_progress(self.data));
        self.bindings.push((bar.id(), Binding::ClipProgress));
        block(&mut self.body, bar, 10.);
        self.select(
            "速度",
            &["0.25×", "0.5×", "1×", "2×"],
            clip_speed_index(self.data),
            Binding::Speed,
        );
        let mut looping = Checkbox::new("循环当前片段");
        looping.set_checked(self.data.looping);
        self.bindings.push((looping.id(), Binding::Loop));
        block(&mut self.body, looping, 28.);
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
        self.section("采样设置");
        self.trace_select(TraceField::Samples);
        self.scalar("最大反弹次数", Scalar::Bounces, (1., 32.), 1., "0", false);
        self.trace_select(TraceField::Scale);
        self.trace_select(TraceField::Batch);
        self.rule();
        self.section("显示设置");
        self.trace_select(TraceField::Display);
        self.rule();
        let mut row = field_label("采样进度");
        let count = label(trace_samples_label(self.data.trace_progress), 12., false);
        self.bindings.push((count.id(), Binding::TraceSamples));
        flexible(&mut row, count, 24.);
        block(&mut self.body, row, 24.);
        let (samples, target) = self.data.trace_progress;
        let mut progress = ProgressBar::new(0., target.max(1) as f32);
        progress.set_value(samples as f32);
        progress.set_show_info(false);
        progress.set_animate(false);
        progress
            .set_info_text(Some("光追采样进度".into()))
            .expect("valid progress label");
        self.bindings.push((progress.id(), Binding::TraceProgress));
        block(&mut self.body, progress, 8.);
        let status = label(&self.data.trace_status, 12., false);
        self.bindings.push((status.id(), Binding::TraceStatus));
        block(&mut self.body, status, 26.);
        let mut controls = HBox::new();
        controls.set_spacing(5.);
        for action in [
            ModelControlAction::TracePause,
            ModelControlAction::TraceCancel,
        ] {
            let mut button = self.command("", None, false, action);
            sync_trace_button(&mut button, action, self.data);
            flexible(&mut controls, button, 26.);
        }
        block(&mut self.body, controls, 26.);
        let mut row = field_label("采样分辨率");
        let size = label(trace_size_label(self.data.trace_size), 12., false);
        self.bindings.push((size.id(), Binding::TraceSize));
        flexible(&mut row, size, 24.);
        block(&mut self.body, row, 24.);
        self.rule();
        let icon = if self.state.trace_advanced {
            "cell/navigation/chevron-down"
        } else {
            "cell/navigation/chevron"
        };
        let b = self.command(
            "高级参数",
            Some(icon),
            self.state.trace_advanced,
            ModelControlAction::TraceAdvanced,
        );
        block(&mut self.body, b, 28.);
        if self.state.trace_advanced {
            for f in [
                TraceField::Sampling,
                TraceField::Normal,
                TraceField::Mask,
                TraceField::Diagnostic,
                TraceField::Denoise,
                TraceField::Background,
            ] {
                if f == TraceField::Denoise {
                    self.note("OIDN 降噪 · 交互预览关闭");
                } else {
                    self.trace_select(f);
                }
            }
        }
    }
}
