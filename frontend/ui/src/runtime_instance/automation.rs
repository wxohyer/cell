//! Bounded user-intent automation over the same runtime input/event collector.
use super::*;
use eui::{SemanticsAction, SemanticsActionKind, SemanticsActionRequest, TextEditState, Widget};
use math::Rect;
use std::hash::{Hash, Hasher};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuntimeUiAutomationActionKind {
    Focus,
    Activate,
    SetText,
    Submit,
    Toggle,
    SetValue,
}
#[derive(Clone, PartialEq)]
pub enum RuntimeUiAutomationAction {
    Focus,
    Activate,
    SetText(String),
    Submit,
    Toggle,
    SetValue(UiValue),
}
impl fmt::Debug for RuntimeUiAutomationAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SetText(_) => f.write_str("SetText(<redacted>)"),
            Self::SetValue(UiValue::Text(_)) => f.write_str("SetValue(<redacted>)"),
            Self::SetValue(value) => f.debug_tuple("SetValue").field(value).finish(),
            other => f.write_str(match other {
                Self::Focus => "Focus",
                Self::Activate => "Activate",
                Self::Submit => "Submit",
                Self::Toggle => "Toggle",
                _ => unreachable!(),
            }),
        }
    }
}
impl RuntimeUiAutomationAction {
    pub fn kind(&self) -> RuntimeUiAutomationActionKind {
        match self {
            Self::Focus => RuntimeUiAutomationActionKind::Focus,
            Self::Activate => RuntimeUiAutomationActionKind::Activate,
            Self::SetText(_) => RuntimeUiAutomationActionKind::SetText,
            Self::Submit => RuntimeUiAutomationActionKind::Submit,
            Self::Toggle => RuntimeUiAutomationActionKind::Toggle,
            Self::SetValue(_) => RuntimeUiAutomationActionKind::SetValue,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiAutomationNode {
    pub source: UiNodeId,
    pub parent: Option<UiNodeId>,
    pub tag: String,
    pub bounds: Rect,
    pub clip: Rect,
    pub visible: bool,
    pub enabled: bool,
    pub focused: bool,
    pub sensitive: bool,
    pub label: Option<String>,
    pub value: Option<UiValue>,
    pub actions: Vec<RuntimeUiAutomationActionKind>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiAutomationObservation {
    pub generation: String,
    pub viewport: Vec2,
    pub interaction_blocked: bool,
    pub nodes: Vec<RuntimeUiAutomationNode>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeUiAutomationTarget {
    pub source: UiNodeId,
    pub generation: String,
}
struct Display {
    bounds: Rect,
    clip: Rect,
    visible: bool,
    enabled: bool,
    focusable: bool,
    semantics: eui::WidgetSemantics,
}
fn translated(rect: Rect, offset: Vec2) -> Rect {
    Rect::from_min_max(rect.min + offset, rect.max + offset)
}
fn display(
    widget: &dyn Widget,
    translation: Vec2,
    clip: Rect,
    visible: bool,
    enabled: bool,
    output: &mut BTreeMap<WidgetId, Display>,
    count: &mut usize,
) -> Result<(), LayoutError> {
    *count += 1;
    if *count > 40_000 {
        return Err(error(
            "runtime.automation.budget",
            "retained UI exceeds observation budget",
        ));
    }
    let visible = visible && widget.visibility().is_visible();
    let enabled = enabled && widget.is_enabled();
    output.insert(
        widget.id(),
        Display {
            bounds: translated(widget.bounds(), translation),
            clip,
            visible,
            enabled,
            focusable: widget.is_focusable(),
            semantics: widget.semantics(),
        },
    );
    let clip = widget.hit_test_children_clip().map_or(clip, |r| {
        let r = translated(r, translation);
        let min = Vec2::new(clip.min.x.max(r.min.x), clip.min.y.max(r.min.y));
        let max = Vec2::new(
            clip.max.x.min(r.max.x).max(min.x),
            clip.max.y.min(r.max.y).max(min.y),
        );
        Rect::from_min_max(min, max)
    });
    let mut result = Ok(());
    widget.visit_all_children(&mut |child| {
        if result.is_ok() {
            result = display(
                child,
                translation + widget.children_translation(),
                clip,
                visible,
                enabled,
                output,
                count,
            );
        }
    });
    result
}
fn hash_rect(rect: Rect, h: &mut impl Hasher) {
    for x in [rect.min.x, rect.min.y, rect.max.x, rect.max.y] {
        x.to_bits().hash(h)
    }
}
impl RuntimeUiInstance {
    pub fn observe_automation(&self) -> Result<RuntimeUiAutomationObservation, LayoutError> {
        self.live()?;
        if self.state.nodes.len() > 10_000 {
            return Err(error(
                "runtime.automation.budget",
                "UI source count exceeds observation budget",
            ));
        }
        let viewport = Rect::from_min_max(Vec2::ZERO, self.viewport);
        let mut info = BTreeMap::new();
        display(
            self.scene().root(),
            Vec2::ZERO,
            viewport,
            true,
            true,
            &mut info,
            &mut 0,
        )?;
        let blocked = !self.scene().overlay_manager().entries().is_empty();
        let mut nodes = Vec::new();
        let mut text_bytes = 0usize;
        for (&source, state) in &self.state.nodes {
            let widget = self.built.widgets[&source];
            let d = info.get(&widget).ok_or_else(|| {
                error(
                    "runtime.automation.target",
                    "runtime UI source missing from retained tree",
                )
            })?;
            let visible = d.visible
                && d.bounds.width() > 0.
                && d.bounds.height() > 0.
                && d.bounds.max.x > d.clip.min.x
                && d.bounds.min.x < d.clip.max.x
                && d.bounds.max.y > d.clip.min.y
                && d.bounds.min.y < d.clip.max.y;
            let sensitive = state.sensitive || d.semantics.sensitive;
            let mut actions = Vec::new();
            if visible && d.enabled && !blocked && self.gate == RuntimeInputGate::Running {
                if d.focusable {
                    actions.push(RuntimeUiAutomationActionKind::Focus);
                }
                match state.tag.as_str() {
                    "Button" if d.semantics.actions.contains(&SemanticsActionKind::Activate) => {
                        actions.push(RuntimeUiAutomationActionKind::Activate)
                    }
                    "TextInput" if !d.semantics.read_only => {
                        if !sensitive
                            && d.semantics.actions.contains(&SemanticsActionKind::SetValue)
                        {
                            actions.push(RuntimeUiAutomationActionKind::SetText);
                        }
                        if self.composition_origin.is_none() {
                            actions.push(RuntimeUiAutomationActionKind::Submit);
                        }
                    }
                    "Checkbox" | "Switch"
                        if d.semantics.actions.contains(&SemanticsActionKind::Activate) =>
                    {
                        actions.push(RuntimeUiAutomationActionKind::Toggle);
                        actions.push(RuntimeUiAutomationActionKind::SetValue);
                    }
                    "Slider" | "InputNumber"
                        if d.semantics.actions.contains(&SemanticsActionKind::SetValue) =>
                    {
                        actions.push(RuntimeUiAutomationActionKind::SetValue)
                    }
                    _ => {}
                }
            }
            let value = if sensitive {
                None
            } else {
                state
                    .value
                    .clone()
                    .or_else(|| state.text.clone().map(UiValue::Text))
            };
            let label = d.semantics.label.clone().or_else(|| state.text.clone());
            text_bytes = text_bytes
                .checked_add(
                    label.as_ref().map_or(0, String::len)
                        + match &value {
                            Some(UiValue::Text(t)) => t.len(),
                            _ => 0,
                        },
                )
                .filter(|n| *n <= MAX_RUNTIME_STATE_BYTES)
                .ok_or_else(|| {
                    error(
                        "runtime.automation.budget",
                        "UI observation text budget exceeded",
                    )
                })?;
            nodes.push(RuntimeUiAutomationNode {
                source,
                parent: self.prepared.parents.get(&source).copied(),
                tag: state.tag.clone(),
                bounds: d.bounds,
                clip: d.clip,
                visible,
                enabled: d.enabled,
                focused: self.scene().focused_widget() == Some(widget),
                sensitive,
                label,
                value,
                actions,
            });
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.input_lease().hash(&mut h);
        self.automation_epoch.hash(&mut h);
        self.prepared.revision.hash(&mut h);
        blocked.hash(&mut h);
        for n in &nodes {
            n.source.hash(&mut h);
            n.parent.hash(&mut h);
            n.tag.hash(&mut h);
            hash_rect(n.bounds, &mut h);
            hash_rect(n.clip, &mut h);
            n.visible.hash(&mut h);
            n.enabled.hash(&mut h);
            n.focused.hash(&mut h);
            n.sensitive.hash(&mut h);
            n.actions.hash(&mut h);
            n.label.hash(&mut h);
            format!("{:?}", n.value).hash(&mut h);
        }
        Ok(RuntimeUiAutomationObservation {
            generation: format!("{}:{:016x}", self.instance, h.finish()),
            viewport: self.viewport,
            interaction_blocked: blocked,
            nodes,
        })
    }
    pub fn perform_automation(
        &mut self,
        target: &RuntimeUiAutomationTarget,
        action: RuntimeUiAutomationAction,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        let observation = self.observe_automation()?;
        if target.generation.len() > 256 || target.generation != observation.generation {
            return Err(error(
                "runtime.automation.stale",
                "runtime UI layout/input observation has retired",
            ));
        }
        let node = observation
            .nodes
            .iter()
            .find(|n| n.source == target.source)
            .ok_or_else(|| {
                error(
                    "runtime.automation.target",
                    "source does not belong to runtime UI instance",
                )
            })?;
        if node.sensitive
            && matches!(
                action,
                RuntimeUiAutomationAction::SetText(_) | RuntimeUiAutomationAction::SetValue(_)
            )
        {
            return Err(error(
                "runtime.sensitive",
                "protected fields only support Focus and Submit automation",
            ));
        }
        if !node.actions.contains(&action.kind()) {
            return Err(error(
                "runtime.unsupported",
                "user intent is not supported for this runtime widget/state",
            ));
        }
        let widget = self.built.widgets[&target.source];
        let semantic = match action {
            RuntimeUiAutomationAction::Focus => SemanticsAction::Focus,
            RuntimeUiAutomationAction::Activate | RuntimeUiAutomationAction::Toggle => {
                SemanticsAction::Activate
            }
            RuntimeUiAutomationAction::SetText(text) => {
                if text.len() > 64 * 1024 {
                    return Err(error("runtime.capacity", "automation input exceeds 64 KiB"));
                }
                SemanticsAction::SetValue(text)
            }
            RuntimeUiAutomationAction::SetValue(UiValue::Bool(value))
                if matches!(node.tag.as_str(), "Checkbox" | "Switch") =>
            {
                if self.state.get_value(target.source)? == UiValue::Bool(value) {
                    SemanticsAction::Focus
                } else {
                    SemanticsAction::Activate
                }
            }
            RuntimeUiAutomationAction::SetValue(UiValue::Number(value))
                if value.is_finite() && matches!(node.tag.as_str(), "Slider" | "InputNumber") =>
            {
                SemanticsAction::SetValue(value.to_string())
            }
            RuntimeUiAutomationAction::SetValue(_) => {
                return Err(error(
                    "runtime.value",
                    "typed input does not match runtime widget",
                ));
            }
            RuntimeUiAutomationAction::Submit => {
                if self.scene().focused_widget() != Some(widget) {
                    return Err(error(
                        "runtime.automation.focus",
                        "focus this runtime field before submitting",
                    ));
                }
                self.retire_automation_input()?;
                return self.update_input(
                    self.viewport,
                    UiInput {
                        window_focused: Some(true),
                        text_edit: Some(TextEditState {
                            submit: true,
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    None,
                    None,
                    self.input_lease(),
                );
            }
        };
        self.retire_automation_input()?;
        self.update_input(
            self.viewport,
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            Some(SemanticsActionRequest {
                target: widget,
                action: semantic,
            }),
            self.input_lease(),
        )
    }
    fn retire_automation_input(&mut self) -> Result<(), LayoutError> {
        let generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| error("runtime.lease", "UI input generation exhausted"))?;
        let composition = self.composition_origin.is_some();
        self.retire_composition();
        self.generation = generation;
        if let Some(focused) = self.scene().focused_widget() {
            self.built
                .scene
                .retire_widget_edit_session(focused, composition);
        }
        self.built.scene.reset_clipboard_session();
        Ok(())
    }
}
