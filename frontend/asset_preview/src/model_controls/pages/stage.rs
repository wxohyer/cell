//! Stage presets and surface colors belong to the current model preview.
use super::*;
use eui::Tooltip;
use math::CornerRadii;

// Display order groups related shapes while preserving model.preview.control IDs.
const STAGES: [[(usize, &str); 3]; 3] = [
    [(0, "圆形展台"), (4, "方形展台"), (5, "双层圆台")],
    [(6, "阶梯展台"), (7, "光环展台"), (8, "拱形壁龛")],
    [(1, "平面地面"), (2, "弧形摄影棚"), (3, "墙角影棚")],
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
        self.group("展台形状", true, |page| {
            for presets in STAGES {
                page.stage_row(presets);
            }
        });
        self.stage_parameters();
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
                    set_swatch(
                        &mut swatch,
                        color,
                        color == page.state.stage_color,
                        page.theme.palette.accent,
                    );
                    page.bindings
                        .push((swatch.id(), Binding::StageSwatch(color)));
                    flexible(&mut row, Tooltip::new(Box::new(swatch), title), 28.);
                }
                block(&mut page.body, row, 28.);
            }
        });
    }

    fn stage_row(&mut self, presets: [(usize, &str); 3]) {
        const SAMPLE_HEIGHT: f32 = 58.;
        const CAPTION_HEIGHT: f32 = 22.;
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(5.);
        for (index, name) in presets {
            let selected = self.state.stage == index;
            let mut card = VBox::new();
            card.set_padding(Vec2::ZERO);
            card.set_spacing(0.);
            let mut image = Image::new(self.art.stages[index]);
            let style = image.style_mut();
            // Keep the outline of the whole set visible as the sidebar resizes.
            style.draw = ImageDrawType::Simple(ImageFit::Contain);
            style.background = Some(Color32::from_rgb(21, 31, 44));
            style.desired_size = Some(Vec2::new(512., SAMPLE_HEIGHT));
            block(&mut card, image, SAMPLE_HEIGHT);
            let mut caption = Label::new(name);
            set_card_caption::<false>(&mut caption, selected);
            block(&mut card, caption, CAPTION_HEIGHT);
            let card = self.preset_card(card, name, selected, ModelControlAction::Stage(index));
            flexible(&mut row, card, SAMPLE_HEIGHT + CAPTION_HEIGHT);
        }
        block(&mut self.body, row, SAMPLE_HEIGHT + CAPTION_HEIGHT);
    }

    fn stage_parameters(&mut self) {
        const GROUP: &str = "形状参数";
        self.group(GROUP, true, |page| {
            for &field in crate::model_stage::fields(page.state.stage) {
                let (title, range, step) = field.spec();
                let format = if step >= 1. { "0" } else { "0.00" };
                page.scalar(title, Scalar::Stage(field), range, step, format, true);
            }
        });

        let mut actions = HBox::new();
        actions.set_padding(Vec2::ZERO);
        actions.set_spacing(8.);
        let mut units = Label::new("模型最长边 = 1");
        units.set_theme_style(|t, style| {
            label_style(style, 11., false);
            style.text_color = t.palette.muted;
            style.text_align = eui::widgets::HorizontalAlignment::Right;
        });
        flexible(&mut actions, units, 16.);
        let mut reset = self.command(
            "",
            Some("cell/actions/reset"),
            false,
            ModelControlAction::ResetStage,
        );
        reset.set_semantics_label(Some("重置当前形状参数".into()));
        actions.push(sized(
            Tooltip::new(Box::new(reset), "重置当前形状参数"),
            Some(26.),
            24.,
        ));
        self.groups
            .item_mut(GROUP)
            .expect("stage parameters")
            .set_header_extra(Box::new(actions), 88., 12.);
    }

    fn stage_color_field(&mut self) {
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(6.);
        let mut caption = padded_label("表面颜色");
        let mut picker = ColorPicker::new();
        picker.set_field_label(caption.field_label());
        picker.set_color(self.state.stage_color);
        picker.set_show_alpha(false);
        picker.set_show_text(true);
        picker.set_theme_style(|_, style| {
            style.trigger_size.y = 30.;
            style.swatch_size = 20.;
            style.font_size = 12.;
            style.trigger_gap = 6.;
            style.action_width = 20.;
        });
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

fn set_swatch(button: &mut Button, color: Color32, selected: bool, highlight: Color32) {
    button.set_icon_ref(selected.then_some(CHECK));
    let style = button.style_mut();
    let ink = if eui::contrast_ratio(color, Color32::white()) >= 4.5 {
        Color32::white()
    } else {
        Color32::black()
    };
    let border = if selected {
        highlight
    } else {
        ink.with_alpha(46)
    };
    style.normal = eui::ButtonVisual::new(color, ink, Some(border));
    style.hover = eui::ButtonVisual::new(color, ink, Some(highlight));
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
        let highlight = scene.theme().palette.accent;
        match binding {
            Binding::Color => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<ColorPicker>()
                        .unwrap()
                        .set_color(color);
                });
            }
            Binding::StageSwatch(value) => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    let button = w.as_any_mut().downcast_mut::<Button>().unwrap();
                    set_swatch(button, value, value == color, highlight);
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
    fn preset_art_fits_the_shared_atlas_after_editor_icons() {
        let (root, _) = ModelControlsPanel::new();
        let scene = UiScene::from_boxed(root);
        // The standalone inspector starts with an empty atlas. The editor has
        // already packed icons and other artwork before opening this panel.
        scene
            .image_atlas()
            .borrow_mut()
            .insert_rgba8(256, 1024, &vec![0; 256 * 1024 * 4]);
        let art = Art::load(&scene);
        assert_eq!(art.lights.len(), 13);
        assert!(art.stages.iter().all(Option::is_some));
        assert!(art.cameras.iter().all(Option::is_some));
    }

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
            scene.update(Vec2::new(width, 800.), eui::UiInput::default());
            let mut cards = Vec::new();
            let mut colors = Vec::new();
            let mut row_end = 0.;
            let mut row_top = 0.;
            for &(id, binding) in &panel.bindings {
                let bounds = scene.with_widget(id, |w| w.bounds()).unwrap();
                assert!(bounds.min.x >= 0. && bounds.max.x <= width, "{bounds:?}");
                let expected = match binding {
                    Binding::Button(ModelControlAction::Stage(index)) => {
                        if cards.len() % 3 == 0 {
                            assert!(bounds.min.y > row_top);
                            row_top = bounds.min.y;
                            row_end = 0.;
                        }
                        assert_eq!(bounds.min.y, row_top);
                        assert!(bounds.min.x >= row_end);
                        row_end = bounds.max.x;
                        assert!(panel.art.stages[index].is_some());
                        assert!(bounds.width() > 55. && bounds.height() >= 72.);
                        assert_eq!(
                            scene.hit_test_widget(bounds.min + Vec2::splat(20.)),
                            Some(id)
                        );
                        assert_eq!(
                            scene.hit_test_widget(bounds.max - Vec2::splat(10.)),
                            Some(id)
                        );
                        cards.push(index);
                        ModelControlAction::Stage(index)
                    }
                    Binding::Button(ModelControlAction::ResetStage) => {
                        assert_eq!(
                            scene.hit_test_widget(bounds.min + bounds.size() * 0.5),
                            Some(id)
                        );
                        ModelControlAction::ResetStage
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
            assert_eq!(cards, [0, 4, 5, 6, 7, 8, 1, 2, 3]);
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
    fn stage_parameters_follow_the_selected_shape_with_a_slider_and_number_per_field() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let document = Some(ExternalImageId::new());
        let mut state = ModelControlState {
            tab: ControlTab::Stage,
            ..Default::default()
        };
        for stage in 0..9 {
            state.apply(&ModelControlAction::Stage(stage));
            panel.sync_view(&mut scene, document, state.clone(), Default::default());
            let mut sliders = Vec::new();
            let mut numbers = Vec::new();
            for &(id, binding) in &panel.bindings {
                if let Binding::Scalar(Scalar::Stage(field)) = binding {
                    scene
                        .with_widget(id, |widget| {
                            if widget.as_any().is::<Slider>() {
                                sliders.push(field);
                            } else {
                                assert!(widget.as_any().is::<InputNumber>());
                                numbers.push(field);
                            }
                        })
                        .unwrap();
                }
            }
            let expected = crate::model_stage::fields(stage);
            assert!(!expected.is_empty());
            assert_eq!(sliders, expected);
            assert_eq!(numbers, expected);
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
        for theme in [eui::Theme::light(), eui::Theme::dark()] {
            scene.set_theme(theme).unwrap();
            panel.sync_view(&mut scene, document, state.clone(), Default::default());
            scene
                .with_widget(swatch, |w| {
                    let style = w.as_any().downcast_ref::<Button>().unwrap().style();
                    assert_eq!(style.normal.background, SWATCHES[1][0].1);
                    assert_eq!(style.hover.border_color, Some(theme.palette.accent));
                })
                .unwrap();
        }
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
