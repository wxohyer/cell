//! A retained player above the model's clips. Only the document advances the clock.
use super::*;
use eui::{
    ButtonShape, ButtonVisual, FontRole, Frame, FrameContainer, Icon, Switch, Tooltip,
    TypographyDecorations, widgets::HorizontalAlignment,
};
use math::{CornerRadii, Stroke};

const MUTED: Color32 = Color32::from_rgb(158, 171, 188);
const CLIPS: &str = "模型自带片段";

fn current(data: &ModelControlDetails) -> (&str, f64) {
    data.active_clip
        .and_then(|index| data.clips.get(index))
        .map_or(("未选择片段", 0.), |(name, duration)| {
            (name, *duration)
        })
}

fn clip_time(data: &ModelControlDetails) -> String {
    format!("{:.2} / {:.2} s", data.clip_time, current(data).1)
}

fn progress(data: &ModelControlDetails) -> f32 {
    let duration = current(data).1;
    if duration > 0. {
        (data.clip_time / duration).clamp(0., 1.) as f32
    } else {
        0.
    }
}

fn status(data: &ModelControlDetails) -> &'static str {
    let duration = current(data).1;
    if data.active_clip.is_none() {
        "待选择"
    } else if duration <= 0. {
        "静态"
    } else if data.playing {
        "播放中"
    } else if data.clip_time >= duration {
        "已结束"
    } else if data.clip_time > 0. {
        "已暂停"
    } else {
        "待播放"
    }
}

fn speed_index(data: &ModelControlDetails) -> usize {
    SPEEDS
        .iter()
        .position(|&speed| speed == data.speed)
        .unwrap_or(2)
}

fn play_icon(play: &mut Button, name: &str, playing: bool) {
    let (verb, icon) = if playing {
        ("暂停", "cell/actions/pause")
    } else {
        ("播放", "cell/actions/play")
    };
    play.set_icon_ref(Some(IconRef::from_static(icon)));
    play.set_semantics_label(Some(format!("{verb} {name}")));
}

fn transport(play: &mut Button, data: &ModelControlDetails) {
    play_icon(play, "当前片段", data.playing);
    play.set_enabled(current(data).1 > 0.);
}

fn muted(t: &eui::Theme) -> Color32 {
    if t.mode == eui::ThemeMode::Light {
        t.palette.muted
    } else {
        MUTED
    }
}
fn clip_frame(selected: bool, theme: &eui::Theme) -> Frame {
    let (fill, outline) = if theme.mode == eui::ThemeMode::Light {
        if selected {
            (theme.palette.selection_surface(), theme.palette.accent)
        } else {
            (theme.palette.field, theme.palette.border)
        }
    } else if selected {
        (Color32::from_rgb(57, 46, 35), GOLD)
    } else {
        (Color32::from_rgb(29, 36, 46), Color32::from_rgb(55, 65, 78))
    };
    Frame::none()
        .with_fill(fill)
        .with_stroke(Stroke::new(1., outline))
        .with_rounding(6.)
}

