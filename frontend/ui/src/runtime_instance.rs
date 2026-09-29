//! Independent runtime UI model and canonical input driver. No author view or writer.
use crate::prepared_scene::{PreparedUiDocument, PreparedUiScene};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::layout::LayoutError;
use eui::{
    SharedFontAtlas, SharedImageAtlas, Theme, UiActionKind, UiActionValue, UiEventKind, UiFrame,
    UiInput, UiScene, UiValue, WidgetFactoryRegistry, WidgetId,
};
use math::Vec2;
use std::{collections::BTreeMap, fmt};
use ui_editor::UiNodeId;

pub const MAX_RUNTIME_VALUE_BYTES: usize = 1024 * 1024;
pub const MAX_RUNTIME_STATE_BYTES: usize = 2 * 1024 * 1024;
fn error(field: &str, message: impl Into<String>) -> LayoutError {
    LayoutError::new(field, message)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeInputGate {
    Running,
    Paused,
    Closing,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RuntimeInputLease {
    instance: UiNodeId,
    generation: u64,
    focus_generation: u64,
    focused: Option<WidgetId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeUiEventKind {
    Activated,
    ValueChanged,
    Submitted,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiEvent {
    pub source: UiNodeId,
    pub kind: RuntimeUiEventKind,
    pub value: Option<UiValue>,
    pub sensitive: bool,
}
pub struct RuntimeUiFrame {
    pub frame: UiFrame,
    pub events: Vec<RuntimeUiEvent>,
}
#[derive(Clone, PartialEq)]
struct NodeState {
    tag: String,
    text: Option<String>,
    value: Option<UiValue>,
    visible: bool,
    enabled: bool,
    sensitive: bool,
}
impl fmt::Debug for NodeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut d = f.debug_struct("RuntimeWidgetState");
        d.field("tag", &self.tag)
            .field("visible", &self.visible)
            .field("enabled", &self.enabled)
            .field("sensitive", &self.sensitive);
        if self.sensitive {
            d.field("text", &"<redacted>").field("value", &"<redacted>");
        } else {
            d.field("text", &self.text).field("value", &self.value);
        }
        d.finish()
    }
}
#[derive(Clone, Debug, Default)]
pub struct RuntimeUiState {
    nodes: BTreeMap<UiNodeId, NodeState>,
    retained_bytes: usize,
}
fn value_bytes(value: &UiValue) -> usize {
    match value {
        UiValue::Text(value) => value.len(),
        _ => 8,
    }
}
impl RuntimeUiState {
    pub fn retained_value_bytes(&self) -> usize {
        self.retained_bytes
    }
    fn node_bytes(node: &NodeState) -> usize {
        node.text.as_ref().map_or(0, String::len) + node.value.as_ref().map_or(0, value_bytes)
    }
    fn validate_node(node: &NodeState) -> Result<(), LayoutError> {
        if node
            .text
            .as_ref()
            .is_some_and(|text| text.len() > MAX_RUNTIME_VALUE_BYTES)
            || node
                .value
                .as_ref()
                .is_some_and(|value| value_bytes(value) > MAX_RUNTIME_VALUE_BYTES)
        {
            return Err(error("runtime.capacity", "UI value exceeds 1 MiB budget"));
        }
        if matches!(node.value,Some(UiValue::Number(value)) if !value.is_finite()) {
            return Err(error("runtime.value", "UI numeric values must be finite"));
        }
        Ok(())
    }
    fn validate(&mut self) -> Result<(), LayoutError> {
        let bytes = self.nodes.values().map(Self::node_bytes).sum();
        if bytes > MAX_RUNTIME_STATE_BYTES {
            return Err(error("runtime.capacity", "UI state exceeds 2 MiB budget"));
        }
        for node in self.nodes.values() {
            Self::validate_node(node)?;
        }
        self.retained_bytes = bytes;
        Ok(())
    }
    fn check_replacement(&self, node: UiNodeId, state: &NodeState) -> Result<usize, LayoutError> {
        Self::validate_node(state)?;
        let bytes =
            self.retained_bytes - Self::node_bytes(self.node(node)?) + Self::node_bytes(state);
        if bytes > MAX_RUNTIME_STATE_BYTES {
            return Err(error("runtime.capacity", "UI state exceeds 2 MiB budget"));
        }
        Ok(bytes)
    }
    fn node(&self, node: UiNodeId) -> Result<&NodeState, LayoutError> {
        self.nodes.get(&node).ok_or_else(|| {
            error(
                "runtime.target",
                "UI source does not belong to this instance",
            )
        })
    }
    pub fn get_text(&self, node: UiNodeId) -> Result<String, LayoutError> {
        let node = self.node(node)?;
        if node.sensitive {
            return Err(error(
                "runtime.sensitive",
                "protected UI value is not readable",
            ));
        }
        node.text
            .clone()
            .or_else(|| match &node.value {
                Some(UiValue::Text(value)) => Some(value.clone()),
                _ => None,
            })
            .ok_or_else(|| error("runtime.unsupported", "widget has no supported text value"))
    }
    pub fn get_value(&self, node: UiNodeId) -> Result<UiValue, LayoutError> {
        let node = self.node(node)?;
        if node.sensitive {
            return Err(error(
                "runtime.sensitive",
                "protected UI value is not readable",
            ));
        }
        node.value
            .clone()
            .or_else(|| node.text.clone().map(UiValue::Text))
            .ok_or_else(|| error("runtime.unsupported", "widget has no supported value"))
    }
    pub fn is_sensitive(&self, node: UiNodeId) -> Result<bool, LayoutError> {
        Ok(self.node(node)?.sensitive)
    }
    pub fn is_visible(&self, node: UiNodeId) -> Result<bool, LayoutError> {
        Ok(self.node(node)?.visible)
    }
    pub fn is_enabled(&self, node: UiNodeId) -> Result<bool, LayoutError> {
        Ok(self.node(node)?.enabled)
    }
}

pub struct RuntimeUiInstance {
    prepared: PreparedUiDocument,
    built: PreparedUiScene,
    state: RuntimeUiState,
    instance: UiNodeId,
    generation: u64,
    gate: RuntimeInputGate,
    closed: bool,
    viewport: Vec2,
    font: SharedFontAtlas,
    images: SharedImageAtlas,
    theme: Theme,
    composition_origin: Option<RuntimeInputLease>,
    pending_ime_commit: Option<Option<RuntimeInputLease>>,
    retired_composition: bool,
    paint_revision: u64,
    replaying: bool,
    automation_epoch: u64,
}
impl RuntimeUiInstance {
    pub fn build(
        prepared: &PreparedUiDocument,
        registry: &WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
    ) -> Result<Self, LayoutError> {
        let built = PreparedUiScene::build(
            prepared,
            registry,
            font.clone(),
            images.clone(),
            theme,
            true,
        )?;
        let mut state = RuntimeUiState::default();
        // This one-time UI construction adapter captures resolved initial configuration.
        // Runtime getters below never pull current Widget state.
        for node in prepared.nodes() {
            let widget = built.widgets[&node.node];
            let seeded = built
                .scene
                .with_widget(widget, |widget| {
                    let mut state = NodeState {
                        tag: node.tag.clone(),
                        text: None,
                        value: None,
                        visible: node.visible,
                        enabled: true,
                        sensitive: false,
                    };
                    if let Some(widget) = widget.as_any().downcast_ref::<eui::Label>() {
                        state.text = Some(widget.text().into());
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::Button>() {
                        state.text = Some(widget.label().into());
                        state.enabled = widget.is_enabled();
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::TextInput>() {
                        state.value = Some(UiValue::Text(widget.text().into()));
                        state.enabled = widget.is_enabled();
                        state.sensitive = widget.is_password();
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::Checkbox>() {
                        state.text = Some(widget.label().into());
                        state.value = Some(UiValue::Bool(widget.is_checked()));
                        state.enabled = widget.is_enabled();
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::Switch>() {
                        state.value = Some(UiValue::Bool(widget.checked()));
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::Slider>() {
                        state.value = Some(UiValue::Number(widget.value() as f64));
                        state.enabled = widget.is_enabled();
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::InputNumber>()
                    {
                        state.value = Some(UiValue::Number(widget.value()));
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::ProgressBar>()
                    {
                        state.value = Some(UiValue::Number(widget.value() as f64));
                    }
                    state
                })
                .ok_or_else(|| error("runtime.source", "constructed widget missing"))?;
            state.nodes.insert(node.node, seeded);
        }
        state.validate()?;
        Ok(Self {
            prepared: prepared.clone(),
            built,
            state,
            instance: SystemIdGenerator.generate(),
            generation: 0,
            gate: RuntimeInputGate::Paused,
            closed: false,
            viewport: Vec2::ZERO,
            font,
            images,
            theme,
            composition_origin: None,
            pending_ime_commit: None,
            retired_composition: false,
            paint_revision: 0,
            replaying: false,
            automation_epoch: 0,
        })
    }
    fn live(&self) -> Result<(), LayoutError> {
        if self.closed {
            Err(error("runtime.closed", "UI instance has been closed"))
        } else {
            Ok(())
        }
    }
    fn retire_composition(&mut self) {
        self.composition_origin = None;
        self.pending_ime_commit = None;
        self.retired_composition = true;
    }
    pub fn composition_lease(&self) -> Option<RuntimeInputLease> {
        self.composition_origin
    }
    /// End an ordered Host input batch. Empty preedit cancellation must not
    /// classify ordinary text arriving in a later batch as an IME commit.
    pub fn finish_input_batch(&mut self) {
        self.pending_ime_commit = None;
    }

    fn retire(&mut self) -> Result<(), LayoutError> {
        self.retire_composition();
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| error("runtime.lease", "UI instance generation exhausted"))?;
        if let Some(widget) = self.built.scene.focused_widget() {
            self.built.scene.retire_widget_edit_session(widget, true);
        }
        self.built.scene.reset_clipboard_session();
        Ok(())
    }
    /// View-only change stamp for a mounted surface. Never author or input authority.
    pub fn paint_revision(&self) -> u64 {
        self.paint_revision
    }
    fn changed_paint(&mut self) {
        self.paint_revision = self.paint_revision.wrapping_add(1);
    }

    pub fn input_lease(&self) -> RuntimeInputLease {
        RuntimeInputLease {
            instance: self.instance,
            generation: self.generation,
            focus_generation: self.built.scene.focus_generation(),
            focused: self.built.scene.focused_widget(),
        }
    }
    pub fn set_input_gate(&mut self, gate: RuntimeInputGate) -> Result<(), LayoutError> {
        self.live()?;
        if self.gate != gate {
            self.retire()?;
            self.gate = gate;
        }
        Ok(())
    }
    /// Observe actual Host/area activation; never activates a platform window.
    /// Deactivation is a lifecycle transition, not a business submit.
    pub fn set_host_focus(&mut self, focused: bool) -> Result<(), LayoutError> {
        self.live()?;
        if self.built.scene.is_window_focused() == focused {
            return Ok(());
        }
        if !focused {
            self.retire()?;
        }
        let frame = self.built.scene.update(
            self.viewport,
            UiInput {
                window_focused: Some(focused),
                ..Default::default()
            },
        );
        if frame.mesh_changed {
            self.changed_paint();
        }
        Ok(())
    }
    pub fn input_gate(&self) -> RuntimeInputGate {
        self.gate
    }
    pub fn scene(&self) -> &UiScene {
        &self.built.scene
    }
    pub fn state(&self) -> &RuntimeUiState {
        &self.state
    }
    pub fn retained_value_bytes(&self) -> usize {
        self.state.retained_value_bytes()
    }
    pub fn node_ids(&self) -> Vec<UiNodeId> {
        self.state.nodes.keys().copied().collect()
    }
    pub fn widget_for(&self, node: UiNodeId) -> Option<WidgetId> {
        self.built.widgets.get(&node).copied()
    }
    pub fn node_for(&self, widget: WidgetId) -> Option<UiNodeId> {
        self.built
            .widgets
            .iter()
            .find_map(|(node, id)| (*id == widget).then_some(*node))
    }
    pub fn clipboard_context(
        &self,
    ) -> Option<(
        eui::ClipboardSessionId,
        eui::ClipboardTarget,
        eui::ClipboardSnapshot,
    )> {
        if self.closed
            || self.gate != RuntimeInputGate::Running
            || self.viewport.x <= 0.
            || self.viewport.y <= 0.
            || !self.built.scene.is_window_focused()
        {
            return None;
        }
        self.built
            .scene
            .clipboard_offer()
            .map(|(target, snapshot)| (self.built.scene.clipboard_session(), target, snapshot))
    }
    pub fn complete_clipboard(
        &mut self,
        completion: eui::ClipboardCompletion,
    ) -> Result<bool, LayoutError> {
        self.live()?;
        if self.gate != RuntimeInputGate::Running
            || completion.session != self.built.scene.clipboard_session()
        {
            return Ok(false);
        }
        if matches!(&completion.result,Ok(Some(text)) if text.len()>MAX_RUNTIME_VALUE_BYTES) {
            return Err(error("runtime.capacity", "clipboard input exceeds budget"));
        }
        self.built.scene.complete_clipboard(completion);
        Ok(true)
    }
    pub fn get_text(&self, node: UiNodeId) -> Result<String, LayoutError> {
        self.live()?;
        self.state.get_text(node)
    }
    pub fn get_value(&self, node: UiNodeId) -> Result<UiValue, LayoutError> {
        self.live()?;
        self.state.get_value(node)
    }
    fn commit_state(&mut self, node: UiNodeId, state: NodeState) -> Result<(), LayoutError> {
        let bytes = self.state.check_replacement(node, &state)?;
        let changed = self.state.node(node)? != &state;
        self.state.nodes.insert(node, state);
        self.state.retained_bytes = bytes;
        if changed {
            self.changed_paint();
        }
        Ok(())
    }
    pub fn set_text(&mut self, node: UiNodeId, text: &str) -> Result<(), LayoutError> {
        self.live()?;
        let original = self.state.node(node)?.clone();
        let mut candidate = original.clone();
        let value = UiValue::Text(text.into());
        if matches!(candidate.value, Some(UiValue::Text(_))) {
            candidate.value = Some(value.clone());
        } else if candidate.text.is_some() {
            candidate.text = Some(text.into());
        } else {
            return Err(error(
                "runtime.unsupported",
                "widget has no supported text setter",
            ));
        }
        self.state.check_replacement(node, &candidate)?;
        if !self.replaying && original == candidate && original.tag != "TextInput" {
            return Ok(());
        }
        let id = self.built.widgets[&node];
        let supported = self
            .built
            .scene
            .with_widget_mut_preserving_structure(id, |widget| {
                if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Label>() {
                    widget.set_text(text);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Button>() {
                    widget.set_label(text);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::TextInput>() {
                    widget.set_text_silent(text);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Checkbox>() {
                    widget.set_label(text);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if !supported {
            return Err(error("runtime.unsupported", "text setter is unavailable"));
        }
        if matches!(original.value, Some(UiValue::Text(_))) {
            self.built.scene.retire_widget_edit_session(id, false);
            if self.built.scene.focused_widget() == Some(id) {
                self.retire_composition();
            }
        }
        self.commit_state(node, candidate)
    }
    pub fn set_value(&mut self, node: UiNodeId, value: UiValue) -> Result<UiValue, LayoutError> {
        self.live()?;
        let original = self.state.node(node)?.clone();
        if matches!(value, UiValue::Text(_))
            && (matches!(original.value, Some(UiValue::Text(_)))
                || original.value.is_none() && original.text.is_some())
        {
            let UiValue::Text(text) = &value else {
                unreachable!()
            };
            self.set_text(node, text)?;
            return Ok(value);
        }
        if !matches!(
            (&original.value, &value),
            (Some(UiValue::Bool(_)), UiValue::Bool(_))
                | (Some(UiValue::Number(_)), UiValue::Number(_))
        ) {
            return Err(error("runtime.type", "UI value type does not match widget"));
        }
        if matches!(value,UiValue::Number(value) if !value.is_finite()) {
            return Err(error("runtime.value", "UI number must be finite"));
        }
        let id = self.built.widgets[&node];
        let normalized = self
            .built
            .scene
            .with_widget(id, |widget| match &value {
                UiValue::Number(value) => {
                    if let Some(widget) = widget.as_any().downcast_ref::<eui::Slider>() {
                        let value = *value as f32;
                        if !value.is_finite() {
                            return None;
                        }
                        Some(UiValue::Number(widget.normalize_value(value) as f64))
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::InputNumber>()
                    {
                        Some(UiValue::Number(widget.normalize_value(*value)))
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::ProgressBar>()
                    {
                        let value = *value as f32;
                        if !value.is_finite() {
                            return None;
                        }
                        Some(UiValue::Number(widget.normalize_value(value) as f64))
                    } else {
                        None
                    }
                }
                UiValue::Bool(value) => Some(UiValue::Bool(*value)),
                _ => None,
            })
            .flatten()
            .ok_or_else(|| error("runtime.unsupported", "value normalization unavailable"))?;
        let mut candidate = original;
        candidate.value = Some(normalized.clone());
        self.state.check_replacement(node, &candidate)?;
        if !self.replaying && self.state.node(node)? == &candidate {
            return Ok(normalized);
        }
        let applied = self
            .built
            .scene
            .with_widget_mut_preserving_structure(id, |widget| match normalized {
                UiValue::Bool(value) => {
                    if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Checkbox>() {
                        widget.set_checked(value);
                        true
                    } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Switch>() {
                        widget.set_checked(value);
                        true
                    } else {
                        false
                    }
                }
                UiValue::Number(value) => {
                    if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Slider>() {
                        widget.set_value(value as f32);
                        true
                    } else if let Some(widget) =
                        widget.as_any_mut().downcast_mut::<eui::InputNumber>()
                    {
                        widget.set_value(value);
                        true
                    } else if let Some(widget) =
                        widget.as_any_mut().downcast_mut::<eui::ProgressBar>()
                    {
                        widget.set_value(value as f32);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            })
            .unwrap_or(false);
        if !applied {
            return Err(error("runtime.unsupported", "value setter unavailable"));
        }
        self.commit_state(node, candidate)?;
        Ok(normalized)
    }
    pub fn set_visible(&mut self, node: UiNodeId, visible: bool) -> Result<(), LayoutError> {
        self.live()?;
        let mut state = self.state.node(node)?.clone();
        if !self.replaying && state.visible == visible {
            return Ok(());
        }
        if !visible {
            self.retire()?;
        }
        let id =
            *self.built.visibility.get(&node).ok_or_else(|| {
                error("runtime.unsupported", "runtime visibility adapter missing")
            })?;
        self.built
            .scene
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Visibility>()
                    .unwrap()
                    .set_visibility(if visible {
                        eui::WidgetVisibility::Visible
                    } else {
                        eui::WidgetVisibility::Hidden
                    })
            });
        state.visible = visible;
        self.commit_state(node, state)
    }
    pub fn set_enabled(&mut self, node: UiNodeId, enabled: bool) -> Result<(), LayoutError> {
        self.live()?;
        let mut state = self.state.node(node)?.clone();
        let id = self.built.widgets[&node];
        if !matches!(
            state.tag.as_str(),
            "Button" | "TextInput" | "Checkbox" | "Switch" | "Slider" | "InputNumber"
        ) {
            return Err(error(
                "runtime.unsupported",
                "widget cannot be enabled/disabled",
            ));
        }
        if !self.replaying && state.enabled == enabled {
            return Ok(());
        }
        if !enabled {
            self.retire()?;
        }
        let applied = self
            .built
            .scene
            .with_widget_mut_preserving_structure(id, |widget| {
                if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Button>() {
                    widget.set_enabled(enabled);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::TextInput>() {
                    widget.set_enabled(enabled);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Checkbox>() {
                    widget.set_enabled(enabled);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Switch>() {
                    widget.set_enabled(enabled);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Slider>() {
                    widget.set_enabled(enabled);
                    true
                } else if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::InputNumber>()
                {
                    widget.set_enabled(enabled);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if !applied {
            return Err(error(
                "runtime.unsupported",
                "widget cannot be enabled/disabled",
            ));
        }
        state.enabled = enabled;
        self.commit_state(node, state)
    }
    pub fn focus(&mut self, node: UiNodeId) -> Result<(), LayoutError> {
        self.live()?;
        let state = self.state.node(node)?;
        if !state.visible || !state.enabled || self.viewport.x <= 0. || self.viewport.y <= 0. {
            return Err(error("runtime.focus", "UI target is not active"));
        }
        let id = self.built.widgets[&node];
        let old = self.built.scene.focused_widget();
        if self.built.scene.request_focus_silent(id) {
            if old.is_some() && old != Some(id) {
                self.retire_composition();
            }
            Ok(())
        } else {
            Err(error("runtime.focus", "UI target is not focusable"))
        }
    }
    pub fn close(&mut self) -> Result<(), LayoutError> {
        if !self.closed {
            self.retire()?;
            self.gate = RuntimeInputGate::Closing;
            self.closed = true;
        }
        Ok(())
    }
    pub fn arrange(&mut self, size: Vec2) -> Result<RuntimeUiFrame, LayoutError> {
        self.update_with_lease(size, UiInput::default(), None, self.input_lease())
    }
    pub fn update(&mut self, size: Vec2, input: UiInput) -> Result<RuntimeUiFrame, LayoutError> {
        self.update_with_lease(size, input, None, self.input_lease())
    }
    pub fn update_event(
        &mut self,
        size: Vec2,
        input: UiInput,
        event: UiEventKind,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        self.update_with_lease(size, input, Some(event), self.input_lease())
    }
    pub fn update_with_lease(
        &mut self,
        size: Vec2,
        input: UiInput,
        event: Option<UiEventKind>,
        lease: RuntimeInputLease,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        self.update_input(size, input, event, None, lease)
    }
    fn update_input(
        &mut self,
        size: Vec2,
        mut input: UiInput,
        event: Option<UiEventKind>,
        semantic: Option<eui::SemanticsActionRequest>,
        lease: RuntimeInputLease,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        self.live()?;
        if lease != self.input_lease() {
            return Err(error("runtime.lease", "UI input lease has retired"));
        }
        if !size.x.is_finite() || !size.y.is_finite() || size.x < 0. || size.y < 0. {
            return Err(error(
                "runtime.viewport",
                "UI viewport must be finite and nonnegative",
            ));
        }
        self.viewport = size;
        let active = self.gate == RuntimeInputGate::Running && size.x > 0. && size.y > 0.;
        let delta_seconds = if input.delta_seconds.is_finite() && input.delta_seconds >= 0. {
            input.delta_seconds
        } else {
            0.
        };
        let input_bytes = input.text_edit.as_ref().map_or(0, |edit| {
            edit.insert.as_ref().map_or(0, String::len)
                + edit.preedit.as_ref().map_or(0, String::len)
        });
        let event_bytes = match &event {
            Some(UiEventKind::Text(event)) => event.text.len(),
            Some(UiEventKind::Ime(event)) => event.preedit.len(),
            Some(UiEventKind::Command(event)) => event.text.as_ref().map_or(0, String::len),
            _ => 0,
        };
        if input_bytes > MAX_RUNTIME_VALUE_BYTES || event_bytes > MAX_RUNTIME_VALUE_BYTES {
            return Err(error("runtime.capacity", "UI input text exceeds budget"));
        }
        if !active {
            input = UiInput {
                window_focused: Some(false),
                delta_seconds,
                ..Default::default()
            };
        }
        let accepts_input = active
            && input
                .window_focused
                .unwrap_or_else(|| self.built.scene.is_window_focused());
        if accepts_input {
            if self
                .composition_origin
                .is_some_and(|origin| origin != lease)
            {
                self.retire_composition();
            }
            let preedit = match &event {
                Some(UiEventKind::Ime(event)) => Some(event.preedit.as_str()),
                _ => input
                    .text_edit
                    .as_ref()
                    .and_then(|edit| edit.preedit.as_deref()),
            };
            if let Some(preedit) = preedit {
                if !preedit.is_empty() {
                    self.composition_origin = Some(lease);
                    self.pending_ime_commit = None;
                    self.retired_composition = false;
                } else {
                    self.pending_ime_commit = Some(
                        self.composition_origin
                            .or_else(|| (!self.retired_composition).then_some(lease)),
                    );
                }
            }
            let text = matches!(&event, Some(UiEventKind::Text(_)))
                || input
                    .text_edit
                    .as_ref()
                    .is_some_and(|edit| edit.insert.is_some());
            if text {
                if let Some(origin) = self.pending_ime_commit.take() {
                    if origin != Some(lease) {
                        return Err(error(
                            "runtime.ime.origin",
                            "IME commit origin has retired; start a new composition before committing",
                        ));
                    }
                    self.composition_origin = None;
                }
            } else if !matches!(&event, Some(UiEventKind::Ime(_)))
                && input
                    .text_edit
                    .as_ref()
                    .is_none_or(|edit| edit.preedit.is_none())
            {
                self.pending_ime_commit = None;
            }
        } else {
            self.pending_ime_commit = None;
        }
        // UiScene's explicit event path can still dispatch Text to a retained
        // focus while its window deactivates. The instance input adapter gates
        // all supplied edits before that dispatch, preserving the real blur itself.
        if !accepts_input {
            if self.built.scene.focused_widget().is_some() {
                self.retire_composition();
            }
            input = UiInput {
                window_focused: Some(false),
                delta_seconds,
                ..Default::default()
            };
        }
        if accepts_input && (semantic.is_some() || event.is_some() || input.text_edit.is_some()) {
            self.automation_epoch = self.automation_epoch.checked_add(1).ok_or_else(|| {
                error(
                    "runtime.automation.epoch",
                    "input observation epoch exhausted",
                )
            })?;
        }
        let mut frame = if accepts_input {
            if let Some(request) = semantic {
                self.built
                    .scene
                    .update_with_semantics_action(size, input, request)
            } else if let Some(event) = event {
                self.built.scene.update_with_event(size, input, event)
            } else {
                self.built.scene.update(size, input)
            }
        } else {
            self.built.scene.update(size, input)
        };
        if frame.mesh_changed {
            self.changed_paint();
        }
        let after = self.input_lease();
        if lease.focused.is_some() && after.focused != lease.focused {
            self.retire_composition();
        }
        if frame.actions.is_empty() {
            frame.ui_events.clear();
            return Ok(RuntimeUiFrame {
                frame,
                events: Vec::new(),
            });
        }
        let mut candidate = self.state.clone();
        let mut events = Vec::new();
        if active {
            for action in &frame.actions {
                let Some(node) = self.node_for(action.source) else {
                    continue;
                };
                let Some(state) = candidate.nodes.get_mut(&node) else {
                    continue;
                };
                let kind = match action.kind {
                    UiActionKind::Activated => RuntimeUiEventKind::Activated,
                    UiActionKind::ValueChanged => RuntimeUiEventKind::ValueChanged,
                    UiActionKind::Submitted => RuntimeUiEventKind::Submitted,
                    _ => continue,
                };
                let value = match &action.value {
                    UiActionValue::Text(value) => Some(UiValue::Text(value.clone())),
                    UiActionValue::Bool(value) => Some(UiValue::Bool(*value)),
                    UiActionValue::Number(value) => Some(UiValue::Number(*value)),
                    _ => None,
                };
                if matches!(
                    kind,
                    RuntimeUiEventKind::ValueChanged | RuntimeUiEventKind::Submitted
                ) {
                    if let Some(value) = &value {
                        state.value = Some(value.clone());
                    }
                }
                let sensitive = state.sensitive || action.sensitive;
                events.push(RuntimeUiEvent {
                    source: node,
                    kind,
                    value: if sensitive { None } else { value },
                    sensitive,
                });
            }
        }
        if let Err(problem) = candidate.validate() {
            self.replay_state()?;
            self.retire()?;
            let _ = self.built.scene.update(size, UiInput::default());
            return Err(problem);
        }
        self.state = candidate;
        // Business events have their own scoped queue. Never leak actions into the
        // outer author command dispatcher; the platform frame retains only effects.
        frame.actions.clear();
        frame.ui_events.clear();
        Ok(RuntimeUiFrame { frame, events })
    }
    fn replay_state(&mut self) -> Result<(), LayoutError> {
        let state = self.state.clone();
        self.replaying = true;
        let result = (|| {
            for (node, saved) in &state.nodes {
                if let Some(text) = &saved.text {
                    self.set_text(*node, text)?;
                }
                if let Some(value) = &saved.value {
                    self.set_value(*node, value.clone())?;
                }
                self.set_visible(*node, saved.visible)?;
                if matches!(
                    saved.tag.as_str(),
                    "Button" | "TextInput" | "Checkbox" | "Switch" | "Slider" | "InputNumber"
                ) {
                    self.set_enabled(*node, saved.enabled)?;
                }
            }
            Ok(())
        })();
        self.replaying = false;
        result
    }
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), LayoutError> {
        self.live()?;
        if format!("{:?}", self.theme) == format!("{:?}", theme) {
            return Ok(());
        }
        self.retire()?;
        let prepared = self
            .built
            .output
            .prepare_theme_update(&self.built.scene, &theme)
            .map_err(|problem| error("runtime.theme", problem.to_string()))?;
        self.built
            .scene
            .set_theme(theme)
            .map_err(|problem| error("runtime.theme", problem.to_string()))?;
        self.built
            .output
            .apply_theme_update(&mut self.built.scene, prepared);
        self.theme = theme;
        self.replay_state()?;
        self.changed_paint();
        Ok(())
    }
    pub fn rebuild_retaining_state(
        &mut self,
        registry: &WidgetFactoryRegistry,
    ) -> Result<(), LayoutError> {
        self.live()?;
        let next = PreparedUiScene::build(
            &self.prepared,
            registry,
            self.font.clone(),
            self.images.clone(),
            self.theme,
            true,
        )?;
        self.retire()?;
        let old = std::mem::replace(&mut self.built, next);
        if let Err(problem) = self.replay_state() {
            self.built = old;
            return Err(problem);
        }
        self.changed_paint();
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[path = "runtime_instance/automation.rs"]
mod automation;
pub use automation::{
    RuntimeUiAutomationAction, RuntimeUiAutomationActionKind, RuntimeUiAutomationNode,
    RuntimeUiAutomationObservation, RuntimeUiAutomationTarget,
};
