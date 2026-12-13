//! 粒子编辑器底部独立「粒子曲线」面板：左右并排展示尺寸曲线（Size Over Life）与颜色渐变（Color Over Life）。
use super::curve_preview::{ColorRampWidget, SizeCurveWidget};
use super::hierarchy::ParticleSelection;
use cell_3d::effects::EffectAsset;
use eui::{
    UiAction, UiActionKind, UiActionValue, UiScene, UiSelectionKey, WidgetId, WidgetRef,
    WidgetVisibility,
};
use math::Vec2;

#[derive(Clone, Debug, PartialEq)]
pub enum ParticleCurveAction {
    SelectSizeKey(usize),
    AddSizeKey,
    RemoveSizeKey,
    BeginNumericEdit,
    CommitNumericEdit,
    CancelNumericEdit,
    SetSizeKeyU(f64, bool),
    SetSizeKeyVal(f64, bool),
    SelectColorKey(usize),
    AddColorKey,
    RemoveColorKey,
    SetColorKeyU(f64, bool),
    SetColorChannel(usize, f64, bool),
}

/// 底部面板「粒子曲线」页签控件。
pub struct ParticleCurvePanel {
    empty_section: WidgetId,
    empty_label: WidgetId,
    editor_section: WidgetId,
    size_curve_preview: WidgetId,
    size_key_select: WidgetId,
    size_key_add: WidgetId,
    size_key_remove: WidgetId,
    size_key_u: WidgetId,
    size_key_val: WidgetId,
    color_ramp_preview: WidgetId,
    color_key_select: WidgetId,
    color_key_add: WidgetId,
    color_key_remove: WidgetId,
    color_key_u: WidgetId,
    color_r: WidgetId,
    color_g: WidgetId,
    color_b: WidgetId,
    color_a: WidgetId,
    option_generation: u64,
    editing: Option<WidgetId>,
}

impl ParticleCurvePanel {
    pub fn new() -> (WidgetRef, Self) {
        let mut root = eui::VBox::new();
        root.set_padding(Vec2::new(10., 8.));
        root.set_spacing(6.);

        let mut empty_box = eui::VBox::new();
        empty_box.set_padding(Vec2::new(6., 12.));
        let empty_label = empty_box.push(eui::Label::new(
            "请在左侧「粒子层级」中选择一个发射器以编辑生命周期曲线。",
        ));
        let empty_section = push_vis(&mut root, Box::new(empty_box), true);

        // 并排两栏：左列尺寸曲线，右列颜色渐变
        let mut columns = eui::HBox::new();
        columns.set_padding(Vec2::ZERO);
        columns.set_spacing(16.);

        // 左列：尺寸曲线 (Size Over Life)
        let mut size_col = eui::VBox::new();
        size_col.set_padding(Vec2::ZERO);
        size_col.set_spacing(6.);
        let (size_key_select, size_key_add, size_key_remove) =
            curve_header(&mut size_col, "尺寸曲线");

        let size_curve_preview = size_col.push(SizeCurveWidget::new());

        let mut size_fields = eui::HBox::new();
        size_fields.set_padding(Vec2::ZERO);
        size_fields.set_spacing(6.);
        size_fields.push(eui::Label::new("位置 u"));
        let size_key_u = push_num(&mut size_fields, 0.001, 0.999, 0.05);
        size_fields.push(eui::Label::new("尺寸"));
        let size_key_val = push_num(&mut size_fields, 0., 10., 0.02);
        size_col.push(size_fields);
        stretch_vbox(&mut size_col);

        // 右列：颜色渐变 (Color Over Life)
        let mut color_col = eui::VBox::new();
        color_col.set_padding(Vec2::ZERO);
        color_col.set_spacing(6.);
        let (color_key_select, color_key_add, color_key_remove) =
            curve_header(&mut color_col, "颜色渐变");

        let color_ramp_preview = color_col.push(ColorRampWidget::new());

        let mut position = eui::HBox::new();
        position.set_padding(Vec2::ZERO);
        position.set_spacing(6.);
        position.push(eui::Label::new("位置 u"));
        let color_key_u = push_num(&mut position, 0.001, 0.999, 0.05);
        color_col.push(position);

        let mut channels = eui::HBox::new();
        channels.set_padding(Vec2::ZERO);
        channels.set_spacing(6.);
        let [color_r, color_g, color_b, color_a] = ["R", "G", "B", "A"].map(|label| {
            channels.push(eui::Label::new(label));
            push_num(&mut channels, 0., 1., 0.02)
        });
        color_col.push(channels);
        stretch_vbox(&mut color_col);

        // 两栏最少要容纳帧选择和两个操作。更窄的停靠区由外层滚动，避免控件跨栏。
        for column in [size_col, color_col] {
            let mut slot = eui::LinearSlot {
                grow: 1.,
                cross_align: eui::Align::Stretch,
                ..Default::default()
            };
            slot.item.limits.min.x = 320.;
            columns
                .add_child_with_slot(Box::new(column), slot)
                .expect("curve column slot");
        }

        let editor_section = push_vis(&mut root, Box::new(columns), false);
        stretch_vbox(&mut root);

        let mut scroll = eui::widgets::ScrollView::with_content(Box::new(root));
        scroll.set_allow_horizontal_scroll(true);

        (
            Box::new(scroll),
            Self {
                empty_section,
                empty_label,
                editor_section,
                size_curve_preview,
                size_key_select,
                size_key_add,
                size_key_remove,
                size_key_u,
                size_key_val,
                color_ramp_preview,
                color_key_select,
                color_key_add,
                color_key_remove,
                color_key_u,
                color_r,
                color_g,
                color_b,
                color_a,
                option_generation: 0,
                editing: None,
            },
        )
    }

