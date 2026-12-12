//! Stage presets and surface colors belong to the current model preview.
use super::*;
use eui::{Frame, FrameContainer, Icon, Margin, Tooltip};
use math::CornerRadii;

const STAGES: [(&str, &str); 3] = [
    ("圆形展台", "独立底座突出主体"),
    ("平面地面", "开阔地面承接投影"),
    ("弧形摄影棚", "背景与地面无缝衔接"),
];
const CHECK: IconRef = IconRef::from_static("cell/status/check");

const SWATCHES: [[(&str, Color32); 6]; 2] = [
    [
        ("瓷白", Color32::from_rgb(238, 238, 235)),
        ("银灰", Color32::from_rgb(194, 199, 203)),
        ("中灰", Color32::from_rgb(139, 145, 152)),
        ("岩灰绿", DEFAULT_STAGE_COLOR),
        ("石墨", Color32::from_rgb(54, 59, 67)),
        ("墨黑", Color32::from_rgb(24, 27, 32)),
    ],
    [
        ("杏仁", Color32::from_rgb(229, 206, 172)),
        ("陶土", Color32::from_rgb(184, 124, 98)),
        ("藕粉", Color32::from_rgb(198, 155, 157)),
        ("雾紫", Color32::from_rgb(141, 134, 164)),
        ("灰蓝", Color32::from_rgb(104, 133, 163)),
        ("青瓷", Color32::from_rgb(117, 155, 147)),
    ],
];

impl Page<'_> {
    pub(super) fn stage(&mut self) {
        self.group("表面形状", true, |page| {
            for (index, (name, description)) in STAGES.into_iter().enumerate() {
                page.stage_card(index, name, description);
            }
        });
        self.group("表面外观", true, |page| {
            page.stage_color_field();
            for colors in SWATCHES {
                let mut row = HBox::new();
                row.set_padding(Vec2::ZERO);
                row.set_spacing(6.);
                for (name, color) in colors {
                    let mut swatch = button("", false);
                    let title = format!("{name}  {}", color.to_hex_rgb());
                    swatch.set_semantics_label(Some(format!("表面颜色 {title}")));
                    set_swatch(&mut swatch, color, color == page.state.stage_color);
                    page.bindings
                        .push((swatch.id(), Binding::StageSwatch(color)));
                    flexible(&mut row, Tooltip::new(Box::new(swatch), title), 28.);
                }
                block(&mut page.body, row, 28.);
            }
        });
    }

    fn stage_card(&mut self, index: usize, name: &str, description: &str) {
        let selected = self.state.stage == index;
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(10.);
        let mut image = Image::new(self.art.stages[index]);
        image.style_mut().draw = ImageDrawType::Simple(ImageFit::Cover);
        image.style_mut().desired_size = Some(Vec2::new(108., 72.));
        // Keep room for the title and selection mark when the inspector narrows.
        let mut image_slot = LinearSlot {
            grow: 0.9,
            cross_align: Align::Center,
            ..Default::default()
        };
        image_slot.item.limits.max[0] = Some(108.);
        row.add_child_with_slot(Box::new(sized(image, None, 72.)), image_slot)
            .expect("stage sample");

        let mut heading = HBox::new();
        heading.set_padding(Vec2::ZERO);
        heading.set_spacing(3.);
        let mut title = label(name, 13., true);
        title.style_mut().text_color = if selected {
            WARM_TEXT
        } else {
            Color32::from_rgb(223, 229, 237)
        };
        flexible(&mut heading, title, 18.);
        if selected {
            let mut check = Icon::from_ref(CHECK);
            let style = check.style_mut();
            style.color = Color32::from_rgb(43, 32, 20);
            style.background_color = Some(GOLD);
            style.corner_radii = CornerRadii::same(8.);
            heading.push(sized(check, Some(16.), 16.));
        }
        let mut note = Typography::text(description);
        note.set_ellipsis(Some(TypographyEllipsis::default()));
        let style = note.style_mut();
        style.font_size = 11.;
        style.line_height = 1.35;
        style.color = if selected {
            Color32::from_rgb(211, 191, 166)
        } else {
            Color32::from_rgb(164, 176, 191)
        };
        let mut copy = VBox::new();
        copy.set_padding(Vec2::ZERO);
        copy.set_spacing(5.);
        block(&mut copy, heading, 18.);
        block(&mut copy, note, 16.);
        flexible(&mut row, copy, 39.);
        let frame = Frame::none()
            .with_inner_margin(Margin::new(6., 10., 6., 6.))
            .with_rounding(6.)
            .with_fill(if selected {
                Color32::from_rgb(57, 46, 35)
            } else {
                Color32::from_rgb(29, 36, 46)
            });
        let card = self.preset_card(
            FrameContainer::new(frame, Box::new(row)),
            name,
            selected,
            ModelControlAction::Stage(index),
        );
        block(&mut self.body, card, 84.);
    }

    fn stage_color_field(&mut self) {
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(6.);
        let mut caption = label("表面颜色", 12., false);
        caption.style_mut().padding.y = 6.;
        let mut picker = ColorPicker::new();
        picker.set_field_label(caption.field_label());
        picker.set_color(self.state.stage_color);
        picker.set_show_alpha(false);
        picker.set_show_text(true);
        let style = picker.style_mut();
        style.trigger_size.y = 30.;
        style.swatch_size = 20.;
        style.font_size = 12.;
        style.trigger_gap = 6.;
        style.action_width = 20.;
        self.bindings.push((picker.id(), Binding::Color));
        row.push(sized(caption, Some(52.), 30.));
        flexible(&mut row, picker, 30.);
        let mut reset = self.command(
            "",
            Some("cell/actions/reset"),
            false,
            ModelControlAction::StageColor(DEFAULT_STAGE_COLOR),
        );
        reset.set_semantics_label(Some("重置表面颜色".into()));
        row.push(sized(
            Tooltip::new(Box::new(reset), "重置表面颜色"),
            Some(30.),
            30.,
        ));
        block(&mut self.body, row, 32.);
    }
}