fn status_style(state: &mut Label, playing: bool) {
    fn customize<const PLAYING: bool>(t: &eui::Theme, s: &mut eui::widgets::LabelStyle) {
        label_style(s, 11., true);
        s.text_color = if PLAYING { accent(t) } else { muted(t) };
        s.text_align = HorizontalAlignment::Right;
        s.padding.y = 2.;
    }
    state.set_theme_style(if playing {
        customize::<true>
    } else {
        customize::<false>
    });
}
fn play_style(play: &mut Button, active: bool) {
    fn customize<const ACTIVE: bool>(t: &eui::Theme, s: &mut eui::ButtonStyle) {
        button_style(s);
        s.min_size = Vec2::splat(36.);
        s.shadow = None;
        s.corner_radii = CornerRadii::same(5.);
        let (fill, text, ink) = if t.mode == eui::ThemeMode::Light {
            (
                t.palette.selection_surface(),
                t.palette.accent,
                t.palette.on_accent,
            )
        } else {
            (
                Color32::from_rgb(68, 52, 34),
                WARM_TEXT,
                Color32::from_rgb(43, 32, 20),
            )
        };
        s.normal = ButtonVisual::new(
            Color32::transparent(),
            if ACTIVE { accent(t) } else { muted(t) },
            None,
        );
        s.hover = ButtonVisual::new(fill, text, None);
        s.focus = s.hover;
        s.pressed = ButtonVisual::new(accent(t), ink, None);
    }
    play.set_theme_style(if active {
        customize::<true>
    } else {
        customize::<false>
    });
}
impl Page<'_> {
    pub(super) fn animation(&mut self) {
        if !self.data.clips.is_empty() {
            self.player();
            self.group("播放设置", true, Self::playback_settings);
        }
        self.group(CLIPS, true, |page| {
            if page.data.clips.is_empty() {
                let mut row = HBox::new();
                row.set_padding(Vec2::new(6., 12.));
                row.set_spacing(10.);
                let mut icon = Icon::from_ref(IconRef::from_static("cell/resources/animation"));
                icon.set_theme_style(|t, s| s.color = muted(t));
                row.push(sized(icon, Some(24.), 24.));
                flexible(&mut row, label("此模型没有动画片段"), 16.);
                block(&mut page.body, row, 48.);
            }
            for (index, (name, duration)) in page.data.clips.iter().enumerate() {
                page.clip_row(index, name, *duration);
            }
        });
        self.groups
            .item_mut(CLIPS)
            .unwrap()
            .set_extra(format!("{} 个", self.data.clips.len()));
    }

    fn player(&mut self) {
        let mut play = button("", false);
        play.set_shape(ButtonShape::Circle);
        transport(&mut play, self.data);

        play.set_theme_style(|theme, style| {
            button_style(style);
            let ink = if theme.mode == eui::ThemeMode::Light {
                theme.palette.on_accent
            } else {
                Color32::from_rgb(43, 32, 20)
            };
            style.min_size = Vec2::splat(40.);
            style.shadow = None;
            style.normal = ButtonVisual::new(accent(theme), ink, None);
            if theme.mode == eui::ThemeMode::Light {
                style.hover = ButtonVisual::new(
                    eui::ThemePalette::blend(theme.palette.accent, theme.palette.text, 0.14),
                    ink,
                    None,
                );
                style.focus = style.hover;
                style.pressed = style.hover;
            } else {
                style.hover = ButtonVisual::new(WARM_TEXT, ink, None);
                style.focus = style.hover;
                style.pressed = ButtonVisual::new(Color32::from_rgb(203, 144, 73), ink, None);
            }
        });
        self.bindings.push((play.id(), Binding::ClipTransport));

        let mut title = texture_name(current(self.data).0);
        title.set_decorations(TypographyDecorations {
            strong: true,
            ..Default::default()
        });
        title.set_theme_style(|t, s| {
            s.font_size = 15.;
            s.line_height = 1.3;
            s.inline_padding = Vec2::ZERO;
            if t.mode == eui::ThemeMode::Dark {
                s.color = WARM_TEXT
            }
        });
        self.bindings.push((title.id(), Binding::ClipTitle));
        let mut timing = Label::new(clip_time(self.data));
        timing.set_theme_style(|t, s| {
            label_style(s, 12., false);
            s.font_role = FontRole::Monospace;
            s.text_color = muted(t);
        });
        self.bindings.push((timing.id(), Binding::ClipTime));
        let mut state = Label::new(status(self.data));
        status_style(&mut state, self.data.playing);
        self.bindings.push((state.id(), Binding::ClipStatus));
        let mut headline = HBox::new();
        headline.set_padding(Vec2::ZERO);
        headline.set_spacing(8.);
        flexible(&mut headline, title, 21.);
        headline.push(sized(state, Some(38.), 20.));
        let mut details = VBox::new();
        details.set_padding(Vec2::ZERO);
        details.set_spacing(3.);
        block(&mut details, headline, 21.);
        block(&mut details, timing, 17.);
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(9.);
        row.push(sized(play, Some(40.), 40.));
        flexible(&mut row, details, 41.);
        let mut bar = ProgressBar::new(0., 1.);
        bar.set_show_info(false);
        bar.set_animate(false);
        bar.set_status(eui::ProgressStatus::Normal);
        bar.set_value(progress(self.data));
        bar.set_info_text(Some("播放进度".into()))
            .expect("valid progress label");
        bar.set_theme_style(|t, s| {
            s.fill_color = accent(t);
            if t.mode == eui::ThemeMode::Dark {
                s.background = Color32::from_rgb(62, 72, 86);
            }
        });
        self.bindings.push((bar.id(), Binding::ClipProgress));
        let mut player = VBox::new();
        player.set_padding(Vec2::new(12., 12.));
        player.set_spacing(10.);
        block(&mut player, row, 41.);
        block(&mut player, bar, 5.);
        block(&mut self.body, player, 80.);
    }

    fn playback_settings(&mut self) {
        let mut speed =
            SegmentedControl::from_items(SPEEDS.map(|speed| SegmentItem::new(format!("{speed}×"))));
        speed.set_controlled(true);
        speed.set_block(true);
        speed.set_selected_index(speed_index(self.data));
        speed.set_semantics_label(Some("播放速度".into()));
        speed.set_theme_style(|t, style| {
            style.min_size = Vec2::new(0., 28.);
            style.min_segment_size = Vec2::new(0., 24.);
            style.segment_padding = Vec2::new(1., 0.);
            style.font_size = 11.;
            if t.mode == eui::ThemeMode::Dark {
                style.visuals.selected.fill = Color32::from_rgb(68, 52, 34);
                style.visuals.selected.text = WARM_TEXT;
                style.visuals.selected.border = Some(GOLD);
            }
        });
        self.bindings.push((speed.id(), Binding::Speed));
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(6.);
        let caption = padded_label("倍速");
        row.push(sized(caption, Some(28.), 28.));
        flexible(&mut row, speed, 28.);
        block(&mut self.body, row, 28.);

        let mut looping = Switch::new();
        looping.set_checked(self.data.looping);
        looping.set_semantics_label(Some("循环当前片段".into()));
        looping.set_theme_style(|t, s| {
            if t.mode == eui::ThemeMode::Dark {
                s.background_on = GOLD;
                s.background_on_hover = WARM_TEXT;
                s.knob_color_on = Color32::from_rgb(43, 32, 20);
            }
        });
        self.bindings.push((looping.id(), Binding::Loop));
        let mut row = HBox::new();
        row.set_padding(Vec2::new(0., 2.));
        flexible(&mut row, label("循环播放"), 17.);
        row.push(sized(looping, Some(44.), 22.));
        block(&mut self.body, row, 26.);
    }

    fn clip_row(&mut self, index: usize, name: &str, duration: f64) {
        let mut copy = HBox::new();
        copy.set_padding(Vec2::new(9., 0.));
        copy.set_spacing(6.);
        let mut number = Typography::text(format!("{:02}", index + 1));
        number.set_theme_style(|t, style| {
            style.font_size = 11.;
            style.line_height = 1.3;
            style.font_role = FontRole::Monospace;
            style.color = muted(t);
            style.margin_top = 11.;
        });
        copy.push(sized(number, Some(19.), 36.));
        let mut title = texture_name(name);
        title.set_theme_style(|_, s| {
            s.font_size = 13.;
            s.line_height = 1.3;
            s.inline_padding = Vec2::ZERO;
        });
        flexible(&mut copy, title, 17.);
        let mut length = Label::new(format!("{duration:.2} s"));
        length.set_theme_style(|t, s| {
            label_style(s, 11., false);
            s.font_role = FontRole::Monospace;
            s.text_color = muted(t);
            s.text_align = HorizontalAlignment::Right;
            s.padding.y = 11.;
        });
        copy.push(sized(length, Some(54.), 36.));

        let fill = OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            ..Default::default()
        };
        let mut select = self.command("", None, false, ModelControlAction::SelectClip(index));
        select.set_semantics_label(Some(format!("选择 {name}")));
        select.set_theme_style(|t, s| {
            button_style(s);
            s.shadow = None;
            let ink = accent(t);
            let hover = if t.mode == eui::ThemeMode::Light {
                ink
            } else {
                Color32::from_rgb(255, 222, 170)
            };
            s.normal = ButtonVisual::new(Color32::transparent(), ink, None);
            s.hover = ButtonVisual::new(hover.with_alpha(20), ink, None);
            s.pressed = ButtonVisual::new(hover.with_alpha(40), ink, None);
            s.focus = s.hover;
            s.focus.border_color = Some(ink);
        });
        let mut overlay = OverlayPanel::new();
        overlay.push(copy, fill).expect("clip information");
        overlay
            .push(Tooltip::new(Box::new(select), name), fill)
            .expect("clip selection");

        let mut play = self.command("", None, false, ModelControlAction::PlayClip(index));
        let active = self.data.active_clip == Some(index);
        play_icon(&mut play, name, active && self.data.playing);
        play.set_enabled(duration > 0.);
        play_style(&mut play, active);
        let mut row = HBox::new();
        row.set_padding(Vec2::ZERO);
        row.set_spacing(0.);
        flexible(&mut row, overlay, 36.);
        row.push(sized(play, Some(36.), 36.));
        let card = FrameContainer::new(clip_frame(active, self.theme), Box::new(row));
        self.bindings.push((card.id(), Binding::ClipRow(index)));
        block(&mut self.body, card, 38.);
    }
}