    pub fn retire_inputs(&mut self, scene: &mut UiScene) {
        self.editing = None;
        for id in self.number_ids() {
            scene.with_widget_mut_preserving_structure(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::InputNumber>()
                    .unwrap()
                    .cancel_edit();
            });
            scene.retire_widget_edit_session(id, true);
        }
    }

    pub fn sync(
        &mut self,
        scene: &mut UiScene,
        asset: Option<&EffectAsset>,
        selected: &ParticleSelection,
        size_key_index: usize,
        color_key_index: usize,
        enabled: bool,
    ) {
        let emitter = match (asset, selected) {
            (Some(a), ParticleSelection::Emitter(ei)) => a.emitters.get(*ei),
            _ => None,
        };
        let Some(e) = emitter else {
            set_vis(scene, self.empty_section, true);
            set_vis(scene, self.editor_section, false);
            let msg = if asset.is_none() {
                "正在读取粒子资源…"
            } else {
                "请在左侧「粒子层级」中选择一个发射器以编辑生命周期曲线。"
            };
            scene.with_widget_mut_preserving_structure(self.empty_label, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(msg);
            });
            return;
        };

        set_vis(scene, self.empty_section, false);
        set_vis(scene, self.editor_section, true);

        let opt_gen = self.option_generation;
        let size_idx = size_key_index.min(e.size_over_life.len().saturating_sub(1));
        let color_idx = color_key_index.min(e.color_over_life.len().saturating_sub(1));

        scene.with_widget_mut_preserving_structure(self.size_curve_preview, |w| {
            w.as_any_mut()
                .downcast_mut::<SizeCurveWidget>()
                .unwrap()
                .set_curve(&e.size_over_life, size_idx);
        });
        let size_opts: Vec<_> = e
            .size_over_life
            .iter()
            .enumerate()
            .map(|(i, k)| {
                eui::SelectOption::new(
                    format!("{opt_gen}:{i}"),
                    format!("#{} · {:.0}%", i + 1, k.u * 100.),
                )
            })
            .collect();
        set_select(
            scene,
            self.size_key_select,
            size_opts,
            Some(&format!("{opt_gen}:{size_idx}")),
            enabled,
        );
        set_btn_enabled(scene, self.size_key_add, enabled && e.size_over_life.len() < 16);
        set_btn_enabled(
            scene,
            self.size_key_remove,
            enabled && size_idx > 0 && size_idx + 1 < e.size_over_life.len(),
        );

        sync_position(
            scene,
            self.size_key_u,
            e.size_over_life.get(size_idx).map(|key| key.u),
            size_idx > 0 && size_idx + 1 < e.size_over_life.len(),
            enabled,
        );
        let size_val = e.size_over_life.get(size_idx).map(|k| k.value);
        sync_num(scene, self.size_key_val, size_val, enabled);

        scene.with_widget_mut_preserving_structure(self.color_ramp_preview, |w| {
            w.as_any_mut()
                .downcast_mut::<ColorRampWidget>()
                .unwrap()
                .set_ramp(&e.color_over_life, color_idx);
        });
        let color_opts: Vec<_> = e
            .color_over_life
            .iter()
            .enumerate()
            .map(|(i, k)| {
                eui::SelectOption::new(
                    format!("{opt_gen}:{i}"),
                    format!("#{} · {:.0}%", i + 1, k.u * 100.),
                )
            })
            .collect();
        set_select(
            scene,
            self.color_key_select,
            color_opts,
            Some(&format!("{opt_gen}:{color_idx}")),
            enabled,
        );
        set_btn_enabled(
            scene,
            self.color_key_add,
            enabled && e.color_over_life.len() < 16,
        );
        set_btn_enabled(
            scene,
            self.color_key_remove,
            enabled && color_idx > 0 && color_idx + 1 < e.color_over_life.len(),
        );

        sync_position(
            scene,
            self.color_key_u,
            e.color_over_life.get(color_idx).map(|key| key.u),
            color_idx > 0 && color_idx + 1 < e.color_over_life.len(),
            enabled,
        );
        let rgba = e.color_over_life.get(color_idx).map(|k| k.value);
        sync_num(scene, self.color_r, rgba.map(|c| c[0]), enabled);
        sync_num(scene, self.color_g, rgba.map(|c| c[1]), enabled);
        sync_num(scene, self.color_b, rgba.map(|c| c[2]), enabled);
        sync_num(scene, self.color_a, rgba.map(|c| c[3]), enabled);
    }

    pub fn action(&mut self, action: &UiAction) -> Option<ParticleCurveAction> {
        let src = action.source;
        if action.kind == UiActionKind::Activated {
            if src == self.size_key_add {
                self.option_generation = self.option_generation.wrapping_add(1);
                return Some(ParticleCurveAction::AddSizeKey);
            }
            if src == self.size_key_remove {
                self.option_generation = self.option_generation.wrapping_add(1);
                return Some(ParticleCurveAction::RemoveSizeKey);
            }
            if src == self.color_key_add {
                self.option_generation = self.option_generation.wrapping_add(1);
                return Some(ParticleCurveAction::AddColorKey);
            }
            if src == self.color_key_remove {
                self.option_generation = self.option_generation.wrapping_add(1);
                return Some(ParticleCurveAction::RemoveColorKey);
            }
            return None;
        }

        if action.kind == UiActionKind::SelectionChanged {
            if src == self.size_curve_preview
                && let UiActionValue::Selection { index, .. } = action.value
            {
                return Some(ParticleCurveAction::SelectSizeKey(index));
            }
            if src == self.color_ramp_preview
                && let UiActionValue::Selection { index, .. } = action.value
            {
                return Some(ParticleCurveAction::SelectColorKey(index));
            }
            if src == self.size_key_select
                && let Some(idx) = self.parse_select_index(&action.value)
            {
                return Some(ParticleCurveAction::SelectSizeKey(idx));
            }
            if src == self.color_key_select
                && let Some(idx) = self.parse_select_index(&action.value)
            {
                return Some(ParticleCurveAction::SelectColorKey(idx));
            }
            return None;
        }

        if !self.number_ids().contains(&src) {
            return None;
        }
        if action.kind == UiActionKind::EditStarted {
            self.editing = Some(src);
            return Some(ParticleCurveAction::BeginNumericEdit);
        }
        if action.kind == UiActionKind::EditCancelled {
            if self.editing == Some(src) {
                self.editing = None;
                return Some(ParticleCurveAction::CancelNumericEdit);
            }
            return None;
        }
        if matches!(
            action.kind,
            UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented
                | UiActionKind::EditConfirmed
        ) {
            if self.editing != Some(src) {
                return None;
            }
            let commit = action.kind == UiActionKind::EditConfirmed;
            if commit {
                self.editing = None;
            }
            if let UiActionValue::Number(value) = action.value
                && value.is_finite()
            {
                if src == self.size_key_u {
                    return Some(ParticleCurveAction::SetSizeKeyU(value, commit));
                }
                if src == self.size_key_val {
                    return Some(ParticleCurveAction::SetSizeKeyVal(value, commit));
                }
                if src == self.color_key_u {
                    return Some(ParticleCurveAction::SetColorKeyU(value, commit));
                }
                if src == self.color_r {
                    return Some(ParticleCurveAction::SetColorChannel(0, value, commit));
                }
                if src == self.color_g {
                    return Some(ParticleCurveAction::SetColorChannel(1, value, commit));
                }
                if src == self.color_b {
                    return Some(ParticleCurveAction::SetColorChannel(2, value, commit));
                }
                if src == self.color_a {
                    return Some(ParticleCurveAction::SetColorChannel(3, value, commit));
                }
            }
            if commit {
                return Some(ParticleCurveAction::CommitNumericEdit);
            }
        }
        None
    }

    fn parse_select_index(&self, value: &UiActionValue) -> Option<usize> {
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = value
        else {
            return None;
        };
        let (gen_str, idx_str) = key.split_once(':')?;
        if gen_str.parse::<u64>().ok() != Some(self.option_generation) {
            return None;
        }
        idx_str.parse::<usize>().ok()
    }

    fn number_ids(&self) -> [WidgetId; 7] {
        [
            self.size_key_u,
            self.size_key_val,
            self.color_key_u,
            self.color_r,
            self.color_g,
            self.color_b,
            self.color_a,
        ]
    }

    #[cfg(test)]
    pub(crate) fn size_curve_preview_widget(&self) -> WidgetId {
        self.size_curve_preview
    }

    #[cfg(test)]
    pub(crate) fn color_ramp_preview_widget(&self) -> WidgetId {
        self.color_ramp_preview
    }

    #[cfg(test)]
    pub(crate) fn size_key_add_button(&self) -> WidgetId {
        self.size_key_add
    }

    #[cfg(test)]
    pub(crate) fn size_key_remove_button(&self) -> WidgetId {
        self.size_key_remove
    }

    #[cfg(test)]
    pub(crate) fn color_key_add_button(&self) -> WidgetId {
        self.color_key_add
    }

    #[cfg(test)]
    pub(crate) fn size_key_u_widget(&self) -> WidgetId {
        self.size_key_u
    }

    #[cfg(test)]
    pub(crate) fn size_key_val_widget(&self) -> WidgetId {
        self.size_key_val
    }

    #[cfg(test)]
    pub(crate) fn color_r_widget(&self) -> WidgetId {
        self.color_r
    }
}