fn set_swatch(button: &mut Button, color: Color32, selected: bool) {
    button.set_icon_ref(selected.then_some(CHECK));
    let style = button.style_mut();
    let ink = if eui::contrast_ratio(color, Color32::white()) >= 4.5 {
        Color32::white()
    } else {
        Color32::black()
    };
    let border = if selected { GOLD } else { ink.with_alpha(46) };
    style.normal = eui::ButtonVisual::new(color, ink, Some(border));
    style.hover = eui::ButtonVisual::new(color, ink, Some(GOLD));
    style.focus = style.hover;
    style.pressed = eui::ButtonVisual::new(color, ink, Some(ink));
    style.border_width = if selected { 2. } else { 1. };
    style.corner_radii = CornerRadii::same(5.);
    style.shadow = None;
}

impl ModelControlsPanel {
    pub(in crate::model_controls) fn sync_stage_widget(
        &self,
        scene: &mut UiScene,
        id: WidgetId,
        binding: Binding,
        color: Color32,
    ) {
        match binding {
            Binding::Color => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<ColorPicker>()
                        .unwrap()
                        .set_color(color);
                });
            }
            Binding::StageSwatch(value) if value == color || value == self.state.stage_color => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    let button = w.as_any_mut().downcast_mut::<Button>().unwrap();
                    set_swatch(button, value, value == color);
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_cards_and_swatches_are_clickable_across_sidebar_widths() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        scene.set_root_slot_layout(true);
        let state = ModelControlState {
            tab: ControlTab::Stage,
            stage: 2,
            ..Default::default()
        };
        panel.sync_view(
            &mut scene,
            Some(ExternalImageId::new()),
            state,
            Default::default(),
        );
        for width in [240., 295., 380.] {
            scene.update(Vec2::new(width, 700.), eui::UiInput::default());
            let mut cards = Vec::new();
            let mut colors = Vec::new();
            for &(id, binding) in &panel.bindings {
                let bounds = scene.with_widget(id, |w| w.bounds()).unwrap();
                assert!(bounds.min.x >= 0. && bounds.max.x <= width, "{bounds:?}");
                let expected = match binding {
                    Binding::Button(ModelControlAction::Stage(index)) => {
                        cards.push(index);
                        assert!(panel.art.stages[index].is_some());
                        assert!(bounds.width() > 180. && bounds.height() >= 72.);
                        assert_eq!(
                            scene.hit_test_widget(bounds.min + Vec2::splat(20.)),
                            Some(id)
                        );
                        assert_eq!(
                            scene.hit_test_widget(bounds.max - Vec2::splat(20.)),
                            Some(id)
                        );
                        ModelControlAction::Stage(index)
                    }
                    Binding::StageSwatch(color) => {
                        colors.push(color);
                        assert!(bounds.width() >= 24. && bounds.height() >= 24.);
                        assert_eq!(
                            scene.hit_test_widget(bounds.min + bounds.size() * 0.5),
                            Some(id)
                        );
                        ModelControlAction::StageColor(color)
                    }
                    _ => continue,
                };
                let action = UiAction::new(id, UiActionKind::Activated);
                assert_eq!(panel.action(&action), Some(expected));
            }
            assert_eq!(cards, [0, 1, 2]);
            assert_eq!(
                colors,
                SWATCHES
                    .into_iter()
                    .flatten()
                    .map(|(_, color)| color)
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn swatches_picker_and_reset_share_one_color_without_rebuilding_the_page() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let document = Some(ExternalImageId::new());
        let mut state = ModelControlState {
            tab: ControlTab::Stage,
            stage: 1,
            ..Default::default()
        };
        panel.sync_view(&mut scene, document, state.clone(), Default::default());
        let find = |test: fn(Binding) -> bool| {
            panel
                .bindings
                .iter()
                .find_map(|&(id, b)| test(b).then_some(id))
                .unwrap()
        };
        let picker = find(|b| matches!(b, Binding::Color));
        let reset = find(|b| matches!(b, Binding::Button(ModelControlAction::StageColor(_))));
        let swatch =
            find(|b| matches!(b, Binding::StageSwatch(color) if color == SWATCHES[1][0].1));
        let custom = Color32::from_rgb(19, 21, 47);
        let events = [
            (
                UiAction::new(swatch, UiActionKind::Activated),
                SWATCHES[1][0].1,
            ),
            (
                UiAction::new(picker, UiActionKind::ValueChanged).with_value(
                    UiActionValue::Color {
                        rgba: custom.to_rgba(),
                        source: None,
                    },
                ),
                custom,
            ),
            (
                UiAction::new(reset, UiActionKind::Activated),
                DEFAULT_STAGE_COLOR,
            ),
        ];
        for (event, expected) in events {
            state.apply(&panel.action(&event).unwrap());
            assert_eq!(state.stage_color, expected);
            assert_eq!(state.stage, 1);
            panel.sync_view(&mut scene, document, state.clone(), Default::default());
            assert_eq!(
                scene.with_widget(picker, |w| w
                    .as_any()
                    .downcast_ref::<ColorPicker>()
                    .unwrap()
                    .color()),
                Some(expected)
            );
            for &(id, binding) in &panel.bindings {
                if let Binding::StageSwatch(color) = binding {
                    let checked = scene.with_widget(id, |w| {
                        w.as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .icon_ref()
                            .is_some()
                    });
                    assert_eq!(checked, Some(color == expected));
                }
            }
        }
    }
}