impl ModelControlsPanel {
    pub(in crate::model_controls) fn sync_animation_widget(
        &self,
        scene: &mut UiScene,
        id: WidgetId,
        binding: Binding,
        data: &ModelControlDetails,
        palette_changed: bool,
    ) {
        let theme = scene.theme();
        let old = &self.details;
        let changed = data.active_clip != old.active_clip;
        let playback = changed || data.playing != old.playing;
        let time = changed || data.clip_time != old.clip_time;
        match binding {
            Binding::ClipRow(index)
                if palette_changed
                    || changed && [old.active_clip, data.active_clip].contains(&Some(index)) =>
            {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<FrameContainer>()
                        .unwrap()
                        .set_frame(clip_frame(data.active_clip == Some(index), &theme));
                });
            }
            Binding::Button(ModelControlAction::PlayClip(index))
                if playback && [old.active_clip, data.active_clip].contains(&Some(index)) =>
            {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    let play = w.as_any_mut().downcast_mut::<Button>().unwrap();
                    let active = data.active_clip == Some(index);
                    play_icon(play, &data.clips[index].0, active && data.playing);
                    play_style(play, active);
                    play.apply_theme(&theme);
                });
            }
            Binding::ClipTransport if playback => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    transport(w.as_any_mut().downcast_mut::<Button>().unwrap(), data);
                });
            }
            Binding::ClipTitle if changed => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<Typography>()
                        .unwrap()
                        .set_text(current(data).0);
                });
            }
            Binding::ClipStatus if status(old) != status(data) => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    let state = w.as_any_mut().downcast_mut::<Label>().unwrap();
                    state.set_text(status(data));
                    status_style(state, data.playing);
                    state.apply_theme(&theme);
                });
            }
            Binding::ClipProgress if time => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<ProgressBar>()
                        .unwrap()
                        .set_value(progress(data));
                });
            }
            Binding::ClipTime if time => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<Label>()
                        .unwrap()
                        .set_text(clip_time(data));
                });
            }
            Binding::Speed if data.speed != old.speed => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<SegmentedControl>()
                        .unwrap()
                        .set_selected_index(speed_index(data));
                });
            }
            Binding::Loop if data.looping != old.looping => {
                scene.with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<Switch>()
                        .unwrap()
                        .set_checked(data.looping);
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ModelControlAction::{PlayClip, SelectClip};

    fn show(panel: &mut ModelControlsPanel, scene: &mut UiScene, data: &ModelControlDetails) {
        panel.sync_view(
            scene,
            Some(panel.document.unwrap_or_else(ExternalImageId::new)),
            ModelControlState {
                tab: ControlTab::Animation,
                ..Default::default()
            },
            data.clone(),
        );
    }

    fn bound(panel: &ModelControlsPanel, matches: impl Fn(Binding) -> bool) -> WidgetId {
        panel
            .bindings
            .iter()
            .find_map(|&(id, binding)| matches(binding).then_some(id))
            .unwrap()
    }

    #[test]
    fn clip_names_and_play_controls_keep_distinct_targets_on_a_narrow_sidebar() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        scene.set_root_slot_layout(true);
        let long_name = "Exhaust_排气冲程_".repeat(8);
        let data = ModelControlDetails {
            clips: vec![(long_name.clone(), 2.), ("Power".into(), 2.)],
            active_clip: Some(0),
            speed: 1.,
            ..Default::default()
        };
        show(&mut panel, &mut scene, &data);
        let select = bound(&panel, |b| matches!(b, Binding::Button(SelectClip(0))));
        let play = bound(&panel, |b| matches!(b, Binding::Button(PlayClip(0))));
        let title = bound(&panel, |b| matches!(b, Binding::ClipTitle));
        let speed = bound(&panel, |b| matches!(b, Binding::Speed));
        for width in [240., 290., 380.] {
            scene.update(Vec2::new(width, 700.), Default::default());
            for (id, action) in [(select, SelectClip(0)), (play, PlayClip(0))] {
                let rect = scene.with_widget(id, |w| w.bounds()).unwrap();
                assert!(rect.width() >= 32. && rect.max.x <= width, "{rect:?}");
                assert_eq!(
                    scene.hit_test_widget(rect.min + rect.size() * 0.5),
                    Some(id)
                );
                assert_eq!(
                    panel.action(&UiAction::new(id, UiActionKind::Activated)),
                    Some(action)
                );
            }
            scene
                .with_widget(title, |w| {
                    let title = w.as_any().downcast_ref::<Typography>().unwrap();
                    assert!(title.is_ellipsized());
                    assert_eq!(title.text_content(), long_name);
                })
                .unwrap();
            scene
                .with_widget(speed, |w| {
                    let speed = w.as_any().downcast_ref::<SegmentedControl>().unwrap();
                    for segment in speed.segments() {
                        assert_eq!(
                            speed.display_label(segment.id),
                            Some(segment.label.as_str())
                        );
                    }
                })
                .unwrap();
        }
    }

    #[test]
    fn player_follows_the_active_clip_without_replacing_widgets() {
        let (root, mut panel) = ModelControlsPanel::new();
        let mut scene = UiScene::from_boxed(root);
        let mut data = ModelControlDetails::default();
        show(&mut panel, &mut scene, &data);
        assert!(panel.bindings.is_empty());
        data.clips = vec![("Pose".into(), 0.), ("Cycle_720".into(), 8.)];
        data.active_clip = Some(0);
        data.speed = 1.;
        show(&mut panel, &mut scene, &data);
        let player = bound(&panel, |b| matches!(b, Binding::ClipTransport));
        let progress = bound(&panel, |b| matches!(b, Binding::ClipProgress));
        let position = bound(&panel, |b| matches!(b, Binding::ClipTime));
        let state = bound(&panel, |b| matches!(b, Binding::ClipStatus));
        let play = bound(&panel, |b| matches!(b, Binding::Button(PlayClip(1))));
        let pose = bound(&panel, |b| matches!(b, Binding::Button(PlayClip(0))));
        let read = |scene: &UiScene, id| {
            scene
                .with_widget(id, |w| w.semantics().label.unwrap())
                .unwrap()
        };
        for id in [pose, player] {
            assert_eq!(scene.with_widget(id, |w| w.is_enabled()), Some(false));
        }
        data.active_clip = Some(1);
        data.playing = true;
        data.clip_time = 4.;
        show(&mut panel, &mut scene, &data);
        assert_eq!(
            panel.action(&UiAction::new(player, UiActionKind::Activated)),
            Some(PlayClip(1))
        );
        assert_eq!(read(&scene, play), "暂停 Cycle_720");
        assert_eq!(read(&scene, position), "4.00 / 8.00 s");
        assert_eq!(read(&scene, state), "播放中");
        assert_eq!(
            scene.with_widget(progress, |w| w
                .as_any()
                .downcast_ref::<ProgressBar>()
                .unwrap()
                .percent()),
            Some(50.)
        );
        data.playing = false;
        show(&mut panel, &mut scene, &data);
        assert_eq!(read(&scene, play), "播放 Cycle_720");
        assert_eq!(read(&scene, state), "已暂停");
        data.clip_time = 8.;
        show(&mut panel, &mut scene, &data);
        assert_eq!(read(&scene, state), "已结束");
    }
}
