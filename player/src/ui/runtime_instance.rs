//! Independent runtime UI model and canonical input driver. No author view or writer.
use super::prepared_scene::{PreparedUiDocument, PreparedUiScene};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_ui::UiNodeId;
use eui::layout::LayoutError;
use eui::{
    SharedFontAtlas, SharedImageAtlas, Theme, UiActionKind, UiActionValue, UiEventKind, UiFrame,
    UiInput, UiScene, UiValue, WidgetFactoryRegistry, WidgetId,
};
use math::Vec2;
use std::{collections::BTreeMap, fmt};

pub const MAX_RUNTIME_VALUE_BYTES: usize = 1024 * 1024;
pub const MAX_RUNTIME_STATE_BYTES: usize = 2 * 1024 * 1024;
fn error(field: &str, message: impl Into<String>) -> LayoutError {
    LayoutError::new(field, message)
}
#[cfg(feature = "color-picker")]
fn color_picker_action_value(value: &UiActionValue) -> Option<UiValue> {
    let text = match value {
        UiActionValue::Color { rgba, .. } => {
            let [r, g, b, a] = *rgba;
            if a == 255 {
                format!("#{r:02X}{g:02X}{b:02X}")
            } else {
                format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
            }
        }
        UiActionValue::Text(text) => text.clone(),
        UiActionValue::None => String::new(),
        _ => return None,
    };
    Some(UiValue::Text(text))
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
    source_generation: u64,
    view: UiNodeId,
    focus_generation: u64,
    focused: Option<WidgetId>,
}
impl RuntimeInputLease {
    /// AX source ownership survives an ordinary focus transition, while rebuild,
    /// gate, resize and instance changes still retire the source completely.
    pub fn view(self) -> UiNodeId {
        self.view
    }
    pub fn same_view_generation(self, other: Self) -> bool {
        self.instance == other.instance
            && self.source_generation == other.source_generation
            && self.view == other.view
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeUiEventKind {
    Activated,
    ValueChanged,
    EditConfirmed,
    Submitted,
    PlotViewRequested,
    PlotPointDragged,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeUiEvent {
    pub source: UiNodeId,
    pub kind: RuntimeUiEventKind,
    pub value: Option<UiValue>,
    pub sensitive: bool,
    pub plot_view: Option<cell_ui_eui::plot::View>,
    pub plot_point: Option<cell_ui_eui::plot::PointDrag>,
}
pub struct RuntimeUiFrame {
    pub frame: UiFrame,
    pub events: Vec<RuntimeUiEvent>,
    pub navigation_consumed: bool,
}
#[derive(Clone, PartialEq)]
struct NodeState {
    tag: String,
    author_name: Option<String>,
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
#[derive(Clone, Debug)]
pub struct RuntimeUiState {
    nodes: BTreeMap<UiNodeId, NodeState>,
    retained_bytes: usize,
    capacity: usize,
}
impl Default for RuntimeUiState {
    fn default() -> Self {
        Self {
            nodes: BTreeMap::new(),
            retained_bytes: 0,
            capacity: MAX_RUNTIME_STATE_BYTES,
        }
    }
}
fn range_scalar(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

fn value_bytes(value: &UiValue) -> usize {
    match value {
        UiValue::Text(value) => value.len(),
        UiValue::Range { .. } => 16,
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
        if matches!(node.value, Some(UiValue::Range { start, end }) if !start.is_finite() || !end.is_finite() || start > end)
        {
            return Err(error(
                "runtime.value",
                "UI range must have finite ordered endpoints",
            ));
        }
        #[cfg(feature = "color-picker")]
        if node.tag == "ColorPicker" {
            let Some(UiValue::Text(text)) = &node.value else {
                return Err(error("runtime.type", "ColorPicker value must be CSS text"));
            };
            eui::ColorPickerValue::parse_css(text)
                .map_err(|problem| error("runtime.value", problem))?;
        }
        #[cfg(not(feature = "color-picker"))]
        if node.tag == "ColorPicker" {
            return Err(error(
                "runtime.unsupported",
                "ColorPicker requires the color-picker feature",
            ));
        }
        if matches!(node.value,Some(UiValue::Number(value)) if !value.is_finite()) {
            return Err(error("runtime.value", "UI numeric values must be finite"));
        }
        Ok(())
    }
    fn validate(&mut self) -> Result<(), LayoutError> {
        let bytes = self.nodes.values().map(Self::node_bytes).sum();
        if bytes > self.capacity {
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
        if bytes > self.capacity {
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

type ProxyWidgetGeometry = BTreeMap<WidgetId, (math::Rect, math::Rect, bool, bool)>;
type ProxyGeometrySnapshot = (u64, Vec2, ProxyWidgetGeometry);

pub struct RuntimeUiInstance<R: Clone> {
    prepared: PreparedUiDocument<R>,
    built: PreparedUiScene,
    view_root: UiNodeId,
    other_views: BTreeMap<UiNodeId, PreparedUiScene>,
    view_sizes: BTreeMap<UiNodeId, Vec2>,
    view_meshes: BTreeMap<UiNodeId, eui::SharedUiMesh>,
    state: RuntimeUiState,
    instance: UiNodeId,
    generation: u64,
    source_generation: u64,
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
    view_paint_revisions: BTreeMap<UiNodeId, u64>,
    replaying: bool,
    automation_epoch: u64,
    proxy_geometry_cache: std::cell::RefCell<BTreeMap<UiNodeId, ProxyGeometrySnapshot>>,
    cached_mesh: eui::SharedUiMesh,
    deferred_slider_values: BTreeMap<UiNodeId, UiValue>,
}
impl<R: Clone> RuntimeUiInstance<R> {
    pub fn build(
        prepared: &PreparedUiDocument<R>,
        registry: &WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
    ) -> Result<Self, LayoutError> {
        let mut built = PreparedUiScene::build(
            prepared,
            registry,
            font.clone(),
            images.clone(),
            theme,
            true,
            None,
        )?;
        built.scene.update(
            Vec2::ZERO,
            UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
        );
        let mut other_views = BTreeMap::new();
        for part in &prepared.parts {
            let mut scene = PreparedUiScene::build(
                part,
                registry,
                font.clone(),
                images.clone(),
                theme,
                true,
                None,
            )?;
            scene.scene.update(
                Vec2::ZERO,
                UiInput {
                    window_focused: Some(false),
                    ..Default::default()
                },
            );
            if other_views.insert(part.root, scene).is_some() {
                return Err(error("runtime.source", "duplicate caller view"));
            }
        }
        let mut state = RuntimeUiState::default();
        // This one-time UI construction adapter captures resolved initial configuration.
        // Runtime getters below never pull current Widget state.
        for node in prepared
            .nodes()
            .chain(prepared.parts.iter().flat_map(|part| part.nodes()))
        {
            let built = if built.widgets.contains_key(&node.node) {
                &built
            } else {
                other_views
                    .values()
                    .find(|scene| scene.widgets.contains_key(&node.node))
                    .ok_or_else(|| error("runtime.source", "caller-owned node has no view"))?
            };
            let widget = built.widgets[&node.node];
            let seeded = built
                .scene
                .with_widget(widget, |widget| {
                    let mut state = NodeState {
                        tag: node.tag.clone(),
                        author_name: (!node.name.is_empty()).then(|| node.name.clone()),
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
                        state.enabled = widget.is_enabled();
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::Slider>() {
                        state.value = Some(if let Some([start, end]) = widget.range_values() {
                            UiValue::Range {
                                start: range_scalar(start),
                                end: range_scalar(end),
                            }
                        } else {
                            UiValue::Number(widget.value() as f64)
                        });
                        state.enabled = widget.is_enabled();
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::InputNumber>()
                    {
                        state.value = Some(UiValue::Number(widget.value()));
                    } else if let Some(widget) = widget.as_any().downcast_ref::<eui::ProgressBar>()
                    {
                        state.value = Some(UiValue::Number(widget.value() as f64));
                    }
                    #[cfg(feature = "math-formula")]
                    if let Some(widget) = widget.as_any().downcast_ref::<eui::MathFormula>() {
                        state.text = Some(widget.text().unwrap_or_default().into());
                    }
                    #[cfg(feature = "color-picker")]
                    if let Some(widget) = widget.as_any().downcast_ref::<eui::ColorPicker>() {
                        state.value = Some(UiValue::Text(widget.css_value()));
                        state.enabled = widget.is_enabled();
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
            view_root: prepared.root,
            other_views,
            view_sizes: BTreeMap::new(),
            view_meshes: BTreeMap::new(),
            state,
            instance: SystemIdGenerator.generate(),
            generation: 0,
            source_generation: 0,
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
            view_paint_revisions: Default::default(),
            replaying: false,
            automation_epoch: 0,
            proxy_geometry_cache: Default::default(),
            cached_mesh: Default::default(),
            deferred_slider_values: BTreeMap::new(),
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
        // Retiring an owner must discard active color candidates before a
        // hide/disable/rebuild removes their event path. No business event or
        // compensating author write is generated by this lifecycle restoration.
        #[cfg(feature = "color-picker")]
        {
            let color_nodes: Vec<_> = self
                .state
                .nodes
                .iter()
                .filter_map(|(node, state)| (state.tag == "ColorPicker").then_some(*node))
                .collect();
            for node in color_nodes {
                let Some(id) = self.built.widgets.get(&node).copied() else {
                    continue;
                };
                let cancelled = self
                    .built
                    .scene
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::ColorPicker>()
                            .map(eui::ColorPicker::cancel_edit)
                    })
                    .flatten();
                if let Some(update) = cancelled {
                    for action in update.actions {
                        if action.kind == UiActionKind::EditCancelled {
                            let mut state = self.state.node(node)?.clone();
                            state.value = color_picker_action_value(&action.value);
                            self.commit_state(node, state)?;
                        }
                    }
                }
            }
        }
        if let Some(widget) = self.built.scene.focused_widget() {
            self.built.scene.retire_widget_edit_session(widget, true);
        }
        self.built.scene.reset_clipboard_session();
        Ok(())
    }
    /// View-only change stamp for a mounted surface. Never author or input authority.
    /// Read-only parent-local mount projections. UI ownership remains with this driver.
    pub fn prepared_document(&self) -> &PreparedUiDocument<R> {
        &self.prepared
    }
    pub fn resource_mounts(&self) -> &[cell_ui::UiResourceMountPlan<R>] {
        &self.prepared.resource_mounts
    }
    pub fn binding_slot(&self) -> Option<cell_id::CellId> {
        self.prepared.binding_slot
    }
    pub fn public_slots(&self) -> &BTreeMap<cell_ui::UiPublicSlotId, cell_ui::UiPublicSlot> {
        &self.prepared.public_slots
    }
    pub fn resource_proxy(
        &self,
        node: UiNodeId,
    ) -> Option<super::resource_proxy::UiResourceProxyView> {
        self.built
            .resource_views
            .get(&node)
            .or_else(|| {
                self.other_views
                    .values()
                    .find_map(|view| view.resource_views.get(&node))
            })
            .cloned()
    }
    pub fn preferred_size(&self, max: Vec2) -> Vec2 {
        self.main_scene()
            .root()
            .measure(eui::LayoutConstraints::loose(max))
    }
    pub fn cached_mesh(&self) -> eui::SharedUiMesh {
        if self.view_root == self.prepared.root {
            self.cached_mesh.clone()
        } else {
            self.view_meshes
                .get(&self.prepared.root)
                .cloned()
                .unwrap_or_default()
        }
    }
    pub fn viewport(&self) -> Vec2 {
        self.viewport
    }
    pub fn paint_revision(&self) -> u64 {
        self.paint_revision
    }
    fn changed_paint(&mut self) {
        self.paint_revision = self.paint_revision.wrapping_add(1);
        let stamp = self.view_paint_revisions.entry(self.view_root).or_default();
        *stamp = stamp.wrapping_add(1);
    }

    pub fn input_lease(&self) -> RuntimeInputLease {
        RuntimeInputLease {
            instance: self.instance,
            generation: self.generation,
            source_generation: self.source_generation,
            view: self.view_root,
            focus_generation: self.built.scene.focus_generation(),
            focused: self.built.scene.focused_widget(),
        }
    }
    pub fn set_input_gate(&mut self, gate: RuntimeInputGate) -> Result<(), LayoutError> {
        self.live()?;
        if self.gate != gate {
            self.source_generation = self
                .source_generation
                .checked_add(1)
                .ok_or_else(|| error("runtime.lease", "source generation exhausted"))?;
            self.retire()?;
            self.gate = gate;
        }
        Ok(())
    }
    // Lifecycle-only frames do not publish business events. Cancelled numeric and
    // color drafts still restore the same checked runtime model state.
    fn restore_value_cancellations(&mut self, frame: &eui::UiFrame) -> Result<(), LayoutError> {
        for action in &frame.actions {
            if action.kind != UiActionKind::EditCancelled {
                continue;
            }
            let Some(node) = self.node_for(action.source) else {
                continue;
            };
            let mut state = self.state.node(node)?.clone();
            let value = match state.tag.as_str() {
                #[cfg(feature = "color-picker")]
                "ColorPicker" => color_picker_action_value(&action.value).ok_or_else(|| {
                    error(
                        "runtime.type",
                        "cancelled ColorPicker has an invalid value payload",
                    )
                })?,
                "Slider" => match (&state.value, &action.value) {
                    (Some(UiValue::Number(_)), UiActionValue::Number(value)) => {
                        UiValue::Number(*value)
                    }
                    (Some(UiValue::Range { .. }), UiActionValue::Range { start, end }) => {
                        UiValue::Range {
                            start: *start,
                            end: *end,
                        }
                    }
                    _ => {
                        return Err(error(
                            "runtime.type",
                            "cancelled Slider value shape does not match its runtime model",
                        ));
                    }
                },
                _ => continue,
            };
            state.value = Some(value);
            // commit_state applies the existing finite/order and retained-byte budget checks.
            self.commit_state(node, state)?;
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
        self.restore_value_cancellations(&frame)?;
        self.cached_mesh = frame.mesh.clone();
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
    /// Resolve a stable author node into the owning view and its actual paint
    /// boundary. The complete document always resolves to its main view.
    pub fn surface_view(&self, node: Option<UiNodeId>) -> Option<(UiNodeId, WidgetId)> {
        let node = node.unwrap_or(self.prepared.root);
        if node == self.prepared.root {
            return Some((node, self.main_scene().root().id()));
        }
        let view = self.view_for_node(node)?;
        let built = if view == self.view_root {
            &self.built
        } else {
            self.other_views.get(&view)?
        };
        Some((view, *built.surface_owners.get(&node)?))
    }

    pub fn surface_owner(&self, node: Option<UiNodeId>) -> Option<WidgetId> {
        self.surface_view(node).map(|(_, owner)| owner)
    }

    /// Request a runtime export without replacing the scene or its input owner.
    pub fn set_surface_export(
        &mut self,
        node: Option<UiNodeId>,
        enabled: bool,
    ) -> Result<bool, LayoutError> {
        self.live()?;
        let (view, owner) = self
            .surface_view(node)
            .ok_or_else(|| error("runtime.surface", "UI surface target has no paint boundary"))?;
        self.with_view(view, |driver| {
            Ok(driver.built.scene.set_surface_export(owner, enabled))
        })
    }

    /// Set the shared physical pixel scale of the view that paints this source.
    /// Its logical layout and the runtime input lease retain their coordinates.
    pub fn set_surface_pixel_scale(
        &mut self,
        node: Option<UiNodeId>,
        scale: f32,
    ) -> Result<bool, LayoutError> {
        self.live()?;
        let (view, _) = self
            .surface_view(node)
            .ok_or_else(|| error("runtime.surface", "UI surface target has no paint boundary"))?;
        self.with_view(view, |driver| {
            Ok(driver.built.scene.set_surface_pixel_scale(scale))
        })
    }

    /// Publish one exact texture readiness receipt without changing the focused view.
    pub fn set_surface_ready(
        &mut self,
        image: eui::ExternalImageId,
        generation: u64,
        ready: bool,
    ) -> bool {
        self.built.scene.set_surface_ready(image, generation, ready)
            || self
                .other_views
                .values_mut()
                .any(|view| view.scene.set_surface_ready(image, generation, ready))
    }

    pub(crate) fn invalidate_surface_residency(&mut self) {
        self.built.scene.invalidate_surface_residency();
        for view in self.other_views.values_mut() {
            view.scene.invalidate_surface_residency();
        }
    }

    pub fn state(&self) -> &RuntimeUiState {
        &self.state
    }
    pub fn retained_value_bytes(&self) -> usize {
        self.state.retained_value_bytes()
    }
    /// The trusted composition Host partitions its aggregate value allocation.
    /// This only changes a runtime capacity, never an author limit or document.
    pub fn set_state_budget(&mut self, bytes: usize) -> Result<(), LayoutError> {
        let bytes = bytes.min(MAX_RUNTIME_STATE_BYTES);
        if self.state.retained_bytes > bytes {
            return Err(error(
                "runtime.capacity",
                "UI instance cannot fit aggregate value budget",
            ));
        }
        self.state.capacity = bytes;
        Ok(())
    }

    pub fn node_ids(&self) -> Vec<UiNodeId> {
        self.state.nodes.keys().copied().collect()
    }
    pub fn widget_for(&self, node: UiNodeId) -> Option<WidgetId> {
        self.built
            .widgets
            .get(&node)
            .or_else(|| {
                self.other_views
                    .values()
                    .find_map(|view| view.widgets.get(&node))
            })
            .copied()
    }
    pub fn node_for(&self, widget: WidgetId) -> Option<UiNodeId> {
        self.built
            .widgets
            .iter()
            .chain(
                self.other_views
                    .values()
                    .flat_map(|view| view.widgets.iter()),
            )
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
    /// Read only a finite numeric model value without cloning an owned value.
    /// In particular, a TextInput is rejected before its text can be copied.
    pub fn get_number(&self, node: UiNodeId) -> Result<f64, LayoutError> {
        self.live()?;
        let state = self.state.node(node)?;
        if state.sensitive {
            return Err(error(
                "runtime.sensitive",
                "protected UI value is not readable",
            ));
        }
        match state.value.as_ref() {
            Some(UiValue::Number(value)) if value.is_finite() => Ok(*value),
            Some(UiValue::Number(_)) => {
                Err(error("runtime.value", "UI numeric values must be finite"))
            }
            _ => Err(error("runtime.type", "widget has no numeric model value")),
        }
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
        let root = self
            .view_for_node(node)
            .ok_or_else(|| error("runtime.source", "UI node has no view"))?;
        self.with_view(root, |driver| driver.set_text_active(node, text))
    }
    fn set_text_active(&mut self, node: UiNodeId, text: &str) -> Result<(), LayoutError> {
        self.live()?;
        let original = self.state.node(node)?.clone();
        #[cfg(feature = "color-picker")]
        if original.tag == "ColorPicker" {
            return self.set_color_picker_text_active(node, text);
        }
        #[cfg(feature = "math-formula")]
        if original.tag == "MathFormula" {
            eui::validate_formula_source(text, eui::FormulaLimits::default())
                .map_err(|e| error("runtime.formula", e.to_string()))?;
        }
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
                #[cfg(feature = "math-formula")]
                if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::MathFormula>() {
                    widget.set_text(text);
                    return true;
                }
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
    #[cfg(feature = "color-picker")]
    fn set_color_picker_text_active(
        &mut self,
        node: UiNodeId,
        text: &str,
    ) -> Result<(), LayoutError> {
        let parsed = eui::ColorPickerValue::parse_css(text)
            .map_err(|problem| error("runtime.value", problem))?;
        let id = self.built.widgets[&node];
        let normalized = self
            .built
            .scene
            .with_widget(id, |widget| {
                let picker = widget
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .ok_or_else(|| {
                        error(
                            "runtime.unsupported",
                            "ColorPicker value setter is unavailable",
                        )
                    })?;
                picker
                    .normalize_picker_value(parsed)
                    .map_err(|problem| error("runtime.value", problem))
            })
            .ok_or_else(|| error("runtime.target", "ColorPicker is unavailable"))??;
        let canonical = normalized
            .as_ref()
            .map(eui::ColorPickerValue::to_css)
            .unwrap_or_default();
        let mut candidate = self.state.node(node)?.clone();
        candidate.value = Some(UiValue::Text(canonical.clone()));
        self.state.check_replacement(node, &candidate)?;
        if !self.replaying && self.state.node(node)? == &candidate {
            return Ok(());
        }
        let applied = self
            .built
            .scene
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::ColorPicker>()
                    .is_some_and(|picker| {
                        if picker.set_css_value(&canonical).is_err() {
                            return false;
                        }
                        // This is an accepted host replacement, not a binding
                        // echo. A later cancel must not restore the old draft.
                        picker.retire_edit_candidate();
                        true
                    })
            })
            .unwrap_or(false);
        if !applied {
            return Err(error(
                "runtime.value",
                "ColorPicker rejected this CSS value",
            ));
        }
        self.built.scene.retire_widget_edit_session(id, false);
        self.commit_state(node, candidate)
    }
    pub fn set_value(&mut self, node: UiNodeId, value: UiValue) -> Result<UiValue, LayoutError> {
        let root = self
            .view_for_node(node)
            .ok_or_else(|| error("runtime.source", "UI node has no view"))?;
        self.with_view(root, |driver| driver.set_value_active(node, value))
    }
    fn set_value_active(&mut self, node: UiNodeId, value: UiValue) -> Result<UiValue, LayoutError> {
        self.live()?;
        let original = self.state.node(node)?.clone();
        #[cfg(feature = "color-picker")]
        if original.tag == "ColorPicker" {
            let UiValue::Text(text) = &value else {
                return Err(error("runtime.type", "ColorPicker expects CSS text"));
            };
            self.set_color_picker_text_active(node, text)?;
            return self.state.get_value(node);
        }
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
                | (Some(UiValue::Range { .. }), UiValue::Range { .. })
        ) {
            return Err(error("runtime.type", "UI value type does not match widget"));
        }
        if matches!(value,UiValue::Number(value) if !value.is_finite()) {
            return Err(error("runtime.value", "UI number must be finite"));
        }
        if matches!(value, UiValue::Range { start, end } if !start.is_finite() || !end.is_finite() || start > end)
        {
            return Err(error(
                "runtime.value",
                "UI range must have finite ordered endpoints",
            ));
        }
        let id = self.built.widgets[&node];
        // Guard against programmatic `UiSetValue` fighting an actively dragged Slider handle:
        // defer the write until pointer capture releases so the drag never drifts mid-gesture.
        if !self.replaying
            && original.tag == "Slider"
            && self.built.scene.active_pointer_capture() == Some(id)
        {
            self.deferred_slider_values.insert(node, value.clone());
            return Ok(original.value.unwrap_or(value));
        }
        self.deferred_slider_values.remove(&node);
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
                UiValue::Range { start, end } => {
                    let widget = widget.as_any().downcast_ref::<eui::Slider>()?;
                    let values = [*start as f32, *end as f32];
                    if widget.range_values().is_none() || !values.iter().all(|v| v.is_finite()) {
                        return None;
                    }
                    let start = widget.normalize_value(values[0]);
                    let end = widget.normalize_value(values[1]);
                    Some(UiValue::Range {
                        start: range_scalar(start.min(end)),
                        end: range_scalar(start.max(end)),
                    })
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
                UiValue::Range { start, end } => {
                    if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::Slider>() {
                        widget.set_range_values([start as f32, end as f32]);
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
        let root = self
            .view_for_node(node)
            .ok_or_else(|| error("runtime.source", "UI node has no view"))?;
        self.with_view(root, |driver| driver.set_visible_active(node, visible))
    }
    pub fn property_bindings(&self) -> &[cell_ui::binding::UiPropertyBinding] {
        &self.prepared.property_bindings
    }
    pub fn get_class(&self, node: UiNodeId) -> Result<String, LayoutError> {
        let wid = *self
            .built
            .widgets
            .get(&node)
            .or_else(|| {
                self.other_views
                    .values()
                    .find_map(|v| v.widgets.get(&node))
            })
            .ok_or_else(|| error("runtime.source", "UI node has no widget"))?;
        let cls = self
            .built
            .output
            .widget_classes(wid)
            .or_else(|| {
                self.other_views
                    .values()
                    .find_map(|v| v.output.widget_classes(wid))
            })
            .unwrap_or("");
        Ok(cls.to_owned())
    }
    pub fn set_class(&mut self, node: UiNodeId, class: &str) -> Result<(), LayoutError> {
        let root = self
            .view_for_node(node)
            .ok_or_else(|| error("runtime.source", "UI node has no view"))?;
        self.with_view(root, |driver| driver.set_class_active(node, class))
    }
    pub fn toggle_class(
        &mut self,
        node: UiNodeId,
        class: &str,
        active: bool,
    ) -> Result<(), LayoutError> {
        let current = self.get_class(node)?;
        let mut tokens: Vec<&str> = current.split_whitespace().collect();
        for tok in class.split_whitespace() {
            if active {
                if !tokens.contains(&tok) {
                    tokens.push(tok);
                }
            } else {
                tokens.retain(|t| *t != tok);
            }
        }
        let next = tokens.join(" ");
        self.set_class(node, &next)
    }
    fn set_class_active(&mut self, node: UiNodeId, class: &str) -> Result<(), LayoutError> {
        self.live()?;
        if class.len() > 2048 {
            return Err(error("runtime.capacity", "UI class string exceeds 2 KiB budget"));
        }
        let wid = *self
            .built
            .widgets
            .get(&node)
            .ok_or_else(|| error("runtime.target", "UI node has no widget"))?;
        let theme = self.theme;
        let changed = self
            .built
            .output
            .restyle_widget_classes(
                &mut self.built.scene,
                wid,
                &self.built.stylesheet,
                &theme,
                class,
            )
            .map_err(|e| error("runtime.style", e.to_string()))?;
        if changed {
            self.paint_revision = self.paint_revision.saturating_add(1);
        }
        Ok(())
    }
    fn set_visible_active(&mut self, node: UiNodeId, visible: bool) -> Result<(), LayoutError> {
        self.live()?;
        let mut state = self.state.node(node)?.clone();
        if !self.replaying && state.visible == visible {
            return Ok(());
        }
        if !visible {
            self.retire()?;
            // Retirement may have restored a cancelled color candidate.
            state = self.state.node(node)?.clone();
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
        let root = self
            .view_for_node(node)
            .ok_or_else(|| error("runtime.source", "UI node has no view"))?;
        self.with_view(root, |driver| driver.set_enabled_active(node, enabled))
    }
    fn set_enabled_active(&mut self, node: UiNodeId, enabled: bool) -> Result<(), LayoutError> {
        self.live()?;
        let mut state = self.state.node(node)?.clone();
        let id = self.built.widgets[&node];
        if !matches!(
            state.tag.as_str(),
            "Button"
                | "TextInput"
                | "Checkbox"
                | "Switch"
                | "Slider"
                | "InputNumber"
                | "ColorPicker"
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
            state = self.state.node(node)?.clone();
        }
        let applied = self
            .built
            .scene
            .with_widget_mut_preserving_structure(id, |widget| {
                #[cfg(feature = "color-picker")]
                if let Some(widget) = widget.as_any_mut().downcast_mut::<eui::ColorPicker>() {
                    widget.set_enabled(enabled);
                    return true;
                }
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
        let root = self
            .view_for_node(node)
            .ok_or_else(|| error("runtime.source", "UI node has no view"))?;
        self.focus_view(root)?;
        self.focus_active(node)
    }
    fn focus_active(&mut self, node: UiNodeId) -> Result<(), LayoutError> {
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
            self.source_generation = self
                .source_generation
                .checked_add(1)
                .ok_or_else(|| error("runtime.lease", "source generation exhausted"))?;
            self.retire()?;
            self.gate = RuntimeInputGate::Closing;
            self.closed = true;
        }
        Ok(())
    }
    pub fn arrange(&mut self, size: Vec2) -> Result<RuntimeUiFrame, LayoutError> {
        self.arrange_view(self.prepared.root, size)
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
        self.update_input(size, input, event, None, lease, false)
    }
    /// Proxy intents use a structural source lease; input and IME continue to
    /// require the exact current focus lease through update_with_lease.
    pub fn perform_proxy_semantics(
        &mut self,
        size: Vec2,
        target: WidgetId,
        action: eui::SemanticsAction,
        source: RuntimeInputLease,
    ) -> Result<RuntimeUiFrame, LayoutError> {
        self.live()?;
        if !source.same_view_generation(self.input_lease())
            || self.gate != RuntimeInputGate::Running
        {
            return Err(error("runtime.lease", "UI proxy source has retired"));
        }
        self.update_input(
            size,
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            Some(eui::SemanticsActionRequest { target, action }),
            self.input_lease(),
            false,
        )
    }
    fn update_input(
        &mut self,
        size: Vec2,
        mut input: UiInput,
        mut event: Option<UiEventKind>,
        semantic: Option<eui::SemanticsActionRequest>,
        lease: RuntimeInputLease,
        pointer_only: bool,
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
        if let Some(UiEventKind::Wheel(wheel)) = &event {
            input.pointer = Some(eui::PointerState {
                position: wheel.position,
                pressed: false,
                released: false,
            });
            input.scroll_delta = wheel.delta;
            event = None;
        }
        if pointer_only
            && (input.activate
                || input.cancel
                || input.text_edit.is_some()
                || semantic.is_some()
                || event
                    .as_ref()
                    .is_some_and(|event| !matches!(event, UiEventKind::Pointer(_))))
        {
            return Err(error(
                "runtime.pointer",
                "passive pointer input cannot carry keyboard or edit intents",
            ));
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
        if accepts_input
            && (semantic.is_some()
                || event.is_some()
                || input.text_edit.is_some()
                || input.pointer.is_some()
                || input.scroll_delta.length_squared() > f32::EPSILON)
        {
            self.automation_epoch = self.automation_epoch.checked_add(1).ok_or_else(|| {
                error(
                    "runtime.automation.epoch",
                    "input observation epoch exhausted",
                )
            })?;
        }
        // A Host-authorized pointer route may target an unfocused mounted scene.
        // Its Window focus and keyboard lease remain with the actual focused leaf.
        if pointer_only && accepts_input {
            input.window_focused = None;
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
        self.cached_mesh = frame.mesh.clone();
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
                navigation_consumed: false,
            });
        }
        if !active {
            self.restore_value_cancellations(&frame)?;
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
                #[cfg(feature = "color-picker")]
                if action.kind == UiActionKind::EditCancelled && state.tag == "ColorPicker" {
                    state.value =
                        color_picker_action_value(&action.value).or_else(|| state.value.clone());
                    continue;
                }
                if action.kind == UiActionKind::EditCancelled && state.tag == "Slider" {
                    // Restore the retained model without inventing a runtime business event.
                    state.value = match action.value {
                        UiActionValue::Number(value) => Some(UiValue::Number(value)),
                        UiActionValue::Range { start, end } => Some(UiValue::Range { start, end }),
                        _ => state.value.clone(),
                    };
                    continue;
                }
                if state.tag == "Plot" && action.kind == UiActionKind::Moved {
                    if let Some(point) = cell_ui_eui::plot::point_drag_intent(action) {
                        events.push(RuntimeUiEvent {
                            source: node,
                            kind: RuntimeUiEventKind::PlotPointDragged,
                            value: None,
                            sensitive: state.sensitive || action.sensitive,
                            plot_view: None,
                            plot_point: Some(point),
                        });
                    }
                    continue;
                }
                if action.kind == UiActionKind::ViewChanged && state.tag == "Plot" {
                    if let Some(view) = self
                        .built
                        .scene
                        .with_widget_mut_preserving_structure(
                            action.source,
                            cell_ui_eui::plot::take_view_intent,
                        )
                        .flatten()
                    {
                        events.push(RuntimeUiEvent {
                            source: node,
                            kind: RuntimeUiEventKind::PlotViewRequested,
                            value: None,
                            sensitive: false,
                            plot_view: Some(view),
                            plot_point: None,
                        });
                    }
                    continue;
                }
                let kind = match action.kind {
                    UiActionKind::Activated => RuntimeUiEventKind::Activated,
                    UiActionKind::ValueChanged => RuntimeUiEventKind::ValueChanged,
                    UiActionKind::EditConfirmed => RuntimeUiEventKind::EditConfirmed,
                    #[cfg(feature = "color-picker")]
                    UiActionKind::Cleared if state.tag == "ColorPicker" => {
                        RuntimeUiEventKind::ValueChanged
                    }
                    UiActionKind::Submitted => RuntimeUiEventKind::Submitted,
                    _ => continue,
                };
                let value = match (state.tag.as_str(), &action.value) {
                    #[cfg(feature = "color-picker")]
                    ("ColorPicker", value) => color_picker_action_value(value),
                    (_, UiActionValue::Text(value)) => Some(UiValue::Text(value.clone())),
                    (_, UiActionValue::Bool(value)) => Some(UiValue::Bool(*value)),
                    (_, UiActionValue::Number(value)) => Some(UiValue::Number(*value)),
                    (_, UiActionValue::Range { start, end }) => Some(UiValue::Range {
                        start: *start,
                        end: *end,
                    }),
                    _ => None,
                };
                if matches!(
                    kind,
                    RuntimeUiEventKind::ValueChanged
                        | RuntimeUiEventKind::EditConfirmed
                        | RuntimeUiEventKind::Submitted
                ) && let Some(value) = &value
                {
                    state.value = Some(value.clone());
                }
                let sensitive = state.sensitive || action.sensitive;
                events.push(RuntimeUiEvent {
                    source: node,
                    kind,
                    value: if sensitive { None } else { value },
                    sensitive,
                    plot_view: None,
                    plot_point: None,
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
        if !self.deferred_slider_values.is_empty() {
            let active_cap = self.built.scene.active_pointer_capture();
            let ready: Vec<(UiNodeId, UiValue)> = self
                .deferred_slider_values
                .iter()
                .filter(|(nid, _)| self.built.widgets.get(nid).copied() != active_cap)
                .map(|(nid, v)| (*nid, v.clone()))
                .collect();
            for (nid, val) in ready {
                self.deferred_slider_values.remove(&nid);
                let _ = self.set_value_active(nid, val);
            }
        }
        // Business events have their own scoped queue. Never leak actions into the
        // outer author command dispatcher; the platform frame retains only effects.
        frame.actions.clear();
        frame.ui_events.clear();
        Ok(RuntimeUiFrame {
            frame,
            events,
            navigation_consumed: false,
        })
    }
    fn replay_state(&mut self) -> Result<(), LayoutError> {
        let state = self.state.clone();
        self.replaying = true;
        let result = (|| {
            for (node, saved) in &state.nodes {
                let mounted = self
                    .view_for_node(*node)
                    .and_then(|root| self.view_scene(root))
                    .and_then(|scene| scene.with_widget(self.widget_for(*node)?, |_| ()))
                    .is_some();
                if !mounted {
                    continue;
                }
                if let Some(text) = &saved.text {
                    self.set_text(*node, text)?;
                }
                if let Some(value) = &saved.value {
                    self.set_value(*node, value.clone())?;
                }
                self.set_visible(*node, saved.visible)?;
                if matches!(
                    saved.tag.as_str(),
                    "Button"
                        | "TextInput"
                        | "Checkbox"
                        | "Switch"
                        | "Slider"
                        | "InputNumber"
                        | "ColorPicker"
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
        self.source_generation = self
            .source_generation
            .checked_add(1)
            .ok_or_else(|| error("runtime.lease", "source generation exhausted"))?;
        self.retire()?;
        let roots = std::iter::once(self.view_root)
            .chain(self.other_views.keys().copied())
            .collect::<Vec<_>>();
        for root in roots {
            self.with_view(root, |driver| {
                let prepared = driver
                    .built
                    .output
                    .prepare_theme_update(&driver.built.scene, &theme)
                    .map_err(|e| error("runtime.theme", e.to_string()))?;
                driver
                    .built
                    .scene
                    .set_theme(theme)
                    .map_err(|e| error("runtime.theme", e.to_string()))?;
                driver
                    .built
                    .output
                    .apply_theme_update(&mut driver.built.scene, prepared);
                Ok(())
            })?;
        }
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
        if !self.prepared.resource_mounts.is_empty() || !self.other_views.is_empty() {
            return Err(error(
                "runtime.composition",
                "composed UI rebuild requires the Host to reassemble its frozen mount leases",
            ));
        }
        let next = PreparedUiScene::build(
            &self.prepared,
            registry,
            self.font.clone(),
            self.images.clone(),
            self.theme,
            true,
            None,
        )?;
        self.source_generation = self
            .source_generation
            .checked_add(1)
            .ok_or_else(|| error("runtime.lease", "source generation exhausted"))?;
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

mod plot;
mod resource_views;

#[path = "runtime_instance/automation.rs"]
mod automation;
pub use automation::{
    RuntimeUiAutomationAction, RuntimeUiAutomationActionKind, RuntimeUiAutomationNode,
    RuntimeUiAutomationObservation, RuntimeUiAutomationTarget,
};

#[cfg(test)]
#[path = "runtime_instance/library_number_tests.rs"]
mod library_number_tests;
