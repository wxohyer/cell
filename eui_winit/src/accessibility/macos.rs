use crate::app::HostUserEvent;
use accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role,
    TreeId, TreeInfo, TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use eui::{
    CheckedState, SemanticsAction, SemanticsActionKind, SemanticsActionRequest, SemanticsNode,
    SemanticsRole, WidgetId,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use winit::{
    event::WindowEvent,
    event_loop::EventLoopProxy,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

const ROOT: NodeId = NodeId(0);
type ActionQueue = Arc<Mutex<Vec<ActionRequest>>>;
type InitialTree = Arc<Mutex<InitialState>>;

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

enum InitialSnapshot {
    Source(ConversionSnapshot),
    Converted(TreeUpdate),
}

#[derive(Default)]
struct InitialState {
    snapshot: Option<InitialSnapshot>,
    mapping: NodeMapping,
}

fn tree_info() -> TreeInfo {
    let mut info = TreeInfo::new(ROOT);
    info.toolkit_name = Some("Cell EUI".into());
    info.toolkit_version = Some(env!("CARGO_PKG_VERSION").into());
    info
}

impl InitialState {
    fn tree_for_activation(&mut self) -> Option<TreeUpdate> {
        if let Some(InitialSnapshot::Source(source)) = &self.snapshot {
            let (nodes, focus) =
                self.mapping
                    .convert_optional(source.tree.as_ref(), &source.title, source.scale);
            self.snapshot = Some(InitialSnapshot::Converted(TreeUpdate {
                nodes: nodes.into_iter().collect(),
                tree: Some(tree_info()),
                tree_id: TreeId::ROOT,
                focus,
            }));
        }
        match &self.snapshot {
            Some(InitialSnapshot::Converted(tree)) => Some(tree.clone()),
            _ => None,
        }
    }
}

/// Exactly the inputs of NodeMapping::convert_optional. No paint/lease revision
/// stands in for a complete source tree; one previous snapshot is retained.
struct ConversionSnapshot {
    tree: Option<SemanticsNode>,
    title: String,
    scale: f64,
}

#[derive(Default)]
struct SemanticConversionCache {
    previous: Option<ConversionSnapshot>,
}

impl SemanticConversionCache {
    fn convert_if_needed(
        &mut self,
        mapping: &mut NodeMapping,
        tree: Option<&SemanticsNode>,
        title: &str,
        scale: f64,
        force: bool,
    ) -> Option<(HashMap<NodeId, Node>, NodeId)> {
        let identical = self.previous.as_ref().is_some_and(|previous| {
            previous.tree.as_ref() == tree
                && previous.title == title
                && previous.scale == scale
                && scale.is_finite()
                && scale > 0.0
        });
        if identical && !force {
            return None;
        }
        let converted = mapping.convert_optional(tree, title, scale);
        self.previous = Some(ConversionSnapshot {
            tree: tree.cloned(),
            title: title.to_owned(),
            scale,
        });
        Some(converted)
    }
}
#[derive(Default)]
struct HostWake {
    proxy: Mutex<Option<EventLoopProxy<HostUserEvent>>>,
}
impl HostWake {
    fn request(&self, window: &Weak<Window>) {
        if let Some(window) = window.upgrade() {
            if let Some(proxy) = lock_or_recover(&self.proxy).as_ref() {
                let _ = proxy.send_event(HostUserEvent::Accessibility(window.id()));
            } else {
                window.request_redraw();
            }
        }
    }
}
struct Activation {
    requested: Arc<AtomicBool>,
    window: Weak<Window>,
    wake: Arc<HostWake>,
    initial_tree: InitialTree,
}
impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.requested.store(true, Ordering::Release);
        self.wake.request(&self.window);
        let tree = lock_or_recover(&self.initial_tree).tree_for_activation();
        log::debug!(target: "cell_host_trace", "AX initial tree ready={} nodes={}", tree.is_some(), tree.as_ref().map_or(0, |tree| tree.nodes.len()));
        tree
    }
}
struct Actions {
    queue: ActionQueue,
    window: Weak<Window>,
    wake: Arc<HostWake>,
}
impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        lock_or_recover(&self.queue).push(request);
        self.wake.request(&self.window);
    }
}