fn curve_header(column: &mut eui::VBox, title: &str) -> (WidgetId, WidgetId, WidgetId) {
    let mut row = eui::HBox::new();
    row.set_padding(Vec2::ZERO);
    row.set_spacing(6.);
    row.push(eui::Label::new(title));
    let mut select = eui::Select::new(vec![]);
    select.set_theme_style(|_, style| style.size.x = 114.);
    let key = row.push(select);
    let add = row.push(eui::Button::new("加帧"));
    let remove = row.push(eui::Button::new("删帧"));
    column.push(row);
    (key, add, remove)
}

fn push_num(parent: &mut eui::HBox, min: f64, max: f64, step: f64) -> WidgetId {
    let mut input = eui::InputNumber::new();
    input.set_theme_style(|_, style| {
        // 横向滚动视图按首选宽度测量，排版时再由 grow 平分可用宽度。
        style.size.x = 56.;
        style.padding.x = 3.;
        style.spinner_width = 14.;
        style.font_size = 12.;
    });
    input.set_bounds(Some(min), Some(max));
    input.set_step(step);
    input.set_format("#.###");
    input.set_drag_to_adjust(true);
    parent
        .add_child_with_slot(
            Box::new(input),
            eui::LinearSlot {
                grow: 1.,
                ..Default::default()
            },
        )
        .expect("curve input slot")
}

