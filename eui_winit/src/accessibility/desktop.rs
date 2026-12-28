//! Cross-platform desktop accessibility adapter backed by `accesskit_winit`.
//!
//! Supports macOS (NSAccessibility), Windows (UI Automation), and Linux (AT-SPI)
//! while preserving lazy activation, dynamic `native_accessibility_active()` gating,
//! and incremental tree diff publication.

use super::tree::{
    ConversionSnapshot, InitialSnapshot, InitialState, SemanticConversionCache, tree_info,
};
use crate::app::HostUserEvent;
use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Node, NodeId, TreeId,
    TreeUpdate,
};
use accesskit_winit::Adapter;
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
    event_loop::{ActiveEventLoop, EventLoopProxy},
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
    deactivated: Arc<AtomicBool>,
    window: Weak<Window>,
    wake: Arc<HostWake>,
    initial_tree: InitialTree,
}
impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        if !self.enabled.load(Ordering::Acquire) {
            return None;
        }
        self.deactivated.store(false, Ordering::Release);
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

struct Deactivation {
    deactivated: Arc<AtomicBool>,
    requested: Arc<AtomicBool>,
}
impl DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        self.requested.store(false, Ordering::Release);
        self.deactivated.store(true, Ordering::Release);
        log::debug!(target: "cell_host_trace", "AX deactivated by platform");
    }
}

pub(super) struct DesktopAccessibility {
    adapter: Option<Adapter>,
    enabled: Arc<AtomicBool>,
    requested: Arc<AtomicBool>,
    deactivated: Arc<AtomicBool>,
    actions: ActionQueue,
    wake: Arc<HostWake>,
    active: bool,
    initialized: bool,
    previous: HashMap<NodeId, Node>,
    conversion_cache: SemanticConversionCache,
    initial_tree: InitialTree,
    window: Arc<Window>,
}

impl DesktopAccessibility {
    pub fn new(window: &Arc<Window>, initially_enabled: bool) -> Self {
        Self {
            adapter: None,
            enabled: Arc::new(AtomicBool::new(initially_enabled)),
            requested: Arc::new(AtomicBool::new(false)),
            deactivated: Arc::new(AtomicBool::new(false)),
            actions: ActionQueue::default(),
            wake: Arc::new(HostWake::default()),
            active: false,
            initialized: false,
            previous: HashMap::new(),
            conversion_cache: Default::default(),
            initial_tree: InitialTree::default(),
            window: Arc::clone(window),
        }
    }

    /// Attaches the `accesskit_winit::Adapter` to the hidden window before its
    /// first visibility transition. Idempotent if called more than once.
    pub fn attach(&mut self, event_loop: &ActiveEventLoop) {
        if self.adapter.is_some() {
            return;
        }
        if self.window.is_visible() == Some(true) {
            log::warn!(
                "skipping accesskit_winit attach because window {:?} is already visible",
                self.window.id()
            );
            return;
        }
        let activation = Activation {
            enabled: Arc::clone(&self.enabled),
            requested: Arc::clone(&self.requested),
            deactivated: Arc::clone(&self.deactivated),
            window: Arc::downgrade(&self.window),
            wake: Arc::clone(&self.wake),
            initial_tree: Arc::clone(&self.initial_tree),
        };
        let handler = Actions {
            enabled: Arc::clone(&self.enabled),
            queue: Arc::clone(&self.actions),
            window: Arc::downgrade(&self.window),
            wake: Arc::clone(&self.wake),
        };
        let deactivation = Deactivation {
            deactivated: Arc::clone(&self.deactivated),
            requested: Arc::clone(&self.requested),
        };
        self.adapter = Some(Adapter::with_direct_handlers(
            event_loop,
            &self.window,
            activation,
            handler,
            deactivation,
        ));
    }

    pub fn set_event_loop_proxy(&self, proxy: EventLoopProxy<HostUserEvent>) {
        *lock_or_recover(&self.wake.proxy) = Some(proxy);
    }

    /// Dynamically enables or disables native AX publication and action dispatch
    /// without detaching the underlying platform adapter.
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
                if let Some(adapter) = &mut self.adapter {
                    adapter.update_if_active(|| update);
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
        if let Some(adapter) = &mut self.adapter {
            adapter.process_event(&self.window, event);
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
        if self.deactivated.swap(false, Ordering::AcqRel) {
            self.active = false;
            self.previous.clear();
            self.conversion_cache.clear();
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
        if let Some(adapter) = &mut self.adapter {
            adapter.update_if_active(|| update);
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
        let requested = Arc::new(AtomicBool::new(false));
        let deactivated = Arc::new(AtomicBool::new(false));
        let mut activation = Activation {
            enabled: Arc::clone(&enabled),
            requested: Arc::clone(&requested),
            deactivated: Arc::clone(&deactivated),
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
        requested.store(false, Ordering::Release);
        assert!(activation.request_initial_tree().is_none());
        assert!(!requested.load(Ordering::Acquire));

        enabled.store(true, Ordering::Release);
        let update = activation.request_initial_tree().unwrap();
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, node)| { *id == ROOT && node.label() == Some("Latest classroom") })
        );
        assert!(requested.load(Ordering::Acquire));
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
    fn deactivation_clears_requested_and_marks_deactivated() {
        let requested = Arc::new(AtomicBool::new(true));
        let deactivated = Arc::new(AtomicBool::new(false));
        let mut handler = Deactivation {
            deactivated: Arc::clone(&deactivated),
            requested: Arc::clone(&requested),
        };
        handler.deactivate_accessibility();
        assert!(!requested.load(Ordering::Acquire));
        assert!(deactivated.load(Ordering::Acquire));
    }
}