pub(super) struct MacAccessibility {
    adapter: SubclassingAdapter,
    requested: Arc<AtomicBool>,
    actions: ActionQueue,
    wake: Arc<HostWake>,
    active: bool,
    initialized: bool,
    previous: HashMap<NodeId, Node>,
    conversion_cache: SemanticConversionCache,
    initial_tree: InitialTree,
    // The raw NSView passed to AccessKit belongs to this retained window.
    window: Arc<Window>,
}
impl MacAccessibility {
    pub fn new(window: &Arc<Window>) -> anyhow::Result<Self> {
        let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
            anyhow::bail!("expected an AppKit window handle");
        };
        let requested = Arc::new(AtomicBool::new(false));
        let actions = ActionQueue::default();
        let wake = Arc::new(HostWake::default());
        let initial_tree = InitialTree::default();
        let activation = Activation {
            requested: Arc::clone(&requested),
            window: Arc::downgrade(window),
            wake: Arc::clone(&wake),
            initial_tree: Arc::clone(&initial_tree),
        };
        let handler = Actions {
            queue: Arc::clone(&actions),
            window: Arc::downgrade(window),
            wake: Arc::clone(&wake),
        };
        // SAFETY: winit supplies a valid NSView on the main thread. It is still
        // hidden, and this adapter retains its owning Window for its lifetime.
        let adapter =
            unsafe { SubclassingAdapter::new(handle.ns_view.as_ptr(), activation, handler) };
        Ok(Self {
            adapter,
            requested,
            actions,
            wake,
            active: false,
            initialized: false,
            previous: HashMap::new(),
            conversion_cache: Default::default(),
            initial_tree,
            window: Arc::clone(window),
        })
    }
    pub fn set_event_loop_proxy(&self, proxy: EventLoopProxy<HostUserEvent>) {
        *lock_or_recover(&self.wake.proxy) = Some(proxy);
    }
    pub fn needs_frame(&self) -> bool {
        self.requested.load(Ordering::Acquire) || !lock_or_recover(&self.actions).is_empty()
    }
    pub fn observe_input(&mut self, event: &WindowEvent) {
        if let WindowEvent::Focused(focused) = event
            && let Some(events) = self.adapter.update_view_focus_state(*focused)
        {
            events.raise();
        }
    }
    pub fn take_actions(&mut self) -> Vec<SemanticsActionRequest> {
        let actions = std::mem::take(&mut *lock_or_recover(&self.actions));
        if actions.is_empty() {
            return Vec::new();
        }
        let initial = lock_or_recover(&self.initial_tree);
        actions
            .into_iter()
            .filter_map(|request| initial.mapping.action(request))
            .collect()
    }
    pub fn should_publish(&self, changed: bool) -> bool {
        changed || self.requested.load(Ordering::Acquire) || !self.initialized
    }
    pub fn publish(&mut self, tree: Option<SemanticsNode>) {
        let full = self.requested.swap(false, Ordering::AcqRel);
        self.active |= full;
        let title = self.window.title();
        let scale = self.window.scale_factor();
        let mut initial = lock_or_recover(&self.initial_tree);
        if !self.active {
            // Keep the latest coherent semantics for the synchronous native
            // activation callback without converting and cloning a native tree
            // on every frame while accessibility is idle.
            initial.snapshot = Some(InitialSnapshot::Source(ConversionSnapshot {
                tree,
                title,
                scale,
            }));
            self.initialized = true;
            return;
        }
        let Some((nodes, focus)) = self.conversion_cache.convert_if_needed(
            &mut initial.mapping,
            tree.as_ref(),
            &title,
            scale,
            full || !self.initialized || self.previous.is_empty(),
        ) else {
            return;
        };
        let info = tree_info();
        initial.snapshot = Some(InitialSnapshot::Converted(TreeUpdate {
            nodes: nodes.iter().map(|(id, node)| (*id, node.clone())).collect(),
            tree: Some(info.clone()),
            tree_id: TreeId::ROOT,
            focus,
        }));
        self.initialized = true;
        drop(initial);
        let nodes_changed = nodes
            .iter()
            .filter(|(id, node)| full || self.previous.get(id) != Some(node))
            .map(|(id, node)| (*id, node.clone()))
            .collect();
        self.previous = nodes;
        let update = TreeUpdate {
            nodes: nodes_changed,
            tree: Some(info),
            tree_id: TreeId::ROOT,
            focus,
        };
        if let Some(events) = self.adapter.update_if_active(|| update) {
            events.raise();
            log::debug!(target: "cell_host_trace", "AX published full={} nodes={}", full, self.previous.len());
        }
    }
}