fn sync_position(scene: &mut UiScene, id: WidgetId, u: Option<f64>, interior: bool, enabled: bool) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
        if !input.has_unconfirmed_edit() {
            // 端点只读，但必须显示真实位置。中间帧仍保留原来的可编辑范围。
            let (min, max) = if interior { (0.001, 0.999) } else { (0., 1.) };
            input.set_bounds(Some(min), Some(max));
            input.set_value(u.unwrap_or(0.));
        }
        input.set_enabled(enabled && interior && u.is_some());
    });
}

fn sync_num(scene: &mut UiScene, id: WidgetId, value: Option<f64>, enabled: bool) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
        if !input.has_unconfirmed_edit() {
            input.set_value(value.unwrap_or(0.));
        }
        input.set_enabled(enabled && value.is_some());
    });
}

fn push_vis(parent: &mut eui::VBox, child: WidgetRef, visible: bool) -> WidgetId {
    let mut vis = eui::Visibility::new(if visible {
        WidgetVisibility::Visible
    } else {
        WidgetVisibility::Collapsed
    });
    vis.set_child(child);
    parent.push(vis)
}

fn set_vis(scene: &mut UiScene, id: WidgetId, visible: bool) {
    let target = if visible {
        WidgetVisibility::Visible
    } else {
        WidgetVisibility::Collapsed
    };
    if scene.with_widget(id, |w| w.visibility()) != Some(target) {
        scene.with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Visibility>()
                .unwrap()
                .set_visibility(target);
        });
    }
}

