//! The selected view is derived from the orbit. Moving off a preset clears its highlight.
use super::*;
use eui::widgets::{SliderHandleShape, SliderMark};

fn selected_preset(camera: [f32; 5]) -> Option<usize> {
    CAMERA_PRESETS.iter().position(|&(_, yaw, pitch)| {
        (f64::from(camera[1]) - yaw).abs() < 0.5 && (f64::from(camera[2]) - pitch).abs() < 0.5
    })
}

fn heading(selected: Option<usize>) -> String {
    format!(
        "{}机位",
        selected.map_or("自由", |index| CAMERA_PRESETS[index].0)
    )
}

impl Page<'_> {
    pub(super) fn camera(&mut self) {
        let selected = selected_preset(self.data.camera);
        let mut summary = HBox::new();
        summary.set_padding(Vec2::new(12., 6.));
        let title = heading_label(heading(selected));
        self.bindings.push((title.id(), Binding::CameraHeading));
        flexible(&mut summary, title, 21.);
        let mut reset = self.command(
            "重置",
            Some("cell/actions/reset"),
            false,
            ModelControlAction::ResetCamera,
        );
        reset.set_semantics_label(Some("恢复默认相机".into()));
        summary.push(sized(reset, Some(66.), 25.));
        block(&mut self.body, summary, 39.);

        self.group("观察机位", true, |page| page.camera_cards(selected));
        self.group("镜头", true, |page| {
            page.camera_parameter(
                "垂直视场角（°）",
                CameraField::Fov,
                &[15, 30, 45, 60, 75, 90],
            );
        });
        self.group("环绕角度", true, |page| {
            page.camera_parameter("方位角（°）", CameraField::Yaw, &[-180, -90, 0, 90, 180]);
            page.camera_parameter("仰角（°）", CameraField::Pitch, &[-90, -45, 0, 45, 90]);
        });
        self.group("构图", true, |page| {
            page.camera_parameter("观察距离", CameraField::Distance, &[]);
            page.camera_parameter("目标高度", CameraField::Height, &[]);
        });
    }

    fn camera_cards(&mut self, selected: Option<usize>) {
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(5.);
        for (index, (name, yaw, _)) in CAMERA_PRESETS.into_iter().enumerate() {
            let active = selected == Some(index);
            let mut card = VBox::new();
            card.set_padding(Vec2::ZERO);
            card.set_spacing(0.);
            let mut image = Image::new(self.art.cameras[index]);
            let style = image.style_mut();
            style.draw = ImageDrawType::Simple(ImageFit::Cover);
            style.background = Some(Color32::from_rgb(29, 36, 46));
            style.desired_size = Some(Vec2::new(512., 62.));
            block(&mut card, image, 62.);
            let mut caption = Label::new(format!("{name} {yaw}°"));
            set_card_caption::<false>(&mut caption, active);
            self.bindings
                .push((caption.id(), Binding::CameraCaption(index)));
            block(&mut card, caption, 23.);
            let overlay =
                self.preset_card(card, name, active, ModelControlAction::CameraPreset(index));
            flexible(&mut row, overlay, 85.);
        }
        block(&mut self.body, row, 85.);
    }

    fn camera_parameter(&mut self, title: &str, field: CameraField, ticks: &[i16]) {
        let ((min, max), step) = field.range_and_step(self.data.camera_range);
        let value = self.data.camera[field as usize];
        let binding = Binding::Scalar(Scalar::Camera(field));
        let angular = !ticks.is_empty();
        let width = if angular { 94. } else { 138. };
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(4.);
        let mut caption = label(title);
        let mut number = InputNumber::new();
        number.set_field_label(caption.field_label());
        number.set_bounds(Some(min.into()), Some(max.into()));
        number.set_step(step.into());
        number.set_format(if angular { "0.0" } else { "0.0000" });
        number.set_value(value.into());
        fn numeric<const WIDTH: u8>(
            theme: &eui::Theme,
            style: &mut eui::widgets::InputNumberStyle,
        ) {
            style.size = Vec2::new(WIDTH as f32, 25.);
            style.padding = Vec2::new(5., 3.);
            style.font_size = 12.;
            style.spinner_width = 15.;
            style.focused_border_color = accent(theme);
        }
        number.set_theme_style(if angular {
            numeric::<94>
        } else {
            numeric::<138>
        });
        self.bindings.push((number.id(), binding));
        flexible(&mut row, caption, 17.);
        row.push(sized(number, Some(width), 25.));

        let mut slider = Slider::new(min, max);
        slider.set_theme_style(|theme, style| {
            style.preferred_size = Vec2::new(180., 22.);
            style.padding.x = 12.;
            style.track_height = 2.;
            if theme.mode == eui::ThemeMode::Dark {
                style.track_color = Color32::from_rgb(74, 85, 99);
                style.rail_hover_color = Color32::from_rgb(95, 107, 122);
                style.fill_color = Color32::from_rgb(182, 139, 84);
                style.fill_hover_color = GOLD;
                style.handle_color = GOLD;
                style.handle_hover_color = Color32::from_rgb(255, 222, 170);
                style.handle_drag_color = style.handle_hover_color;
            }
            style.handle_border_color = None;
            style.handle_shape = SliderHandleShape::Rect {
                size: Vec2::new(5., 14.),
                corner_radii: math::CornerRadii::same(1.5),
            };
            style.focus_ring_color = accent(theme);
            style.dot_size = 5.;
            style.mark_font_size = 10.;
            if theme.mode == eui::ThemeMode::Dark {
                style.mark_color = Color32::from_rgb(162, 173, 187);
                style.mark_active_color = Color32::from_rgb(226, 195, 152);
            }
        });
        slider.set_step(Some(step));
        if angular {
            slider.set_marks(
                ticks
                    .iter()
                    .map(|&v| SliderMark::new(f32::from(v), v.to_string()))
                    .collect(),
            );
            slider.set_tooltip_format("{}°");
        }
        slider.set_value(value);
        self.bindings.push((slider.id(), binding));

        // Let the scale span the inspector, leaving enough space for signed four-decimal values.
        let mut control = VBox::new();
        control.set_padding(Vec2::ZERO);
        control.set_spacing(0.);
        block(&mut control, row, 25.);
        let height = if angular { 39. } else { 22. };
        block(&mut control, slider, height);
        block(&mut self.body, control, 25. + height);
    }
}

