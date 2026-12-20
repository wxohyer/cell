//! Native EUI composition for each model control page.
use super::*;
use crate::model_backdrop::DEFAULT_SOLID_COLOR;
use cell_3d::asset::TextureUsage;
use eui::BoundedSemanticsWidget;
use eui::{
    Align, Button, Collapse, CollapseItem, ColorPicker, ExternalImage, FontWeight, HBox, Image,
    ImageDrawType, ImageFit, LinearSlot, OverlayPanel, OverlaySlot, ProgressBar, Select, SizeBox,
    Switch, Tooltip, VBox,
    layout::LinearDistribution,
    widgets::{Typography, TypographyEllipsis},
};

mod animation;
mod camera;
mod stage;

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
    theme: &'a eui::Theme,
    bindings: &'a mut Bindings,
    body: VBox,
    groups: Collapse,
    expansion: &'a BTreeMap<String, bool>,
}

fn label_style(style: &mut eui::widgets::LabelStyle, size: f32, semibold: bool) {
    style.font_size = size;
    style.line_height = 1.35;
    style.padding = Vec2::ZERO;
    if semibold {
        style.font_weight = FontWeight::SEMIBOLD;
    }
}

fn label(text: impl Into<String>) -> Label {
    let mut label = Label::new(text);
    label.set_theme_style(|_, s| label_style(s, 12., false));
    label
}

fn heading_label(text: impl Into<String>) -> Label {
    let mut label = Label::new(text);
    label.set_theme_style(|t, s| {
        label_style(s, 15., true);
        s.text_color = t.palette.accent;
    });
    label
}

fn padded_label(text: impl Into<String>) -> Label {
    let mut caption = Label::new(text);
    caption.set_theme_style(|_, s| {
        label_style(s, 12., false);
        s.padding.y = 6.;
    });
    caption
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
    name.set_theme_style(|_, style| {
        style.font_size = 12.;
        style.line_height = 1.3;
        style.inline_padding = Vec2::ZERO;
    });
    name
}

fn field_label(title: &str) -> HBox {
    field_row(label(title))
}

fn field_row(caption: Label) -> HBox {
    let mut row = HBox::new();
    row.set_padding(Vec2::ZERO);
    row.set_spacing(5.);
    row.push(sized(caption, Some(84.), 26.));
    row
}

fn button_style(style: &mut eui::ButtonStyle) {
    style.font_size = 12.;
    style.padding = Vec2::new(4., 2.);
    style.min_size = Vec2::new(0., 24.);
}

fn button(text: impl Into<String>, selected: bool) -> Button {
    let mut b = Button::new(text);
    b.set_theme_style(if selected {
        |theme, s| {
            button_style(s);
            s.normal.background = theme.palette.selection_surface();
            s.normal.border_color = Some(theme.palette.accent);
            s.normal.text_color = theme.palette.accent;
        }
    } else {
        |_, s| button_style(s)
    });
    b
}

fn set_card_selected(hit: &mut Button, selected: bool) {
    fn card<const ACTIVE: bool>(t: &eui::Theme, s: &mut eui::ButtonStyle) {
        button_style(s);
        let border = if ACTIVE {
            t.palette.accent
        } else {
            t.palette.border
        };
        s.normal.background = Color32::transparent();
        s.normal.border_color = Some(border);
        s.border_width = if ACTIVE { 2. } else { 1. };
        s.focus = s.normal;
        s.hover.border_color = Some(t.palette.accent);
        s.hover.background = t.palette.accent.with_alpha(22);
        s.pressed.background = t.palette.accent.with_alpha(44);
        s.shadow = None;
    }
    hit.set_theme_style(if selected {
        card::<true>
    } else {
        card::<false>
    });
}