fn set_btn_enabled(scene: &mut UiScene, id: WidgetId, enabled: bool) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::Button>()
            .unwrap()
            .set_enabled(enabled);
    });
}

fn set_select(
    scene: &mut UiScene,
    id: WidgetId,
    options: Vec<eui::SelectOption>,
    value: Option<&str>,
    enabled: bool,
) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        let s = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
        if s.options() != options {
            s.set_option_items(options);
        }
        s.set_value(value);
        s.set_enabled(enabled);
    });
}

fn stretch_vbox(panel: &mut eui::VBox) {
    let ids: Vec<_> = panel.children().iter().map(|child| child.id()).collect();
    let children: Vec<_> = ids
        .into_iter()
        .map(|id| panel.remove_child(id).expect("existing curve row"))
        .collect();
    for child in children {
        let row: WidgetRef = if child.layout_support() == eui::LayoutSupport::LegacyIntrinsic {
            let mut intrinsic_row = eui::VBox::new();
            intrinsic_row.set_padding(Vec2::ZERO);
            intrinsic_row.set_spacing(0.);
            intrinsic_row.add_child(child);
            Box::new(intrinsic_row)
        } else {
            child
        };
        panel
            .add_child_with_slot(
                row,
                eui::LinearSlot {
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                },
            )
            .expect("curve row wrapper supports exact layout");
    }
}

#[test]
fn keyframe_controls_stay_in_their_columns_at_dock_widths() {
    let (root, panel) = ParticleCurvePanel::new();
    let mut runtime = eui::UiRuntime::new(UiScene::from_boxed(root));
    set_vis(runtime.scene_mut(), panel.empty_section, false);
    set_vis(runtime.scene_mut(), panel.editor_section, true);
    for theme in [eui::Theme::dark(), eui::Theme::light()] {
        runtime.set_theme(theme).unwrap();
        for width in [720., 480., 1100.] {
            runtime.update(Vec2::new(width, 220.));
            let rect = |id| runtime.scene().with_widget(id, |w| w.bounds()).unwrap();
            let left = rect(panel.size_curve_preview);
            let right = rect(panel.color_ramp_preview);
            assert!(
                left.width() >= 300. && left.max.x < right.min.x,
                "{left:?}, {right:?}"
            );
            for (id, col) in [
                (panel.size_key_remove, left),
                (panel.size_key_val, left),
                (panel.color_key_remove, right),
                (panel.color_a, right),
            ] {
                let r = rect(id);
                assert!(
                    r.width() >= 40. && r.min.x >= col.min.x && r.max.x <= col.max.x + 0.1,
                    "{r:?} outside {col:?}"
                );
                if width >= 720. {
                    assert!(r.max.x <= width, "{r:?} outside {width}");
                }
            }
        }
    }
}

#[test]
fn position_displays_read_only_endpoints_without_loosening_interior_bounds() {
    let (root, panel) = ParticleCurvePanel::new();
    let mut scene = UiScene::from_boxed(root);
    for id in [panel.size_key_u, panel.color_key_u] {
        for (u, interior, expected) in [(0., false, 0.), (1., false, 1.), (1., true, 0.999)] {
            sync_position(&mut scene, id, Some(u), interior, true);
            let state = scene.with_widget(id, |w| {
                (
                    w.as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .unwrap()
                        .value(),
                    w.widget_policy().enabled,
                )
            });
            assert_eq!(state, Some((expected, interior)));
        }
    }
}