impl ModelControlsPanel {
    pub(in crate::model_controls) fn sync_camera_preset(
        &self,
        scene: &mut UiScene,
        camera: [f32; 5],
    ) {
        let theme = scene.theme();
        let old = selected_preset(self.details.camera);
        let next = selected_preset(camera);
        if old == next {
            return;
        }
        for &(id, binding) in &self.bindings {
            match binding {
                Binding::CameraHeading => {
                    scene.with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<Label>()
                            .unwrap()
                            .set_text(heading(next));
                    });
                }
                Binding::CameraCaption(index)
                | Binding::Button(ModelControlAction::CameraPreset(index))
                    if Some(index) == old || Some(index) == next =>
                {
                    scene.with_widget_mut_preserving_structure(id, |widget| {
                        let active = Some(index) == next;
                        if let Some(hit) = widget.as_any_mut().downcast_mut::<Button>() {
                            set_card_selected(hit, active);
                        } else if let Some(caption) = widget.as_any_mut().downcast_mut::<Label>() {
                            set_card_caption::<false>(caption, active);
                        }
                        widget.apply_theme(&theme);
                    });
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_cards_activate_across_their_images_and_captions_and_numbers_fit() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        scene.set_root_slot_layout(true);
        panel.sync_view(
            &mut scene,
            Some(ExternalImageId::new()),
            ModelControlState {
                tab: ControlTab::Camera,
                ..Default::default()
            },
            ModelControlDetails {
                camera: [45., 45., 18., 12345.125, -12345.625],
                camera_range: [(0.05, 50000.), (-20000., 20000.)],
                ..Default::default()
            },
        );
        for width in [240., 290., 380.] {
            scene.update(Vec2::new(width, 760.), eui::UiInput::default());
            let mut cards = Vec::new();
            let mut fields = Vec::new();
            for &(id, binding) in &panel.bindings {
                let bounds = scene.with_widget(id, |w| w.bounds()).unwrap();
                assert!(bounds.min.x >= 0. && bounds.max.x <= width, "{bounds:?}");
                match binding {
                    Binding::Button(ModelControlAction::CameraPreset(index)) => {
                        assert!(panel.art.cameras[index].is_some());
                        assert!(bounds.width() > 55. && bounds.height() >= 80.);
                        assert_eq!(
                            scene.hit_test_widget(bounds.min + Vec2::splat(12.)),
                            Some(id)
                        );
                        assert_eq!(
                            scene.hit_test_widget(bounds.max - Vec2::splat(12.)),
                            Some(id)
                        );
                        let activate = UiAction::new(id, UiActionKind::Activated);
                        assert_eq!(
                            panel.action(&activate),
                            Some(ModelControlAction::CameraPreset(index))
                        );
                        cards.push(index);
                    }
                    Binding::CameraCaption(_) => {
                        let needed = scene.with_widget(id, |w| w.preferred_size().x).unwrap();
                        assert!(bounds.width() >= needed, "caption {needed} in {bounds:?}");
                    }
                    Binding::Button(ModelControlAction::ResetCamera) => {
                        let activate = UiAction::new(id, UiActionKind::Activated);
                        assert_eq!(
                            panel.action(&activate),
                            Some(ModelControlAction::ResetCamera)
                        );
                    }
                    Binding::Scalar(Scalar::Camera(field)) => {
                        scene
                            .with_widget(id, |widget| {
                                if let Some(number) = widget.as_any().downcast_ref::<InputNumber>()
                                {
                                    fields.push(field);
                                    let style = number.style();
                                    let available =
                                        bounds.width() - 2. * style.padding.x - style.spinner_width;
                                    let text = match field {
                                        CameraField::Distance | CameraField::Height => {
                                            assert_eq!(number.format(), Some("0.0000"));
                                            format!("{:.4}", number.value())
                                        }
                                        _ => format!("{:.1}", number.value()),
                                    };
                                    let needed = label(text).preferred_size().x;
                                    assert!(
                                        needed > 0. && available >= needed,
                                        "{field:?} {needed} in {available}"
                                    );
                                } else {
                                    assert!(bounds.width() > width - 60., "{field:?} {bounds:?}");
                                }
                            })
                            .unwrap();
                    }
                    _ => {}
                }
            }
            assert_eq!(cards, [0, 1, 2]);
            assert_eq!(
                fields,
                [
                    CameraField::Fov,
                    CameraField::Yaw,
                    CameraField::Pitch,
                    CameraField::Distance,
                    CameraField::Height
                ]
            );
        }
    }
}
