//! 实体局部剖切平面草稿；只有 Apply 才产生语义作者意图。
use crate::inspector_transform::SceneInspectorVersion;
use cell_3d::document::{SceneEntityId, SceneSectionPlane, SectionKeepSide};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId, WidgetVisibility,
};

#[derive(Clone, Debug, PartialEq)]
/// 绑定精确作者版本与实体的剖切应用请求，平面为 None 时表示继承。
pub struct SectionApplyRequest {
    pub version: SceneInspectorVersion,
    pub entity: SceneEntityId,
    pub plane: Option<SceneSectionPlane>,
}
pub enum SectionDecision {
    Updated,
    Apply(SectionApplyRequest),
}
/// 实体局部剖切面板与未确认草稿；明确应用后交出请求，取消不写作者。
pub struct SectionInspector {
    visible: WidgetId,
    group: WidgetId,
    mode: WidgetId,
    numbers: [WidgetId; 4],
    side: WidgetId,
    apply: WidgetId,
    cancel: WidgetId,
    status: WidgetId,
    baseline: Option<SectionApplyRequest>,
    draft: Option<SceneSectionPlane>,
    normal: [f64; 3],
    writable: bool,
    submitted: bool,
    message: Option<String>,
    editing: Option<(WidgetId, SceneInspectorVersion, SceneEntityId)>,
    option_generation: u64,
    refresh_pending: bool,
    retire_pending: bool,
}
impl SectionInspector {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SectionInspector".into(),
                message: format!("missing {name}"),
            })
        };
        Ok(Self {
            visible: id("section-visible")?,
            group: id("section-group")?,
            mode: id("section-mode")?,
            numbers: [
                id("section-normal-x")?,
                id("section-normal-y")?,
                id("section-normal-z")?,
                id("section-offset")?,
            ],
            side: id("section-side")?,
            apply: id("section-apply")?,
            cancel: id("section-cancel")?,
            status: id("section-status")?,
            baseline: None,
            draft: None,
            normal: [0., 0., 1.],
            writable: false,
            submitted: false,
            message: None,
            editing: None,
            option_generation: 0,
            refresh_pending: true,
            retire_pending: false,
        })
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        baseline: Option<SectionApplyRequest>,
        writable: bool,
        pending: bool,
    ) {
        if self.baseline != baseline
            || (!writable && !pending && !self.submitted && self.has_draft())
        {
            self.option_generation = self.option_generation.wrapping_add(1);
            self.baseline = baseline;
            self.cancel_draft();
            self.retire_pending = true;
        }
        let writable = writable && !pending && self.baseline.is_some();
        self.refresh_pending |= self.writable != writable;
        self.writable = writable;
        let visible = if self.baseline.is_some() {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        };
        if ui
            .runtime()
            .scene()
            .with_widget(self.visible, |w| w.visibility())
            != Some(visible)
        {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.visible, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(visible);
                });
        }
        let expanded = self.baseline.is_some()
            && ui.runtime().scene().with_widget(self.group, |w| {
                w.as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("section-plane")
                    .unwrap()
                    .is_expanded()
            }) == Some(true);
        if expanded && self.refresh_pending {
            if self.retire_pending {
                self.retire_inputs(ui);
                self.retire_pending = false;
            }
            self.refresh(ui);
            self.refresh_pending = false;
        }
    }
    fn retire_inputs(&mut self, ui: &mut DeclarativeUi) {
        self.editing = None;
        for id in self.numbers {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .cancel_edit()
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
    }
    pub fn cancel_draft(&mut self) {
        self.draft = self.baseline.as_ref().and_then(|b| b.plane);
        self.normal = self.draft.as_ref().map_or([0., 0., 1.], |p| p.normal);
        self.submitted = false;
        self.editing = None;
        self.message = None;
        self.refresh_pending = true;
    }
    pub fn has_draft(&self) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|b| b.plane != self.draft)
            || self.draft.as_ref().is_some_and(|p| p.normal != self.normal)
    }
    pub fn reject(&mut self, message: String) {
        self.submitted = false;
        self.message = Some(message);
        self.refresh_pending = true;
    }
    pub fn action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) -> Option<SectionDecision> {
        if action.source == self.group && action.kind == UiActionKind::Expanded {
            if self.retire_pending {
                self.retire_inputs(ui);
                self.retire_pending = false;
            }
            self.refresh(ui);
            self.refresh_pending = false;
            return Some(SectionDecision::Updated);
        }
        let owned = self.numbers.contains(&action.source)
            || [self.mode, self.side, self.apply, self.cancel].contains(&action.source);
        if !owned {
            return None;
        }
        if (action.kind == UiActionKind::Activated && action.source == self.cancel)
            || (action.kind == UiActionKind::EditCancelled && !self.submitted)
        {
            self.cancel_draft();
            self.retire_inputs(ui);
        } else if !self.writable || self.submitted {
            self.message = Some("等待当前作者状态就绪后编辑".into());
        } else if action.kind == UiActionKind::EditStarted && self.numbers.contains(&action.source)
        {
            let b = self.baseline.as_ref()?;
            self.editing = Some((action.source, b.version, b.entity));
        } else if matches!(
            action.kind,
            UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented
                | UiActionKind::EditConfirmed
        ) {
            let b = self.baseline.as_ref()?;
            if self.editing != Some((action.source, b.version, b.entity)) {
                return Some(SectionDecision::Updated);
            }
            if action.kind == UiActionKind::EditConfirmed {
                self.editing = None;
            }
            if let UiActionValue::Number(value) = action.value {
                if !value.is_finite() {
                    self.message = Some("请输入有限数值".into());
                } else if let Some(index) = self.numbers.iter().position(|id| *id == action.source)
                {
                    if index < 3 {
                        self.normal[index] = value;
                    } else if let Some(plane) = &mut self.draft {
                        plane.offset = value;
                    }
                    self.message = None;
                }
            }
        } else if action.kind == UiActionKind::SelectionChanged {
            if let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            {
                let Some((generation, key)) = key.split_once(':') else {
                    return Some(SectionDecision::Updated);
                };
                if generation.parse::<u64>().ok() != Some(self.option_generation) {
                    return Some(SectionDecision::Updated);
                }
                if action.source == self.mode {
                    self.draft = match key {
                        "inherit" => None,
                        "enabled" | "disabled" => {
                            let mut p = self.draft.unwrap_or_default();
                            p.enabled = key == "enabled";
                            Some(p)
                        }
                        _ => self.draft,
                    };
                } else if let Some(p) = &mut self.draft {
                    p.keep_side = if key == "negative" {
                        SectionKeepSide::Negative
                    } else {
                        SectionKeepSide::Positive
                    };
                }
                self.message = None;
            }
        } else if action.kind == UiActionKind::Activated && action.source == self.apply {
            if self.editing.is_some() {
                self.message = Some("请先确认当前数值输入".into());
                self.refresh(ui);
                return Some(SectionDecision::Updated);
            }
            if let Some(plane) = &mut self.draft {
                let length = self.normal.iter().map(|v| v * v).sum::<f64>().sqrt();
                if !length.is_finite() || length < 1e-9 {
                    self.message = Some("法线不能为零；输入的方向会自动归一化".into());
                    self.refresh(ui);
                    return Some(SectionDecision::Updated);
                }
                plane.normal = self.normal.map(|v| v / length);
                self.normal = plane.normal;
            }
            if self.has_draft() {
                let mut request = self.baseline.clone()?;
                request.plane = self.draft;
                self.submitted = true;
                self.message = Some("正在确认剖切修改…".into());
                self.refresh(ui);
                return Some(SectionDecision::Apply(request));
            }
            self.message = Some("剖切参数没有变化".into());
        }
        self.refresh(ui);
        Some(SectionDecision::Updated)
    }
    fn refresh(&self, ui: &mut DeclarativeUi) {
        let scene = ui.runtime_mut().scene_mut();
        let enabled = self.writable && !self.submitted;
        let mode =
            self.draft.as_ref().map_or(
                "inherit",
                |p| if p.enabled { "enabled" } else { "disabled" },
            );
        scene.with_widget_mut_preserving_structure(self.mode, |w| {
            let s = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
            let options = [
                ("inherit", "继承父级"),
                ("enabled", "启用局部剖切"),
                ("disabled", "关闭并停止继承"),
            ]
            .map(|(k, l)| eui::SelectOption::new(format!("{}:{k}", self.option_generation), l))
            .to_vec();
            if s.options() != options {
                s.set_option_items(options);
            }
            s.set_value(Some(&format!("{}:{mode}", self.option_generation)));
            s.set_enabled(enabled);
        });
        let plane = self.draft.unwrap_or_default();
        for (index, id) in self.numbers.iter().enumerate() {
            scene.with_widget_mut_preserving_structure(*id, |w| {
                let n = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                if !n.has_unconfirmed_edit() {
                    n.set_value(if index < 3 {
                        self.normal[index]
                    } else {
                        plane.offset
                    });
                }
                n.set_enabled(enabled && self.draft.is_some());
            });
        }
        scene.with_widget_mut_preserving_structure(self.side, |w| {
            let s = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
            let options = [("positive", "保留法线正侧"), ("negative", "保留法线负侧")]
                .map(|(k, l)| eui::SelectOption::new(format!("{}:{k}", self.option_generation), l))
                .to_vec();
            if s.options() != options {
                s.set_option_items(options);
            }
            let side = if plane.keep_side == SectionKeepSide::Positive {
                "positive"
            } else {
                "negative"
            };
            s.set_value(Some(&format!("{}:{side}", self.option_generation)));
            s.set_enabled(enabled && self.draft.is_some());
        });
        scene.with_widget_mut_preserving_structure(self.apply, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(enabled && self.has_draft())
        });
        scene.with_widget_mut_preserving_structure(self.cancel, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(!self.submitted && self.has_draft())
        });
        scene.with_widget_mut_preserving_structure(self.status, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Label>()
                .unwrap()
                .set_text(self.message.as_deref().unwrap_or(if self.has_draft() {
                    "草稿尚未应用"
                } else {
                    "局部坐标 · 影响子树 · 无封盖"
                }))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    fn fixture() -> (DeclarativeUi, SectionInspector, SectionApplyRequest) {
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        let ui = DeclarativeUi::new_with_theme(
            &format!("<TabView tab-bar=\"hidden\" selected-key=\"scene\">{}</TabView>", crate::INSPECTOR_TEMPLATE),
            &format!("{}\n.ce-side-page {{ padding: 0; }}\n.ce-side-content {{ padding: 10 12; spacing: 8; }}", crate::INSPECTOR_STYLES),
            &factories,
            Default::default(),
            eui::Theme::dark(),
            eui::font::FontAtlas::default(),
        )
        .unwrap();
        let view = SectionInspector::new(ui.output()).unwrap();
        let mut ids = SystemIdGenerator;
        let baseline = SectionApplyRequest {
            version: (
                ids.generate(),
                ids.generate(),
                cell_project::ProjectRevision::new(9),
                3,
            ),
            entity: ids.generate(),
            plane: Some(SceneSectionPlane::default()),
        };
        (ui, view, baseline)
    }
    #[test]
    fn section_draft_normalizes_once_on_apply_and_cancels_without_author_change() {
        let (mut ui, mut view, baseline) = fixture();
        view.sync(&mut ui, Some(baseline.clone()), true, false);
        let offset = view.numbers[3];
        view.action(&mut ui, &UiAction::new(offset, UiActionKind::EditStarted));
        for value in 1..100 {
            view.action(
                &mut ui,
                &UiAction::new(offset, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Number(value as f64 / 100.)),
            );
        }
        assert_eq!(view.baseline, Some(baseline.clone()));
        view.action(
            &mut ui,
            &UiAction::new(view.cancel, UiActionKind::Activated),
        );
        assert!(!view.has_draft());
        let x = view.numbers[0];
        view.action(&mut ui, &UiAction::new(x, UiActionKind::EditStarted));
        view.action(
            &mut ui,
            &UiAction::new(x, UiActionKind::ValueChanged).with_value(UiActionValue::Number(3.)),
        );
        view.action(
            &mut ui,
            &UiAction::new(x, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(3.)),
        );
        let Some(SectionDecision::Apply(request)) =
            view.action(&mut ui, &UiAction::new(view.apply, UiActionKind::Activated))
        else {
            panic!("one confirmation")
        };
        assert_eq!(request.version, baseline.version);
        assert_eq!(request.entity, baseline.entity);
        request.plane.unwrap().validate().unwrap();
        assert!(matches!(
            view.action(&mut ui, &UiAction::new(view.apply, UiActionKind::Activated)),
            Some(SectionDecision::Updated)
        ));
        assert_eq!(view.baseline, Some(baseline));
    }
    #[test]
    fn zero_normal_is_rejected_and_changed_author_basis_retires_section_draft() {
        let (mut ui, mut view, mut baseline) = fixture();
        view.sync(&mut ui, Some(baseline.clone()), true, false);
        let z = view.numbers[2];
        view.action(&mut ui, &UiAction::new(z, UiActionKind::EditStarted));
        view.action(
            &mut ui,
            &UiAction::new(z, UiActionKind::ValueChanged).with_value(UiActionValue::Number(0.)),
        );
        view.action(
            &mut ui,
            &UiAction::new(z, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(0.)),
        );
        assert!(matches!(
            view.action(&mut ui, &UiAction::new(view.apply, UiActionKind::Activated)),
            Some(SectionDecision::Updated)
        ));
        assert!(!view.submitted);
        baseline.version.3 += 1;
        view.sync(&mut ui, Some(baseline.clone()), true, false);
        assert_eq!(view.normal, [0., 0., 1.]);
        assert!(!view.has_draft());
        let offset = view.numbers[3];
        view.action(&mut ui, &UiAction::new(offset, UiActionKind::EditStarted));
        view.action(
            &mut ui,
            &UiAction::new(offset, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(3.)),
        );
        view.sync(&mut ui, Some(baseline), false, false);
        assert!(
            !view.has_draft(),
            "permission downgrade cancels unconfirmed values"
        );
    }
    #[test]
    fn section_inspector_expands_with_real_narrow_viewport_and_compact_normal_fields() {
        let (mut ui, mut view, baseline) = fixture();
        view.sync(&mut ui, Some(baseline), true, false);
        let group = ui.output().id("section-group").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(group, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded("section-plane", true);
            });
        let scroll = ui.output().id("scene-inspector-scroll").unwrap();
        for size in [math::Vec2::new(300., 320.), math::Vec2::new(300., 700.)] {
            ui.runtime_mut().update(size);
            let viewport = ui
                .runtime()
                .scene()
                .with_widget(scroll, |w| {
                    w.as_any()
                        .downcast_ref::<eui::widgets::ScrollView>()
                        .unwrap()
                        .viewport_rect()
                })
                .unwrap();
            assert!(
                viewport.width() > 200. && viewport.width() <= 300. && viewport.height() <= size.y,
                "{viewport:?}"
            );
            let normal = view.numbers[..3]
                .iter()
                .map(|id| {
                    ui.runtime()
                        .scene()
                        .with_widget(*id, |w| w.bounds())
                        .unwrap()
                })
                .collect::<Vec<_>>();
            assert!(
                normal.iter().all(|r| r.width() > 0.
                    && r.height() > 0.
                    && r.min.x >= viewport.min.x
                    && r.max.x <= viewport.max.x),
                "{normal:?}, viewport={viewport:?}"
            );
            assert!(
                normal[0].max.x <= normal[1].min.x && normal[1].max.x <= normal[2].min.x,
                "normal inputs must not overlap: {normal:?}"
            );
        }
    }
}
