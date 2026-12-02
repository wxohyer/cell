//! 实体局部剖切平面草稿；只有 Apply 才产生语义作者意图。
use crate::inspector_transform::SceneInspectorVersion;
use cell_3d::document::{SceneEntityId, SceneSectionPlane, SectionKeepSide};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiScene,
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
    frame_generation: Option<u64>,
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
            frame_generation: None,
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
        let revoke_draft =
            !writable && !pending && !self.submitted && (self.writable || self.has_value_draft());
        let next_writable = writable && !pending && baseline.is_some();
        if self.baseline != baseline || revoke_draft {
            self.option_generation = self.option_generation.wrapping_add(1);
            self.baseline = baseline;
            self.cancel_draft();
        } else if self.writable && !next_writable {
            // Busy can preserve the staged plane, but retires the control edit before it is disabled.
            self.option_generation = self.option_generation.wrapping_add(1);
            self.retire_pending = true;
        }
        if self.writable && self.retire_pending {
            // Retire the old edit and its paste/blur lease before hiding or rebinding the fields.
            self.retire_inputs(ui);
        }
        let writable = next_writable;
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
            }
            self.refresh(ui);
            self.refresh_pending = false;
        }
    }
    fn retire_inputs(&mut self, ui: &mut DeclarativeUi) {
        self.retire_pending = false;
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
        self.retire_pending = true;
    }
    pub(super) fn cancel_input_draft(&mut self, ui: &mut DeclarativeUi) {
        if !self.submitted {
            self.cancel_draft();
            self.retire_inputs(ui);
        }
    }
    pub(super) fn begin_frame(&mut self) {
        self.frame_generation = Some(self.option_generation);
    }
    fn has_value_draft(&self) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|b| b.plane != self.draft)
            || self.draft.as_ref().is_some_and(|p| p.normal != self.normal)
    }
    fn accepts_input_frame(&self) -> bool {
        self.frame_generation
            .is_none_or(|generation| generation == self.option_generation)
    }
    fn has_unconfirmed_number_edit(&self, scene: &UiScene) -> bool {
        if !self.writable
            || self.submitted
            || self.retire_pending
            || self.draft.is_none()
            || !self.accepts_input_frame()
        {
            return false;
        }
        // Text and IME are still local to InputNumber, and may not have produced a value action.
        // Read the current focused field even before its EditStarted action is consumed.
        scene
            .focused_widget()
            .filter(|id| self.numbers.contains(id))
            .and_then(|id| {
                scene.with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                })
            })
            .unwrap_or(false)
    }
    pub(super) fn has_unconfirmed_draft(&self, scene: &UiScene) -> bool {
        !self.submitted && (self.has_value_draft() || self.has_unconfirmed_number_edit(scene))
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
            }
            self.refresh(ui);
            self.refresh_pending = false;
            return Some(SectionDecision::Updated);
        }
        let number = self.numbers.contains(&action.source);
        if !number && ![self.mode, self.side, self.apply, self.cancel].contains(&action.source) {
            return None;
        }
        if self.retire_pending {
            return Some(SectionDecision::Updated);
        }
        if !self.accepts_input_frame() {
            // The retained field can receive stale input after rebinding but before dispatch.
            // Discard that local buffer as well as the action, then restore the current projection.
            if number && action.kind == UiActionKind::EditStarted {
                self.retire_inputs(ui);
                self.refresh(ui);
            }
            return Some(SectionDecision::Updated);
        }
        let edit = self
            .baseline
            .as_ref()
            .map(|b| (action.source, b.version, b.entity));
        if !self.submitted
            && ((action.kind == UiActionKind::Activated && action.source == self.cancel)
                || (number
                    && action.kind == UiActionKind::EditCancelled
                    && edit.is_some()
                    && self.editing == edit))
        {
            self.cancel_input_draft(ui);
        } else if !self.writable || self.submitted {
            self.message = Some("等待当前作者状态就绪后编辑".into());
        } else if number && action.kind == UiActionKind::EditStarted && self.draft.is_some() {
            self.editing = edit;
        } else if matches!(
            action.kind,
            UiActionKind::ValueChanged
                | UiActionKind::Incremented
                | UiActionKind::Decremented
                | UiActionKind::EditConfirmed
        ) {
            if edit.is_none() || self.editing != edit {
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
            if self.editing.is_some() || self.has_unconfirmed_number_edit(ui.runtime().scene()) {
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
            if self.has_value_draft() {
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
        let has_value_draft = self.has_value_draft();
        let has_unconfirmed_draft = self.has_unconfirmed_draft(scene);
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
                .set_enabled(enabled && has_value_draft)
        });
        scene.with_widget_mut_preserving_structure(self.cancel, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(has_unconfirmed_draft)
        });
        scene.with_widget_mut_preserving_structure(self.status, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Label>()
                .unwrap()
                .set_text(self.message.as_deref().unwrap_or(if has_unconfirmed_draft {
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
    fn fixture_with_shell(
        hierarchy: bool,
    ) -> (DeclarativeUi, SectionInspector, SectionApplyRequest) {
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        let panel = format!(
            "<TabView tab-bar=\"hidden\" selected-key=\"scene\" outer-padding=\"0\" content-padding=\"0\" border-width=\"0\">{}</TabView>",
            crate::INSPECTOR_TEMPLATE
        );
        let shell = if hierarchy {
            format!("<OverlayPanel><VBox id=\"scene-hierarchy\" />{panel}</OverlayPanel>")
        } else {
            panel
        };
        let ui = DeclarativeUi::new_with_theme(
            &shell,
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

    fn fixture() -> (DeclarativeUi, SectionInspector, SectionApplyRequest) {
        fixture_with_shell(false)
    }

    fn expand_section(ui: &mut DeclarativeUi, view: &SectionInspector) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(view.group, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded("section-plane", true);
            });
    }

    const VIEWPORT: math::Vec2 = math::Vec2::new(480., 900.);

    fn settle_section(ui: &mut DeclarativeUi, size: math::Vec2) {
        // A programmatic expansion starts the normal Collapse transition at zero. Advance
        // actual layout frames before requesting focus; collapsed content cannot receive it.
        let scene = ui.runtime_mut().scene_mut();
        for _ in 0..3 {
            scene.update(
                size,
                eui::UiInput {
                    delta_seconds: 1.,
                    ..Default::default()
                },
            );
        }
    }

    fn text_input(ui: &mut DeclarativeUi, edit: eui::TextEditState) -> Vec<UiAction> {
        ui.runtime_mut()
            .scene_mut()
            .update(
                VIEWPORT,
                eui::UiInput {
                    text_edit: Some(edit),
                    ..Default::default()
                },
            )
            .actions
    }

    fn collect_actions(
        view: &mut crate::scene_ui::SceneUi,
        ui: &mut DeclarativeUi,
        actions: &[UiAction],
    ) -> Vec<SectionApplyRequest> {
        actions
            .iter()
            .filter_map(|action| match view.section_action(ui, action) {
                Some(SectionDecision::Apply(request)) => Some(request),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn section_run_gate_reads_real_number_before_actions_and_cancel_clears_it() {
        let (mut ui, _, baseline) = fixture_with_shell(true);
        let mut view = crate::scene_ui::SceneUi::new(ui.output()).unwrap();
        expand_section(&mut ui, &view.section);
        view.section
            .sync(&mut ui, Some(baseline.clone()), true, false);
        settle_section(&mut ui, VIEWPORT);
        let offset = view.section.numbers[3];
        ui.runtime_mut().scene_mut().request_focus(offset);
        let frame = ui.runtime_mut().update(VIEWPORT);
        assert!(collect_actions(&mut view, &mut ui, &frame.actions).is_empty());
        assert_eq!(ui.runtime().scene().focused_widget(), Some(offset));
        assert!(
            !view.has_unconfirmed_author_draft(ui.runtime().scene()),
            "focus alone"
        );
        let actions = text_input(
            &mut ui,
            eui::TextEditState {
                select_all: true,
                ..Default::default()
            },
        );
        assert!(collect_actions(&mut view, &mut ui, &actions).is_empty());
        assert!(
            !view.has_unconfirmed_author_draft(ui.runtime().scene()),
            "selection alone"
        );

        view.begin_input(Default::default());
        let actions = text_input(
            &mut ui,
            eui::TextEditState {
                preedit: Some("1".into()),
                ..Default::default()
            },
        );
        assert!(
            view.has_unconfirmed_author_draft(ui.runtime().scene()),
            "IME is a draft before handling actions"
        );
        assert!(collect_actions(&mut view, &mut ui, &actions).is_empty());
        let actions = text_input(
            &mut ui,
            eui::TextEditState {
                select_all: true,
                insert: Some("2.5".into()),
                ..Default::default()
            },
        );
        assert!(
            !actions
                .iter()
                .any(|a| a.source == offset && a.kind == UiActionKind::ValueChanged)
        );
        assert!(collect_actions(&mut view, &mut ui, &actions).is_empty());
        assert_eq!(
            view.section.draft, baseline.plane,
            "keystrokes have not changed the staged scalar"
        );
        assert!(view.has_unconfirmed_author_draft(ui.runtime().scene()));

        let escape = ui.runtime_mut().scene_mut().update_with_event(
            VIEWPORT,
            Default::default(),
            eui::UiEventKind::Key(eui::UiKeyEvent {
                key: eui::UiKey::Escape,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        assert!(
            escape
                .actions
                .iter()
                .any(|a| a.source == offset && a.kind == UiActionKind::EditCancelled)
        );
        assert!(collect_actions(&mut view, &mut ui, &escape.actions).is_empty());
        assert!(!view.has_unconfirmed_author_draft(ui.runtime().scene()));
        assert_eq!(ui.runtime().scene().focused_widget(), Some(offset));
        assert_eq!(view.section.baseline, Some(baseline.clone()));

        view.begin_input(Default::default());
        let typed = text_input(
            &mut ui,
            eui::TextEditState {
                select_all: true,
                insert: Some("3.25".into()),
                ..Default::default()
            },
        );
        assert!(view.has_unconfirmed_author_draft(ui.runtime().scene()));
        assert!(collect_actions(&mut view, &mut ui, &typed).is_empty());
        let confirmed = text_input(
            &mut ui,
            eui::TextEditState {
                submit: true,
                ..Default::default()
            },
        );
        assert!(
            confirmed
                .iter()
                .any(|a| a.source == offset && a.kind == UiActionKind::EditConfirmed)
        );
        assert!(collect_actions(&mut view, &mut ui, &confirmed).is_empty());
        assert!(
            view.has_unconfirmed_author_draft(ui.runtime().scene()),
            "confirmed locally is still not Applied"
        );
        let apply = [UiAction::new(view.section.apply, UiActionKind::Activated)];
        assert_eq!(
            collect_actions(&mut view, &mut ui, &apply),
            vec![SectionApplyRequest {
                plane: Some(SceneSectionPlane {
                    offset: 3.25,
                    ..baseline.plane.unwrap()
                }),
                ..baseline.clone()
            }]
        );
        assert!(collect_actions(&mut view, &mut ui, &apply).is_empty());
        assert!(
            !view.has_unconfirmed_author_draft(ui.runtime().scene()),
            "dispatched request is pending, not a draft"
        );
        assert_eq!(view.section.baseline, Some(baseline));
    }

    #[test]
    fn section_rejects_old_numeric_batch_and_retires_buffer_on_owner_or_permission_change() {
        let (mut ui, _, mut baseline) = fixture_with_shell(true);
        let mut view = crate::scene_ui::SceneUi::new(ui.output()).unwrap();
        expand_section(&mut ui, &view.section);
        view.section
            .sync(&mut ui, Some(baseline.clone()), true, false);
        settle_section(&mut ui, VIEWPORT);
        let offset = view.section.numbers[3];
        ui.runtime_mut().scene_mut().request_focus(offset);
        ui.runtime_mut().update(VIEWPORT);
        view.begin_input(Default::default());
        let mut delayed = text_input(
            &mut ui,
            eui::TextEditState {
                select_all: true,
                insert: Some("6".into()),
                ..Default::default()
            },
        );
        assert!(view.has_unconfirmed_author_draft(ui.runtime().scene()));
        delayed.extend(text_input(
            &mut ui,
            eui::TextEditState {
                submit: true,
                ..Default::default()
            },
        ));
        assert!(delayed.iter().any(|a| a.kind == UiActionKind::EditStarted));
        assert!(
            delayed
                .iter()
                .any(|a| a.kind == UiActionKind::EditConfirmed)
        );
        baseline.entity = SystemIdGenerator.generate();
        view.section
            .sync(&mut ui, Some(baseline.clone()), true, false);
        assert!(collect_actions(&mut view, &mut ui, &delayed).is_empty());
        assert!(!view.has_unconfirmed_author_draft(ui.runtime().scene()));
        assert_eq!(
            view.section.draft, baseline.plane,
            "old batch did not rebind to the new owner"
        );
        assert_eq!(
            ui.runtime().scene().with_widget(offset, |w| w
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .value()),
            Some(baseline.plane.unwrap().offset)
        );

        // The control remains retained and can see input from the old frame even after rebinding.
        let stale_text = text_input(
            &mut ui,
            eui::TextEditState {
                select_all: true,
                insert: Some("8".into()),
                ..Default::default()
            },
        );
        assert!(
            stale_text
                .iter()
                .any(|a| a.kind == UiActionKind::EditStarted)
        );
        assert!(!view.has_unconfirmed_author_draft(ui.runtime().scene()));
        assert!(collect_actions(&mut view, &mut ui, &stale_text).is_empty());
        view.begin_input(Default::default());
        assert!(
            !view.has_unconfirmed_author_draft(ui.runtime().scene()),
            "stale buffer does not revive in the next frame"
        );
        ui.runtime_mut().scene_mut().request_focus(offset);
        ui.runtime_mut().update(VIEWPORT);
        let typed = text_input(
            &mut ui,
            eui::TextEditState {
                select_all: true,
                insert: Some("9".into()),
                ..Default::default()
            },
        );
        assert!(collect_actions(&mut view, &mut ui, &typed).is_empty());
        assert!(view.has_unconfirmed_author_draft(ui.runtime().scene()));
        view.section
            .sync(&mut ui, Some(baseline.clone()), false, false);
        assert!(!view.has_unconfirmed_author_draft(ui.runtime().scene()));
        assert_eq!(
            ui.runtime().scene().with_widget(offset, |w| w
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .is_enabled()),
            Some(false)
        );
        view.section
            .sync(&mut ui, Some(baseline.clone()), true, false);
        view.begin_input(Default::default());
        assert!(!view.has_unconfirmed_author_draft(ui.runtime().scene()));
        assert_eq!(view.section.draft, baseline.plane);
    }

    #[test]
    fn section_draft_normalizes_once_on_apply_and_cancels_without_author_change() {
        let (mut ui, mut view, baseline) = fixture();
        expand_section(&mut ui, &view);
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
        assert!(!view.has_unconfirmed_draft(ui.runtime().scene()));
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
        expand_section(&mut ui, &view);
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
        assert!(!view.has_unconfirmed_draft(ui.runtime().scene()));
        let offset = view.numbers[3];
        view.action(&mut ui, &UiAction::new(offset, UiActionKind::EditStarted));
        view.action(
            &mut ui,
            &UiAction::new(offset, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(3.)),
        );
        view.sync(&mut ui, Some(baseline), false, false);
        assert!(
            !view.has_unconfirmed_draft(ui.runtime().scene()),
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
        for size in [math::Vec2::new(220., 320.), math::Vec2::new(300., 700.)] {
            settle_section(&mut ui, size);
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
                viewport.width() > 200.
                    && viewport.width() <= size.x
                    && viewport.height() <= size.y,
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