#[derive(Default)]
struct NodeMapping {
    ids: HashMap<WidgetId, NodeId>,
    reverse: HashMap<NodeId, WidgetId>,
    text_offsets: HashMap<WidgetId, Vec<usize>>,
    text_runs: HashMap<NodeId, WidgetId>,
    next: u64,
}
impl NodeMapping {
    fn id(&mut self, widget: WidgetId) -> NodeId {
        *self.ids.entry(widget).or_insert_with(|| {
            self.next = self
                .next
                .checked_add(1)
                .expect("AX node identity space exhausted");
            let id = NodeId(self.next);
            self.reverse.insert(id, widget);
            id
        })
    }
    #[cfg(test)]
    fn convert(
        &mut self,
        tree: &SemanticsNode,
        title: &str,
        scale: f64,
    ) -> (HashMap<NodeId, Node>, NodeId) {
        self.convert_optional(Some(tree), title, scale)
    }
    fn convert_optional(
        &mut self,
        tree: Option<&SemanticsNode>,
        title: &str,
        scale: f64,
    ) -> (HashMap<NodeId, Node>, NodeId) {
        self.text_offsets.clear();
        self.text_runs.clear();
        let mut nodes = HashMap::new();
        let mut focus = ROOT;
        let children = tree
            .map(|tree| self.node(tree, &mut nodes, &mut focus))
            .into_iter()
            .collect::<Vec<_>>();
        let mut root = Node::new(Role::Window);
        root.set_label(title);
        root.set_transform(accesskit::Affine::scale(scale));
        root.set_children(children);
        nodes.insert(ROOT, root);
        // Keep all nodes in the complete semantic tree, including scrollable offscreen nodes.
        // Removed widgets must release their mappings and reject late native actions. Platform
        // IDs remain monotonic so a stale action can never address a different new widget.
        self.ids.retain(|_, id| nodes.contains_key(id));
        self.reverse.retain(|id, _| nodes.contains_key(id));
        // A large temporary document should not permanently retain its peak hash table capacity.
        if self.ids.capacity() > 256 && self.ids.len() < self.ids.capacity() / 4 {
            self.ids.shrink_to(self.ids.len().saturating_mul(2));
        }
        if self.reverse.capacity() > 256 && self.reverse.len() < self.reverse.capacity() / 4 {
            self.reverse.shrink_to(self.reverse.len().saturating_mul(2));
        }
        (nodes, focus)
    }
    fn node(
        &mut self,
        source: &SemanticsNode,
        nodes: &mut HashMap<NodeId, Node>,
        focus: &mut NodeId,
    ) -> NodeId {
        let id = self.id(source.id);
        let mut node = Node::new(
            if source.semantics.sensitive && source.semantics.role == SemanticsRole::TextInput {
                Role::PasswordInput
            } else {
                role(source.semantics.role)
            },
        );
        if let Some(label) = &source.semantics.label {
            node.set_label(label.clone());
        }
        if let Some(description) = &source.semantics.description {
            node.set_description(description.clone());
        }
        if !source.semantics.sensitive
            && let Some(value) = &source.semantics.value
        {
            node.set_value(value.clone());
        }
        if !source.enabled {
            node.set_disabled();
        }
        if source.clips_children {
            node.set_clips_children();
        }
        if source.semantics.read_only {
            node.set_read_only();
        }
        if source.semantics.required {
            node.set_required();
        }
        if let Some(value) = source.semantics.expanded {
            node.set_expanded(value);
        }
        if let Some(value) = source.semantics.selected {
            node.set_selected(value);
        }
        if let Some(value) = source.semantics.checked {
            node.set_toggled(match value {
                CheckedState::False => accesskit::Toggled::False,
                CheckedState::True => accesskit::Toggled::True,
                CheckedState::Mixed => accesskit::Toggled::Mixed,
            });
        }
        node.set_bounds(bounds(source.bounds));
        for action in &source.semantics.actions {
            if source.semantics.sensitive && *action == SemanticsActionKind::SetTextSelection {
                continue;
            }
            if source.enabled
                && let Some(action) = platform_action(*action)
            {
                node.add_action(action);
            }
        }
        let mut children = source
            .children
            .iter()
            .map(|child| self.node(child, nodes, focus))
            .collect::<Vec<_>>();
        if source.semantics.role == SemanticsRole::TextInput
            && !source.semantics.sensitive
            && let Some(text) = &source.semantics.value
        {
            let run_id = self.id(eui::virtual_semantics_id(source.id, "eui:text-run"));
            let mut run = Node::new(Role::TextRun);
            run.set_value(text.clone());
            run.set_bounds(bounds(source.bounds));
            run.set_character_lengths(
                text.chars()
                    .map(|ch| ch.len_utf8() as u8)
                    .collect::<Vec<_>>(),
            );
            run.set_text_direction(accesskit::TextDirection::LeftToRight);
            let offsets = text
                .char_indices()
                .map(|(index, _)| index)
                .chain(std::iter::once(text.len()))
                .collect::<Vec<_>>();
            if let Some((anchor, caret)) = source.semantics.text_selection {
                let position = |offset| accesskit::TextPosition {
                    node: run_id,
                    character_index: offsets.partition_point(|index| *index < offset),
                };
                node.set_text_selection(accesskit::TextSelection {
                    anchor: position(anchor),
                    focus: position(caret),
                });
            }
            self.text_offsets.insert(source.id, offsets);
            self.text_runs.insert(run_id, source.id);
            nodes.insert(run_id, run);
            children.push(run_id);
        }
        node.set_children(children);
        if source.focused {
            *focus = id;
        }
        nodes.insert(id, node);
        id
    }
    fn action(&self, request: ActionRequest) -> Option<SemanticsActionRequest> {
        if request.target_tree != TreeId::ROOT {
            return None;
        }
        let target = *self.reverse.get(&request.target_node)?;
        let action = match request.action {
            Action::Focus => SemanticsAction::Focus,
            Action::Click => SemanticsAction::Activate,
            Action::Expand => SemanticsAction::Expand,
            Action::Collapse => SemanticsAction::Collapse,
            Action::ScrollIntoView => SemanticsAction::ScrollIntoView,
            Action::ShowContextMenu => SemanticsAction::ShowContextMenu,
            Action::SetValue => match request.data? {
                ActionData::Value(value) => SemanticsAction::SetValue(value.into()),
                _ => return None,
            },
            Action::SetTextSelection => match request.data? {
                ActionData::SetTextSelection(selection) => {
                    if self.text_runs.get(&selection.anchor.node) != Some(&target)
                        || self.text_runs.get(&selection.focus.node) != Some(&target)
                    {
                        return None;
                    }
                    let offsets = self.text_offsets.get(&target)?;
                    SemanticsAction::SetTextSelection {
                        anchor: *offsets.get(selection.anchor.character_index)?,
                        focus: *offsets.get(selection.focus.character_index)?,
                    }
                }
                _ => return None,
            },
            _ => return None,
        };
        Some(SemanticsActionRequest { target, action })
    }
}
fn bounds(rect: math::Rect) -> accesskit::Rect {
    accesskit::Rect {
        x0: f64::from(rect.min.x),
        y0: f64::from(rect.min.y),
        x1: f64::from(rect.max.x),
        y1: f64::from(rect.max.y),
    }
}
fn platform_action(action: SemanticsActionKind) -> Option<Action> {
    Some(match action {
        SemanticsActionKind::Focus => Action::Focus,
        SemanticsActionKind::Activate => Action::Click,
        SemanticsActionKind::SetValue => Action::SetValue,
        SemanticsActionKind::SetTextSelection => Action::SetTextSelection,
        SemanticsActionKind::Expand => Action::Expand,
        SemanticsActionKind::Collapse => Action::Collapse,
        SemanticsActionKind::ScrollIntoView => Action::ScrollIntoView,
        SemanticsActionKind::ShowContextMenu => Action::ShowContextMenu,
        SemanticsActionKind::Dismiss => return None,
    })
}
fn role(role: SemanticsRole) -> Role {
    match role {
        SemanticsRole::Generic => Role::GenericContainer,
        SemanticsRole::Group => Role::Group,
        SemanticsRole::Button => Role::Button,
        SemanticsRole::CheckBox => Role::CheckBox,
        SemanticsRole::RadioButton => Role::RadioButton,
        SemanticsRole::Switch => Role::Switch,
        SemanticsRole::Slider => Role::Slider,
        SemanticsRole::SpinButton => Role::SpinButton,
        SemanticsRole::Text => Role::Label,
        SemanticsRole::TextInput => Role::TextInput,
        SemanticsRole::ComboBox => Role::ComboBox,
        SemanticsRole::List => Role::List,
        SemanticsRole::ListItem => Role::ListItem,
        SemanticsRole::Tree => Role::Tree,
        SemanticsRole::TreeItem => Role::TreeItem,
        SemanticsRole::TabList => Role::TabList,
        SemanticsRole::Tab => Role::Tab,
        SemanticsRole::Menu => Role::Menu,
        SemanticsRole::MenuItem => Role::MenuItem,
        SemanticsRole::Dialog => Role::Dialog,
        SemanticsRole::Alert => Role::Alert,
        SemanticsRole::ProgressIndicator => Role::ProgressIndicator,
        SemanticsRole::Separator => Role::Splitter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Widget, WidgetSemantics};
    use math::{Rect, Vec2};

    #[test]
    fn complete_semantics_snapshot_reuses_conversion_only_for_identical_inputs() {
        let mut cache = SemanticConversionCache::default();
        let mut mapping = NodeMapping::default();
        let original = source(WidgetId::new_v4());
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
                .is_some()
        );
        let equal_snapshot = original.clone();
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&equal_snapshot), "Lesson", 2.0, false)
                .is_none()
        );
        // Activation/full requests must not be swallowed by equality reuse.
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&equal_snapshot), "Lesson", 2.0, true)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&equal_snapshot), "Lesson", 2.0, false)
                .is_none()
        );
    }

    #[test]
    fn every_semantic_field_and_child_identity_order_invalidates_conversion() {
        let mut original = source(WidgetId::new_v4());
        original.children = vec![source(WidgetId::new_v4()), source(WidgetId::new_v4())];
        let mutations: &[(&str, fn(&mut SemanticsNode))] = &[
            ("id", |tree| tree.id = WidgetId::new_v4()),
            ("owner", |tree| tree.owner = WidgetId::new_v4()),
            ("clip", |tree| tree.clips_children = !tree.clips_children),
            ("bounds", |tree| tree.bounds.max.x += 1.0),
            ("enabled", |tree| tree.enabled = !tree.enabled),
            ("focused", |tree| tree.focused = !tree.focused),
            ("role", |tree| tree.semantics.role = SemanticsRole::Button),
            ("label", |tree| {
                tree.semantics.label = Some("Changed label".into())
            }),
            ("description", |tree| {
                tree.semantics.description = Some("Changed description".into())
            }),
            ("value", |tree| {
                tree.semantics.value = Some("Changed value".into())
            }),
            ("checked", |tree| {
                tree.semantics.checked = Some(CheckedState::Mixed)
            }),
            ("selected", |tree| tree.semantics.selected = Some(true)),
            ("expanded", |tree| tree.semantics.expanded = Some(true)),
            ("sensitive", |tree| {
                tree.semantics.sensitive = !tree.semantics.sensitive
            }),
            ("read_only", |tree| {
                tree.semantics.read_only = !tree.semantics.read_only
            }),
            ("required", |tree| {
                tree.semantics.required = !tree.semantics.required
            }),
            ("actions", |tree| tree.semantics.actions.clear()),
            ("text_selection", |tree| {
                tree.semantics.text_selection = Some((0, 1))
            }),
            ("child_value", |tree| {
                tree.children[0].semantics.value = Some("Child changed".into())
            }),
            ("child_order", |tree| tree.children.swap(0, 1)),
            ("child_removed", |tree| {
                tree.children.pop();
            }),
            ("child_added", |tree| {
                tree.children.push(source(WidgetId::new_v4()))
            }),
        ];
        for (name, mutate) in mutations {
            let mut cache = SemanticConversionCache::default();
            let mut mapping = NodeMapping::default();
            cache
                .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
                .unwrap();
            let mut changed = original.clone();
            mutate(&mut changed);
            assert!(
                cache
                    .convert_if_needed(&mut mapping, Some(&changed), "Lesson", 2.0, false)
                    .is_some(),
                "missed {name}"
            );
        }
    }

    #[test]
    fn title_scale_none_and_empty_tree_have_distinct_complete_keys() {
        let mut cache = SemanticConversionCache::default();
        let mut mapping = NodeMapping::default();
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
                .is_none()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 2.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 1.0, false)
                .is_some()
        );
        let mut empty_group = source(WidgetId::new_v4());
        empty_group.focused = false;
        empty_group.semantics = WidgetSemantics::with_role(SemanticsRole::Group);
        assert!(empty_group.children.is_empty());
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&empty_group), "Renamed", 1.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&empty_group), "Renamed", 1.0, false)
                .is_none()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 1.0, false)
                .is_some()
        );
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Renamed", 1.0, true)
                .is_some()
        );
    }

    #[test]
    fn reused_snapshot_preserves_mapping_but_none_transition_retires_late_actions() {
        let mut cache = SemanticConversionCache::default();
        let mut mapping = NodeMapping::default();
        let original = source(WidgetId::new_v4());
        cache
            .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
            .unwrap();
        let old = mapping.ids[&original.id];
        assert!(
            cache
                .convert_if_needed(&mut mapping, Some(&original), "Lesson", 2.0, false)
                .is_none()
        );
        let focus_request = |target| ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: None,
        };
        assert!(mapping.action(focus_request(old)).is_some());
        let (nodes, focus) = cache
            .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
            .unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(focus, ROOT);
        assert!(mapping.action(focus_request(old)).is_none());
        assert!(
            cache
                .convert_if_needed(&mut mapping, None, "Lesson", 2.0, false)
                .is_none()
        );
        assert!(mapping.action(focus_request(old)).is_none());
        let replacement = source(WidgetId::new_v4());
        cache
            .convert_if_needed(&mut mapping, Some(&replacement), "Lesson", 2.0, false)
            .unwrap();
        assert_ne!(mapping.ids[&replacement.id], old);
        assert!(mapping.action(focus_request(old)).is_none());
    }
    #[test]
    fn initial_activation_converts_latest_source_and_reuses_its_native_identity() {
        let id = WidgetId::new_v4();
        let mut activation = Activation {
            requested: Arc::new(AtomicBool::new(false)),
            window: Weak::new(),
            wake: Arc::new(HostWake::default()),
            initial_tree: InitialTree::default(),
        };
        assert!(activation.request_initial_tree().is_none());
        {
            let mut initial = activation.initial_tree.lock().unwrap();
            initial.snapshot = Some(InitialSnapshot::Source(ConversionSnapshot {
                tree: Some(source(id)),
                title: "Latest classroom".into(),
                scale: 2.0,
            }));
            assert!(initial.mapping.ids.is_empty());
        }

        let update = activation.request_initial_tree().unwrap();
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, node)| { *id == ROOT && node.label() == Some("Latest classroom") })
        );
        assert!(activation.requested.load(Ordering::Acquire));
        let mut initial = activation.initial_tree.lock().unwrap();
        let native_id = initial.mapping.ids[&id];
        assert!(update.nodes.iter().any(|(id, _)| *id == native_id));
        let (next_frame, _) =
            initial
                .mapping
                .convert_optional(Some(&source(id)), "Latest classroom", 2.);
        assert!(next_frame.contains_key(&native_id));
    }
    #[test]
    fn removed_nodes_release_mapping_and_reject_stale_actions_without_reusing_ids() {
        let root_id = WidgetId::new_v4();
        let mut root = source(root_id);
        root.semantics = WidgetSemantics::with_role(SemanticsRole::Group);
        let mut mapping = NodeMapping::default();
        let mut removed_ids = Vec::new();
        let mut stable_root = None;
        for _ in 0..128 {
            let child = source(WidgetId::new_v4());
            root.children = vec![child];
            let (nodes, _) = mapping.convert(&root, "Mapping lifetime", 1.0);
            let current_root = mapping.ids[&root_id];
            assert_eq!(*stable_root.get_or_insert(current_root), current_root);
            // One root, one input and its virtual TextRun; the window has a fixed ID.
            assert_eq!(mapping.ids.len(), nodes.len() - 1);
            assert_eq!(mapping.reverse.len(), nodes.len() - 1);
            for &old in &removed_ids {
                assert!(
                    mapping
                        .action(ActionRequest {
                            action: Action::Focus,
                            target_tree: TreeId::ROOT,
                            target_node: old,
                            data: None,
                        })
                        .is_none()
                );
            }
            let id = mapping.ids[&root.children[0].id];
            assert!(!removed_ids.contains(&id));
            removed_ids.push(id);
        }
        root.children = (0..1024).map(|_| source(WidgetId::new_v4())).collect();
        mapping.convert(&root, "Temporary large document", 1.0);
        assert!(mapping.ids.capacity() > 1024);
        root.children.clear();
        let (nodes, _) = mapping.convert(&root, "Mapping lifetime", 1.0);
        assert_eq!(nodes.len(), 2);
        assert_eq!(mapping.ids.len(), 1);
        assert_eq!(mapping.reverse.len(), 1);
        assert!(mapping.ids.capacity() <= 256);
        assert!(mapping.reverse.capacity() <= 256);
        assert!(mapping.text_runs.is_empty());
        assert!(mapping.text_offsets.is_empty());
    }
    #[test]
    fn sensitive_input_uses_native_secure_role_without_value_selection_or_text_runs() {
        let id = WidgetId::new_v4();
        let mut input = source(id);
        input.semantics.sensitive = true;
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&input, "Secure", 2.0);
        let node = &nodes[&focus];
        assert_eq!(node.role(), Role::PasswordInput);
        assert!(node.value().is_none());
        assert!(node.text_selection().is_none());
        assert!(node.children().is_empty());
        assert!(mapping.text_runs.is_empty());
        assert!(mapping.text_offsets.is_empty());
        assert!(!node.supports_action(Action::SetTextSelection));
        assert!(node.supports_action(Action::SetValue));
    }
    #[test]
    fn virtual_button_keeps_bounds_owner_identity_and_retina_transform() {
        let owner = WidgetId::new_v4();
        let child = eui::virtual_semantics_id(owner, "card");
        let mut root = source(owner);
        root.semantics = WidgetSemantics::with_role(SemanticsRole::Group);
        root.focused = false;
        root.clips_children = true;
        root.children = vec![SemanticsNode {
            id: child,
            owner,
            bounds: Rect::from_min_max(Vec2::new(12., 76.), Vec2::new(128., 116.)),
            enabled: true,
            focused: true,
            clips_children: false,
            semantics: WidgetSemantics {
                role: SemanticsRole::Button,
                label: Some("Palette card".into()),
                actions: vec![
                    SemanticsActionKind::Activate,
                    SemanticsActionKind::ShowContextMenu,
                ],
                ..Default::default()
            },
            children: vec![],
        }];
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&root, "Probe", 2.0);
        assert_eq!(
            nodes[&ROOT].transform(),
            Some(&accesskit::Affine::scale(2.0))
        );
        assert_eq!(
            nodes[&focus].bounds(),
            Some(accesskit::Rect::new(12., 76., 128., 116.))
        );
        assert!(nodes[&mapping.id(owner)].clips_children());
        let request = mapping
            .action(ActionRequest {
                action: Action::ShowContextMenu,
                target_tree: TreeId::ROOT,
                target_node: focus,
                data: None,
            })
            .unwrap();
        assert_eq!(request.target, child);
        assert_eq!(request.action, SemanticsAction::ShowContextMenu);
    }
    fn source(id: WidgetId) -> SemanticsNode {
        SemanticsNode {
            id,
            owner: id,
            enabled: true,
            focused: true,
            clips_children: false,
            bounds: Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(110.0, 60.0)),
            semantics: WidgetSemantics {
                role: SemanticsRole::TextInput,
                value: Some("a中文".into()),
                text_selection: Some((1, 7)),
                actions: vec![
                    SemanticsActionKind::Focus,
                    SemanticsActionKind::SetValue,
                    SemanticsActionKind::SetTextSelection,
                ],
                ..Default::default()
            },
            children: vec![],
        }
    }
    #[test]
    fn converts_logical_bounds_retina_transform_focus_and_utf8_selection() {
        let id = eui::TextInput::new().id();
        let mut mapping = NodeMapping::default();
        let (nodes, focus) = mapping.convert(&source(id), "Test", 2.0);
        assert_eq!(focus, mapping.id(id));
        assert_eq!(
            nodes[&ROOT].transform(),
            Some(&accesskit::Affine::scale(2.0))
        );
        assert_eq!(
            nodes[&focus].bounds(),
            Some(accesskit::Rect::new(10.0, 20.0, 110.0, 60.0))
        );
        let selection = *nodes[&focus].text_selection().unwrap();
        assert_eq!(selection.anchor.character_index, 1);
        assert_eq!(selection.focus.character_index, 3);
        let request = mapping
            .action(ActionRequest {
                action: Action::SetTextSelection,
                target_tree: TreeId::ROOT,
                target_node: focus,
                data: Some(ActionData::SetTextSelection(selection)),
            })
            .unwrap();
        assert_eq!(
            request.action,
            SemanticsAction::SetTextSelection {
                anchor: 1,
                focus: 7
            }
        );
        let (same, same_focus) = mapping.convert(&source(id), "Test", 2.0);
        assert_eq!(same_focus, focus);
        assert_eq!(same, nodes);
    }
    #[test]
    fn foreign_text_runs_and_unknown_targets_cannot_redirect_selection() {
        let id = eui::TextInput::new().id();
        let mut mapping = NodeMapping::default();
        let (_, target) = mapping.convert(&source(id), "Test", 1.0);
        let request = ActionRequest {
            action: Action::SetTextSelection,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: Some(ActionData::SetTextSelection(accesskit::TextSelection {
                anchor: accesskit::TextPosition {
                    node: ROOT,
                    character_index: 0,
                },
                focus: accesskit::TextPosition {
                    node: ROOT,
                    character_index: 0,
                },
            })),
        };
        assert!(mapping.action(request).is_none());
        assert!(
            mapping
                .action(ActionRequest {
                    action: Action::Click,
                    target_tree: TreeId::ROOT,
                    target_node: NodeId(99999),
                    data: None
                })
                .is_none()
        );
    }
    #[test]
    fn empty_embedded_surface_retires_real_actions_without_reusing_native_ids() {
        let original = source(WidgetId::new_v4());
        let mut mapping = NodeMapping::default();
        mapping.convert_optional(Some(&original), "Running project", 2.0);
        let old = mapping.id(original.id);
        let (empty, focus) = mapping.convert_optional(None, "Stopped", 2.0);
        assert_eq!(empty.len(), 1);
        assert_eq!(focus, ROOT);
        assert!(
            mapping
                .action(ActionRequest {
                    action: Action::Click,
                    target_tree: TreeId::ROOT,
                    target_node: old,
                    data: None
                })
                .is_none()
        );
        let replacement = source(WidgetId::new_v4());
        mapping.convert_optional(Some(&replacement), "Next project", 2.0);
        assert_ne!(mapping.id(replacement.id), old);
    }
}
