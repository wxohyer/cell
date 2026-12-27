use super::tree::{
    ConversionSnapshot, InitialSnapshot, InitialState, SemanticConversionCache, tree_info,
};
use crate::app::HostUserEvent;
use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, TreeId, TreeUpdate,
};
use accesskit_macos::SubclassingAdapter;
use eui::{SemanticsActionRequest, SemanticsNode};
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

type ActionQueue = Arc<Mutex<Vec<ActionRequest>>>;
type InitialTree = Arc<Mutex<InitialState>>;

fn lock_or_recover<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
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
    enabled: Arc<AtomicBool>,
    requested: Arc<AtomicBool>,
    window: Weak<Window>,
    wake: Arc<HostWake>,
    initial_tree: InitialTree,
}
impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        if !self.enabled.load(Ordering::Acquire) {
            return None;
        }
        self.requested.store(true, Ordering::Release);
        self.wake.request(&self.window);
        let tree = lock_or_recover(&self.initial_tree).tree_for_activation();
        log::debug!(
            target: "cell_host_trace",
            "AX initial tree ready={} nodes={}",
            tree.is_some(),
            tree.as_ref().map_or(0, |tree| tree.nodes.len())
        );
        tree
    }
}

struct Actions {
    enabled: Arc<AtomicBool>,
    queue: ActionQueue,
    window: Weak<Window>,
    wake: Arc<HostWake>,
}
impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        if !self.enabled.load(Ordering::Acquire) {
            return;
        }
        lock_or_recover(&self.queue).push(request);
        self.wake.request(&self.window);
    }
}

pub(super) struct MacAccessibility {
    adapter: SubclassingAdapter,
    enabled: Arc<AtomicBool>,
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
    pub fn new(window: &Arc<Window>, initially_enabled: bool) -> anyhow::Result<Self> {
        let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
            anyhow::bail!("expected an AppKit window handle");
        };
        let enabled = Arc::new(AtomicBool::new(initially_enabled));
        let requested = Arc::new(AtomicBool::new(false));
        let actions = ActionQueue::default();
        let wake = Arc::new(HostWake::default());
        let initial_tree = InitialTree::default();
        let activation = Activation {
            enabled: Arc::clone(&enabled),
            requested: Arc::clone(&requested),
            window: Arc::downgrade(window),
            wake: Arc::clone(&wake),
            initial_tree: Arc::clone(&initial_tree),
        };
        let handler = Actions {
            enabled: Arc::clone(&enabled),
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
            enabled,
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

    /// Dynamically enables or disables native AX publication and action dispatch
    /// without detaching or re-subclassing the underlying `NSView`.
    pub fn set_enabled(&mut self, enabled: bool) {
        let was_enabled = self.enabled.swap(enabled, Ordering::AcqRel);
        if was_enabled == enabled {
            return;
        }
        if !enabled {
            self.requested.store(false, Ordering::Release);
            lock_or_recover(&self.actions).clear();
            self.conversion_cache.clear();
            let title = self.window.title();
            let scale = self.window.scale_factor();
            let mut initial = lock_or_recover(&self.initial_tree);
            initial.snapshot = None;
            if self.active {
                let (nodes, focus) = initial.mapping.convert_optional(None, &title, scale);
                drop(initial);
                let update = TreeUpdate {
                    nodes: nodes.iter().map(|(id, node)| (*id, node.clone())).collect(),
                    tree: Some(tree_info()),
                    tree_id: TreeId::ROOT,
                    focus,
                };
                self.previous = nodes;
                if let Some(events) = self.adapter.update_if_active(|| update) {
                    events.raise();
                }
            } else {
                self.previous.clear();
            }
            self.initialized = true;
            log::debug!(target: "cell_host_trace", "AX dynamically disabled");
        } else {
            self.conversion_cache.clear();
            self.initialized = false;
            if self.active {
                self.requested.store(true, Ordering::Release);
            }
            log::debug!(target: "cell_host_trace", "AX dynamically enabled");
        }
    }

    pub fn needs_frame(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
            && (self.requested.load(Ordering::Acquire) || !lock_or_recover(&self.actions).is_empty())
    }

    pub fn observe_input(&mut self, event: &WindowEvent) {
        if !self.enabled.load(Ordering::Acquire) {
            return;
        }
        if let WindowEvent::Focused(focused) = event
            && let Some(events) = self.adapter.update_view_focus_state(*focused)
        {
            events.raise();
        }
    }

    pub fn take_actions(&mut self) -> Vec<SemanticsActionRequest> {
        let actions = std::mem::take(&mut *lock_or_recover(&self.actions));
        if !self.enabled.load(Ordering::Acquire) || actions.is_empty() {
            return Vec::new();
        }
        let initial = lock_or_recover(&self.initial_tree);
        actions
            .into_iter()
            .filter_map(|request| initial.mapping.action(request))
            .collect()
    }

    pub fn should_publish(&self, changed: bool) -> bool {
        self.enabled.load(Ordering::Acquire)
            && (changed || self.requested.load(Ordering::Acquire) || !self.initialized)
    }

    pub fn publish(&mut self, tree: Option<SemanticsNode>) {
        if !self.enabled.load(Ordering::Acquire) {
            return;
        }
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
            log::debug!(
                target: "cell_host_trace",
                "AX published full={} nodes={}",
                full,
                self.previous.len()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tree::ROOT;
    use super::*;
    use eui::{SemanticsActionKind, SemanticsRole, WidgetId, WidgetSemantics};
    use math::{Rect, Vec2};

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
    fn initial_activation_converts_latest_source_and_reuses_its_native_identity() {
        let id = WidgetId::new_v4();
        let enabled = Arc::new(AtomicBool::new(true));
        let mut activation = Activation {
            enabled: Arc::clone(&enabled),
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

        // When disabled at runtime, activation returns None and does not set requested.
        enabled.store(false, Ordering::Release);
        activation.requested.store(false, Ordering::Release);
        assert!(activation.request_initial_tree().is_none());
        assert!(!activation.requested.load(Ordering::Acquire));

        enabled.store(true, Ordering::Release);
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
}