fn set_card_caption<const COMPACT: bool>(caption: &mut Label, selected: bool) {
    fn card<const ACTIVE: bool, const COMPACT: bool>(
        t: &eui::Theme,
        s: &mut eui::widgets::LabelStyle,
    ) {
        label_style(s, 11., true);
        s.padding = if COMPACT {
            Vec2::new(4., 2.)
        } else {
            Vec2::new(0., 3.)
        };
        s.text_align = eui::widgets::HorizontalAlignment::Center;
        let p = t.palette;
        let (fill, text) = if ACTIVE {
            (p.selection_surface(), p.accent)
        } else {
            (p.field, p.text)
        };
        s.background = Some(fill);
        s.text_color = text;
    }
    caption.set_theme_style(if selected {
        card::<true, COMPACT>
    } else {
        card::<false, COMPACT>
    });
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

pub(super) fn trace_samples_label((completed, target): (u32, u32)) -> String {
    format!("{completed} / {target} 轮")
}

pub(super) fn trace_size_label(size: Option<[u32; 2]>) -> String {
    match size {
        Some([width, height]) => format!("{width} × {height} px"),
        None => "—".into(),
    }
}

const BACKDROP_SWATCHES: [(&str, Color32); 6] = [
    ("纯黑", Color32::from_rgb(16, 17, 20)),
    ("炭灰", DEFAULT_SOLID_COLOR),
    ("中灰", Color32::from_rgb(116, 120, 128)),
    ("暖白", Color32::from_rgb(236, 234, 229)),
    ("深蓝", Color32::from_rgb(28, 39, 58)),
    ("墨绿", Color32::from_rgb(31, 48, 43)),
];

pub(super) fn sync_backdrop_swatch(
    button: &mut Button,
    color: Color32,
    selected: bool,
    highlight: Color32,
) {
    button.set_icon_ref(selected.then_some(IconRef::from_static("cell/status/check")));
    let style = button.style_mut();
    let ink = if eui::contrast_ratio(color, Color32::white()) >= 4.5 {
        Color32::white()
    } else {
        Color32::black()
    };
    let border = if selected { highlight } else { ink.with_alpha(46) };
    style.normal = eui::ButtonVisual::new(color, ink, Some(border));
    style.hover = eui::ButtonVisual::new(color, ink, Some(highlight));
    style.focus = style.hover;
    style.pressed = eui::ButtonVisual::new(color, ink, Some(ink));
    style.border_width = if selected { 2. } else { 1. };
    style.corner_radii = math::CornerRadii::same(5.);
    style.shadow = None;
}

fn inspector_groups() -> Collapse {
    let mut groups = Collapse::new();
    groups.set_bordered(false);
    groups.set_theme_style(|theme, style| {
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
    });
    groups
}

impl<'a> Page<'a> {
    pub(super) fn build(
        state: &'a ModelControlState,
        data: &'a ModelControlDetails,
        art: &'a Art,
        theme: &'a eui::Theme,
        bindings: &'a mut Bindings,
        expansion: &'a BTreeMap<String, bool>,
    ) -> (WidgetRef, WidgetId) {
        let mut body = VBox::new();
        body.set_padding(Vec2::ZERO);
        body.set_spacing(0.);
        if matches!(state.tab, ControlTab::Ray | ControlTab::Material) {
            let mut title = Label::new(state.tab.labels().1);
            title.set_theme_style(|t, s| {
                label_style(s, 12., false);
                s.padding.x = 12.;
                s.text_color = t.palette.muted;
            });
            block(&mut body, title, 30.);
        }
        let mut page = Self {
            state,
            data,
            art,
            theme,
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
        block(&mut self.body, label(text), 23.);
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
        let mut caption = label(title);
        let accessible_label = caption.field_label();
        let mut row = field_row(caption);
        if with_slider {
            let mut slider = Slider::new(range.0, range.1);
            slider.set_step(Some(step));
            slider.set_value(val);
            slider.set_theme_style(|_, s| s.preferred_size = Vec2::new(80., 26.));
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
        fn numeric<const WIDTH: u8>(_: &eui::Theme, style: &mut eui::widgets::InputNumberStyle) {
            style.size = Vec2::new(WIDTH as f32, 26.);
            style.font_size = 12.;
            style.spinner_width = 12.;
        }
        number.set_theme_style(if with_slider {
            numeric::<66>
        } else {
            numeric::<90>
        });
        self.bindings.push((number.id(), Binding::Scalar(kind)));
        row.push(sized(number, Some(width), 26.));
        block(&mut self.body, row, 28.);
    }

    fn select(&mut self, title: &str, choices: &[&str], index: usize, binding: Binding) {
        let mut caption = label(title);
        let accessible_label = caption.field_label();
        let mut row = field_row(caption);
        let mut select = Select::new(choices.iter().map(|s| s.to_string()).collect());
        select.set_field_label(accessible_label);
        select.set_selected(Some(index));
        select.set_theme_style(|_, style| {
            style.size = Vec2::new(190., 26.);
            style.popup_width = 190.;
            style.font_size = 12.;
            style.padding = Vec2::new(5., 2.);
        });
        self.bindings.push((select.id(), binding));
        flexible(&mut row, select, 26.);
        block(&mut self.body, row, 28.);
    }

    fn preset_card(
        &mut self,
        content: impl Widget + 'static,
        name: &str,
        selected: bool,
        action: ModelControlAction,
    ) -> OverlayPanel {
        let mut overlay = OverlayPanel::new();
        let fill = OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        };
        overlay.push(content, fill).expect("card background");
        let mut hit = self.command("", None, false, action);
        hit.set_semantics_label(Some(name.to_owned()));
        set_card_selected(&mut hit, selected);
        overlay.push(hit, fill).expect("card button");
        overlay
    }

    fn light_row<const N: usize>(&mut self, labels: [&str; N], start: usize) {
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(5.);
        for (i, name) in labels.into_iter().enumerate() {
            let index = start + i;
            let selected = self.state.light == index;
            let mut card = VBox::new();
            card.set_padding(Vec2::ZERO);
            card.set_spacing(0.);
            let mut image = Image::new(self.art.lights.get(&index).copied());
            image.style_mut().draw = ImageDrawType::Simple(ImageFit::Cover);
            image.style_mut().background = Some(Color32::from_rgb(48, 57, 53));
            image.style_mut().desired_size = Some(Vec2::new(512., 51.));
            block(&mut card, image, 51.);
            let mut caption = Label::new(name);
            set_card_caption::<true>(&mut caption, selected);
            block(&mut card, caption, 21.);
            let overlay = self.preset_card(card, name, selected, ModelControlAction::Light(index));
            flexible(&mut row, overlay, 72.);
        }
        block(&mut self.body, row, 72.);
    }

    fn lighting(&mut self) {
        let (name, description) = LIGHTS[self.state.light];
        let mut summary = HBox::new();
        summary.set_padding(Vec2::new(12., 0.));
        let heading = heading_label(name);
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
        let mut note = Label::new(description);
        note.set_theme_style(|t, s| {
            label_style(s, 11., false);
            s.padding.x = 12.;
            s.text_color = t.palette.muted;
        });
        block(&mut self.body, note, 23.);
        let names = |start: usize| -> [&str; 3] { std::array::from_fn(|i| LIGHTS[start + i].0) };
        self.group("影棚布光", true, |page| {
            page.light_row(names(0), 0);
            page.light_row(names(7), 7);
        });
        let is_env = crate::model_lighting::is_builtin_panorama(self.state.light)
            || self.state.light == 6;
        self.group("HDR 全景环境", true, |page| {
            page.light_row(names(10), 10);
            page.light_row(names(3), 3);
            page.light_row([LIGHTS[SKY_PRESET].0], SKY_PRESET);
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
            if is_env && page.state.light != SKY_PRESET {
                page.env_resolution_row();
            }
            if !page.data.lighting_status.is_empty() {
                page.note(page.data.lighting_status.clone());
            }
        });
        if self.state.light == SKY_PRESET {
            self.group("太阳与大气", true, |page| {
                let arc = SkyArcControl::new(page.state.sky_time, page.state.sky);
                page.bindings.push((arc.id(), Binding::SkyArc));
                block(&mut page.body, arc, 112.);
                page.env_resolution_row();
            });
            self.group("高级大气参数", false, |page| {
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
        self.backdrop_section();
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

    fn env_resolution_row(&mut self) {
        let mut seg = SegmentedControl::from_items(
            EnvResolution::ALL
                .into_iter()
                .enumerate()
                .map(|(i, r)| SegmentItem::new(r.label()).with_selection_value(UiActionValue::Index(i))),
        );
        seg.set_controlled(true);
        seg.set_block(true);
        seg.set_selected_index(self.state.env_resolution as usize);
        seg.set_semantics_label(Some("环境分辨率".into()));
        seg.set_theme_style(|_, style| {
            style.min_size = Vec2::new(0., 26.);
            style.min_segment_size = Vec2::new(0., 22.);
            style.segment_padding = Vec2::new(2., 0.);
            style.font_size = 11.;
        });
        self.bindings.push((seg.id(), Binding::EnvResolution));
        let mut row = field_label("分辨率");
        flexible(&mut row, seg, 26.);
        block(&mut self.body, row, 28.);
    }

    fn backdrop_section(&mut self) {
        let studio = crate::model_lighting::studio_profile(self.state.light).is_some();
        let effective = self.state.backdrop.effective_mode(studio);
        self.group("背景", true, |page| {
            let mut cards_row = HBox::new();
            cards_row.set_padding(Vec2::ZERO);
            cards_row.set_spacing(5.);
            for &mode in BackdropMode::cards(studio) {
                let selected = effective == mode;
                let mut card = VBox::new();
                card.set_padding(Vec2::ZERO);
                card.set_spacing(0.);
                let mut image = Image::new(page.art.backdrops[mode as usize]);
                image.style_mut().draw = ImageDrawType::Simple(ImageFit::Cover);
                image.style_mut().background = Some(if mode == BackdropMode::Color {
                    page.state.backdrop.solid_color
                } else {
                    Color32::from_rgb(36, 39, 46)
                });
                image.style_mut().desired_size = Some(Vec2::new(96., 38.));
                block(&mut card, image, 38.);
                let mut caption = Label::new(mode.label());
                set_card_caption::<true>(&mut caption, selected);
                block(&mut card, caption, 20.);
                let overlay = page.preset_card(
                    card,
                    mode.label(),
                    selected,
                    ModelControlAction::BackdropMode(mode),
                );
                flexible(&mut cards_row, overlay, 58.);
            }
            block(&mut page.body, cards_row, 58.);

            match effective {
                BackdropMode::Grounded => {
                    let scale = page.data.backdrop_scale.max(0.01);
                    for field in BackdropField::PRIMARY_GROUNDED {
                        let auto = page.state.backdrop.is_auto(field);
                        let title = if auto {
                            format!("{} · 自动", field.label())
                        } else {
                            field.label().to_owned()
                        };
                        page.scalar(&title, Scalar::Backdrop(field), field.range(scale), 0.01, "0.00", true);
                        if !auto {
                            let reset = page.command(
                                "恢复自动",
                                Some("cell/actions/reset"),
                                false,
                                ModelControlAction::ResetBackdropAuto(field),
                            );
                            block(&mut page.body, reset, 24.);
                        }
                    }
                    for field in BackdropField::EXTRA_GROUNDED {
                        page.scalar(
                            field.label(),
                            Scalar::Backdrop(field),
                            field.range(scale),
                            0.01,
                            "0.00",
                            false,
                        );
                    }
                    let reset = page.command(
                        "重置接地投影",
                        Some("cell/actions/reset"),
                        false,
                        ModelControlAction::ResetBackdrop,
                    );
                    block(&mut page.body, reset, 26.);
                }
                BackdropMode::Color => {
                    let mut row = HBox::new();
                    row.set_padding(Vec2::ZERO);
                    row.set_spacing(6.);
                    let mut caption = padded_label("背景颜色");
                    let mut picker = ColorPicker::new();
                    picker.set_field_label(caption.field_label());
                    picker.set_color(page.state.backdrop.solid_color);
                    picker.set_show_alpha(false);
                    picker.set_show_text(true);
                    picker.set_theme_style(|_, style| {
                        style.trigger_size.y = 28.;
                        style.swatch_size = 18.;
                        style.font_size = 12.;
                        style.trigger_gap = 6.;
                        style.action_width = 20.;
                    });
                    page.bindings.push((picker.id(), Binding::BackdropColor));
                    row.push(sized(caption, Some(52.), 28.));
                    flexible(&mut row, picker, 28.);
                    let mut reset = page.command(
                        "",
                        Some("cell/actions/reset"),
                        false,
                        ModelControlAction::BackdropColor(DEFAULT_SOLID_COLOR),
                    );
                    reset.set_semantics_label(Some("重置背景颜色".into()));
                    row.push(sized(
                        Tooltip::new(Box::new(reset), "重置背景颜色"),
                        Some(28.),
                        28.,
                    ));
                    block(&mut page.body, row, 30.);

                    let mut swatches = HBox::new();
                    swatches.set_padding(Vec2::ZERO);
                    swatches.set_spacing(5.);
                    for (name, color) in BACKDROP_SWATCHES {
                        let mut swatch = button("", false);
                        let title = format!("{name}  {}", color.to_hex_rgb());
                        swatch.set_semantics_label(Some(format!("背景颜色 {title}")));
                        sync_backdrop_swatch(
                            &mut swatch,
                            color,
                            color == page.state.backdrop.solid_color,
                            page.theme.palette.accent,
                        );
                        page.bindings
                            .push((swatch.id(), Binding::BackdropSwatch(color)));
                        flexible(&mut swatches, Tooltip::new(Box::new(swatch), title), 24.);
                    }
                    block(&mut page.body, swatches, 24.);
                }
                _ => {}
            }

            if page.state.backdrop.uses_environment_backdrop(studio) && !page.data.trace_preview {
                let field = BackdropField::Exposure;
                page.scalar(
                    field.label(),
                    Scalar::Backdrop(field),
                    field.range(1.),
                    0.1,
                    "0.0",
                    true,
                );
            }

            if !page.state.backdrop.uses_environment_backdrop(studio) {
                let mut toggle = Switch::new();
                toggle.set_checked(page.state.backdrop.ground_shadow);
                toggle.set_semantics_label(Some("地面阴影".into()));
                toggle.set_theme_style(|t, s| {
                    if t.mode == eui::ThemeMode::Dark {
                        s.knob_color_on = t.palette.on_accent;
                    }
                });
                page.bindings.push((toggle.id(), Binding::GroundShadow));
                let mut row = HBox::new();
                row.set_padding(Vec2::new(0., 2.));
                flexible(&mut row, label("地面阴影"), 18.);
                row.push(sized(toggle, Some(44.), 22.));
                block(&mut page.body, row, 26.);
                if page.state.backdrop.ground_shadow {
                    page.scalar(
                        "不透明度",
                        Scalar::GroundShadowOpacity,
                        (0.0, 1.0),
                        0.02,
                        "0.00",
                        true,
                    );
                }
            }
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
            selection.set_theme_style(|_, s| {
                s.inline_padding = Vec2::new(12., 0.);
                s.font_size = 12.;
                s.line_height = 1.3;
            });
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
        let mut name = Label::new(caption);
        name.set_theme_style(|_, s| label_style(s, 12., true));
        block(&mut copy, name, 17.);
        let Some(binding) = &map.binding else {
            let mut status = Label::new("未绑定贴图");
            status.set_theme_style(|t, s| {
                label_style(s, 11., false);
                s.text_color = t.palette.muted;
            });
            block(&mut copy, status, 15.);
            block(&mut self.body, copy, 34.);
            return;
        };
        block(&mut copy, texture_name(&binding.name), 16.);
        let mut metadata = Label::new(format!(
            "UV{} · {}",
            binding.uv_set,
            binding.channel_label()
        ));
        metadata.set_theme_style(|t, s| {
            label_style(s, 11., false);
            s.text_color = t.palette.muted;
        });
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
            let mut status = Label::new(msg);
            status.set_theme_style(|t, s| {
                label_style(s, 11., false);
                s.text_color = t.palette.warning;
            });
            block(&mut copy, status, 15.);
            68.
        };
        flexible(&mut row, copy, height);
        block(&mut self.body, row, height);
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
            #[cfg(feature = "pathtrace")]
            if crate::trace_recipe_preview::model_oidn_available() {
                page.trace_select(TraceField::FinalDenoise);
            }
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
            let count = label(trace_samples_label(page.data.trace_progress));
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
            let status = label(&page.data.trace_status);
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
            let size = label(trace_size_label(page.data.trace_size));
            page.bindings.push((size.id(), Binding::TraceSize));
            flexible(&mut row, size, 24.);
            block(&mut page.body, row, 24.);
        });
        self.group("高级参数", false, |page| {
            for f in [
                TraceField::Normal,
                TraceField::Mask,
                TraceField::Diagnostic,
            ] {
                page.trace_select(f);
            }
        });
    }
}
