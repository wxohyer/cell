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
    ScrollIntoView,
    PointerDrag,
    PointerWheel,
}
#[derive(Clone, PartialEq)]
pub enum RuntimeUiAutomationAction {
    Focus,
    Activate,
    SetText(String),
    Submit,
    Toggle,
    SetValue(UiValue),
    ScrollIntoView,
    PointerDrag {
        from: [f32; 2],
        to: [f32; 2],
        button: eui::PointerButton,
        steps: u8,
    },
    PointerWheel {
        position: Option<[f32; 2]>,
        delta: [f32; 2],
    },
}
impl fmt::Debug for RuntimeUiAutomationAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SetText(_) => f.write_str("SetText(<redacted>)"),
            Self::SetValue(UiValue::Text(_)) => f.write_str("SetValue(<redacted>)"),
            Self::SetValue(value) => f.debug_tuple("SetValue").field(value).finish(),
            Self::PointerDrag {
                from,
                to,
                button,
                steps,
            } => f
                .debug_struct("PointerDrag")
                .field("from", from)
                .field("to", to)
                .field("button", button)
                .field("steps", steps)
                .finish(),
            Self::PointerWheel { position, delta } => f
                .debug_struct("PointerWheel")
                .field("position", position)
                .field("delta", delta)
                .finish(),
            other => f.write_str(match other {
                Self::Focus => "Focus",
                Self::Activate => "Activate",
                Self::Submit => "Submit",
                Self::Toggle => "Toggle",
                Self::ScrollIntoView => "ScrollIntoView",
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
            Self::ScrollIntoView => RuntimeUiAutomationActionKind::ScrollIntoView,
            Self::PointerDrag { .. } => RuntimeUiAutomationActionKind::PointerDrag,
            Self::PointerWheel { .. } => RuntimeUiAutomationActionKind::PointerWheel,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiAutomationNode {
    pub input_generation: String,
    pub source: UiNodeId,
    pub parent: Option<UiNodeId>,
    pub tag: String,
    pub name: Option<String>,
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
fn hash_node(node: &RuntimeUiAutomationNode, h: &mut impl Hasher) {
    node.source.hash(h);
    node.parent.hash(h);
    node.tag.hash(h);
    hash_rect(node.bounds, h);
    hash_rect(node.clip, h);
    node.visible.hash(h);
    node.enabled.hash(h);
    node.focused.hash(h);
    node.sensitive.hash(h);
    node.actions.hash(h);
    node.label.hash(h);
    format!("{:?}", node.value).hash(h);
}
impl<R: Clone> RuntimeUiInstance<R> {
    /// Actual retained proxy geometry, including ancestor scrolling/translation.
    /// This is an Input adapter query, independent of private runtime state.
    pub fn proxy_geometry(
        &self,
        root: UiNodeId,
        widget: WidgetId,
    ) -> Result<Option<(Rect, Rect, bool, bool)>, LayoutError> {
        let scene = self
            .view_scene(root)
            .ok_or_else(|| error("runtime.view", "unknown view"))?;
        let size = self.view_size(root).unwrap_or_default();
        if self
            .proxy_geometry_cache
            .borrow()
            .get(&root)
            .is_none_or(|(stamp, cached_size, _)| {
                *stamp != self.paint_revision || *cached_size != size
            })
        {
            let mut info = BTreeMap::new();
            display(
                scene.root(),
                Vec2::ZERO,
                Rect::from_min_max(Vec2::ZERO, size),
                true,
                true,
                &mut info,
                &mut 0,
            )?;
            let geometry = info
                .into_iter()
                .map(|(id, d)| (id, (d.bounds, d.clip, d.visible, d.enabled)))
                .collect();
            self.proxy_geometry_cache
                .borrow_mut()
                .insert(root, (self.paint_revision, size, geometry));
        }
        Ok(self
            .proxy_geometry_cache
            .borrow()
            .get(&root)
            .and_then(|(_, _, map)| map.get(&widget).copied()))
    }
    pub fn observe_automation(&self) -> Result<RuntimeUiAutomationObservation, LayoutError> {
        self.observe_view_automation(self.view_root)
    }
    pub fn observe_view_automation(
        &self,
        root: UiNodeId,
    ) -> Result<RuntimeUiAutomationObservation, LayoutError> {
        self.live()?;
        let built = if root == self.view_root {
            &self.built
        } else {
            self.other_views
                .get(&root)
                .ok_or_else(|| error("runtime.view", "unknown UI view"))?
        };
        let size = self.view_size(root).unwrap_or_default();
        if self.state.nodes.len() > 10_000 {
            return Err(error(
                "runtime.automation.budget",
                "UI source count exceeds observation budget",
            ));
        }
        let viewport = Rect::from_min_max(Vec2::ZERO, size);
        let mut info = BTreeMap::new();
        display(
            built.scene.root(),
            Vec2::ZERO,
            viewport,
            true,
            true,
            &mut info,
            &mut 0,
        )?;
        let blocked = !built.scene.overlay_manager().entries().is_empty();
        let mut nodes = Vec::new();
        let mut text_bytes = 0usize;
        for (&source, state) in &self.state.nodes {
            let Some(&widget) = built.widgets.get(&source) else {
                continue;
            };
            let Some(d) = info.get(&widget) else {
                continue;
            };
            let visible = d.visible
                && d.bounds.width() > 0.
                && d.bounds.height() > 0.
                && d.bounds.max.x > d.clip.min.x
                && d.bounds.min.x < d.clip.max.x
                && d.bounds.max.y > d.clip.min.y
                && d.bounds.min.y < d.clip.max.y;
            let sensitive = state.sensitive || d.semantics.sensitive;
            let mut actions = Vec::new();
            if d.visible && d.enabled && !blocked && self.gate == RuntimeInputGate::Running {
                actions.push(RuntimeUiAutomationActionKind::ScrollIntoView);
            }
            if visible && d.enabled && !blocked && self.gate == RuntimeInputGate::Running {
                if d.focusable {
                    actions.push(RuntimeUiAutomationActionKind::Focus);
                }
                if matches!(
                    state.tag.as_str(),
                    "Plot" | "Slider" | "ScrollView" | "ColorPicker" | "Splitter"
                ) {
                    actions.push(RuntimeUiAutomationActionKind::PointerDrag);
                }
                if matches!(state.tag.as_str(), "Plot" | "ScrollView") {
                    actions.push(RuntimeUiAutomationActionKind::PointerWheel);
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
                    #[cfg(feature = "color-picker")]
                    "ColorPicker"
                        if !sensitive
                            && d.semantics.actions.contains(&SemanticsActionKind::SetValue) =>
                    {
                        actions.push(RuntimeUiAutomationActionKind::SetText);
                        actions.push(RuntimeUiAutomationActionKind::SetValue);
                        if d.semantics.actions.contains(&SemanticsActionKind::Activate) {
                            actions.push(RuntimeUiAutomationActionKind::Activate);
                        }
                    }
                    "Slider" | "InputNumber"
                        if d.semantics.actions.contains(&SemanticsActionKind::SetValue) =>
                    {
                        actions.push(RuntimeUiAutomationActionKind::SetValue);
                        if state.tag == "InputNumber" && self.composition_origin.is_none() {
                            actions.push(RuntimeUiAutomationActionKind::Submit);
                        }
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
            let mut node = RuntimeUiAutomationNode {
                input_generation: String::new(),
                source,
                parent: built.parents.get(&source).copied(),
                tag: state.tag.clone(),
                name: state.author_name.clone(),
                bounds: d.bounds,
                clip: d.clip,
                visible,
                enabled: d.enabled,
                focused: built.scene.is_window_focused()
                    && self.view_root == root
                    && built.scene.focused_widget() == Some(widget),
                sensitive,
                label,
                value,
                actions,
            };
            let mut input = std::collections::hash_map::DefaultHasher::new();
            self.input_lease().hash(&mut input);
            self.automation_epoch.hash(&mut input);
            self.prepared.revision.hash(&mut input);
            root.hash(&mut input);
            widget.hash(&mut input);
            blocked.hash(&mut input);
            hash_node(&node, &mut input);
            let mut parent = node.parent;
            for _ in 0..self.state.nodes.len() {
                let Some(source) = parent else { break };
                source.hash(&mut input);
                built.widgets.get(&source).hash(&mut input);
                parent = built.parents.get(&source).copied();
            }
            if parent.is_some() {
                return Err(error(
                    "runtime.automation.budget",
                    "source ancestry exceeds observation budget",
                ));
            }
            node.input_generation = format!("target:{}:{:016x}", self.instance, input.finish());
            nodes.push(node);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.input_lease().hash(&mut h);
        self.automation_epoch.hash(&mut h);
        self.prepared.revision.hash(&mut h);
        blocked.hash(&mut h);
        for n in &nodes {
            hash_node(n, &mut h);
        }
        Ok(RuntimeUiAutomationObservation {
            generation: format!("{}:{:016x}", self.instance, h.finish()),
            viewport: size,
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
        if target.generation.len() > 256
            || (target.generation != observation.generation
                && target.generation != node.input_generation)
        {
            return Err(error(
                "runtime.automation.stale",
                "runtime UI layout/input observation has retired",
            ));
        }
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
            RuntimeUiAutomationAction::ScrollIntoView => SemanticsAction::ScrollIntoView,
            RuntimeUiAutomationAction::Activate | RuntimeUiAutomationAction::Toggle => {
                SemanticsAction::Activate
            }
            RuntimeUiAutomationAction::SetText(text) => {
                #[cfg(feature = "color-picker")]
                if node.tag == "ColorPicker" {
                    eui::ColorPickerValue::parse_css(&text)
                        .map_err(|problem| error("runtime.value", problem))?;
                }
                if text.len() > 64 * 1024 {
                    return Err(error("runtime.capacity", "automation input exceeds 64 KiB"));
                }
                SemanticsAction::SetValue(text)
            }
            #[cfg(feature = "color-picker")]
            RuntimeUiAutomationAction::SetValue(UiValue::Text(text))
                if node.tag == "ColorPicker" =>
            {
                eui::ColorPickerValue::parse_css(&text)
                    .map_err(|problem| error("runtime.value", problem))?;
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
                if value.is_finite()
                    && matches!(node.tag.as_str(), "Slider" | "InputNumber")
                    && !matches!(self.state.get_value(target.source)?, UiValue::Range { .. }) =>
            {
                SemanticsAction::SetValue(value.to_string())
            }
            RuntimeUiAutomationAction::SetValue(_) => {
                return Err(error(
                    "runtime.value",
                    "typed input does not match runtime widget",
                ));
            }
            RuntimeUiAutomationAction::PointerWheel { position, delta } => {
                if !delta.iter().all(|v| v.is_finite())
                    || position
                        .as_ref()
                        .is_some_and(|p| !p.iter().all(|v| v.is_finite()))
                {
                    return Err(error(
                        "runtime.value",
                        "pointer_wheel coordinates and delta must be finite",
                    ));
                }
                let target_pos = match position {
                    Some([x, y]) => Vec2::new(node.bounds.min.x + x, node.bounds.min.y + y),
                    None => Vec2::new(
                        (node.clip.min.x + node.clip.max.x) * 0.5,
                        (node.clip.min.y + node.clip.max.y) * 0.5,
                    ),
                };
                self.retire_automation_input()?;
                return self.update_input(
                    self.viewport,
                    UiInput {
                        window_focused: Some(true),
                        pointer: Some(eui::PointerState {
                            position: target_pos,
                            pressed: false,
                            released: false,
                        }),
                        scroll_delta: Vec2::new(delta[0], delta[1]),
                        ..Default::default()
                    },
                    None,
                    None,
                    self.input_lease(),
                    false,
                );
            }
            RuntimeUiAutomationAction::PointerDrag {
                from,
                to,
                button,
                steps,
            } => {
                if !from.iter().chain(to.iter()).all(|v| v.is_finite()) || !(1..=32).contains(&steps)
                {
                    return Err(error(
                        "runtime.value",
                        "pointer_drag coordinates must be finite and steps in 1..=32",
                    ));
                }
                let start = Vec2::new(node.bounds.min.x + from[0], node.bounds.min.y + from[1]);
                let end = Vec2::new(node.bounds.min.x + to[0], node.bounds.min.y + to[1]);
                self.retire_automation_input()?;
                let down_lease = self.input_lease();
                let mut down = UiInput {
                    window_focused: Some(true),
                    pointer: Some(eui::PointerState {
                        position: start,
                        pressed: button == eui::PointerButton::Primary,
                        released: false,
                    }),
                    ..Default::default()
                };
                match button {
                    eui::PointerButton::Primary => down.pointer_pressed = true,
                    eui::PointerButton::Secondary => down.secondary_pointer_pressed = true,
                    eui::PointerButton::Middle => down.middle_pointer = Some(true),
                    eui::PointerButton::Back | eui::PointerButton::Forward => {
                        return Err(error(
                            "runtime.value",
                            "pointer_drag supports primary, secondary, or middle button",
                        ));
                    }
                }
                let combined =
                    self.update_input(self.viewport, down, None, None, down_lease, false)?;
                let mut mesh_changed = combined.frame.mesh_changed;
                let mut wheel_consumed = combined.frame.wheel_consumed;
                let mut events = combined.events;
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let pos = Vec2::new(start.x + (end.x - start.x) * t, start.y + (end.y - start.y) * t);
                    let move_lease = self.input_lease();
                    let step = self.update_input(
                        self.viewport,
                        UiInput {
                            window_focused: Some(true),
                            pointer: Some(eui::PointerState {
                                position: pos,
                                pressed: button == eui::PointerButton::Primary,
                                released: false,
                            }),
                            ..Default::default()
                        },
                        None,
                        None,
                        move_lease,
                        false,
                    )?;
                    mesh_changed |= step.frame.mesh_changed;
                    wheel_consumed |= step.frame.wheel_consumed;
                    events.extend(step.events);
                }
                let mut up = UiInput {
                    window_focused: Some(true),
                    pointer: Some(eui::PointerState {
                        position: end,
                        pressed: false,
                        released: button == eui::PointerButton::Primary,
                    }),
                    ..Default::default()
                };
                if button == eui::PointerButton::Secondary {
                    up.secondary_pointer_released = true;
                } else if button == eui::PointerButton::Middle {
                    up.middle_pointer = Some(false);
                }
                let up_lease = self.input_lease();
                let mut final_step =
                    self.update_input(self.viewport, up, None, None, up_lease, false)?;
                mesh_changed |= final_step.frame.mesh_changed;
                wheel_consumed |= final_step.frame.wheel_consumed;
                events.extend(final_step.events);
                final_step.frame.mesh_changed = mesh_changed;
                final_step.frame.wheel_consumed = wheel_consumed;
                final_step.events = events;
                return Ok(final_step);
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
                    false,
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
            false,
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
