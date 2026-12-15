//! Bound declaration drops create one Blueprint edit after a direct or menu confirmation.

use super::*;
mod choices;
mod pin_drop;
use crate::blueprint_actions::{BlueprintVariableDrop, BlueprintVariableDropMode};
use blueprint_editor::{
    BlueprintDefinition, GraphId, LocalVariableId, NodeProperty, NodeTemplate, PresentationId,
    VariableId,
};
use cell_semantics::SemanticRef;
pub(super) use choices::VariableChoice;
use eui::{ContextMenu, MenuItem, MenuItemId, UiScene};

#[derive(Default, PartialEq, Eq)]
pub(crate) struct VariableAccessTitles {
    calls: BTreeMap<blueprint_editor::ExportId, String>,
    instances: BTreeMap<VariableId, (String, String)>,
    locals: BTreeMap<LocalVariableId, (String, String)>,
}

impl VariableAccessTitles {
    pub(crate) fn is_empty(&self) -> bool {
        self.calls.is_empty() && self.instances.is_empty() && self.locals.is_empty()
    }
}

pub(crate) fn variable_access_titles(
    definition: &BlueprintDefinition,
    graph: Option<GraphId>,
) -> VariableAccessTitles {
    let locals = graph
        .and_then(|id| definition.graphs.iter().find(|g| g.id == id))
        .map_or(&[][..], |g| g.locals.as_slice());
    // 只标识当前图可见的同名声明。画布和层级复用同一标题，不改变声明身份。
    let local_names: BTreeSet<_> = locals.iter().map(|v| v.name.as_str()).collect();
    let ambiguous: BTreeSet<_> = definition
        .variables
        .iter()
        .map(|v| v.name.as_str())
        .filter(|name| local_names.contains(name))
        .collect();
    let title = |name: &str, scope: &str| {
        let prefix = if ambiguous.contains(name) { scope } else { "" };
        (format!("Get {prefix}{name}"), format!("Set {prefix}{name}"))
    };
    VariableAccessTitles {
        calls: definition
            .interfaces
            .iter()
            .map(|item| (item.id, item.name.clone()))
            .collect(),
        instances: definition
            .variables
            .iter()
            .map(|v| (v.id, title(&v.name, "实例·")))
            .collect(),
        locals: locals
            .iter()
            .map(|v| (v.id, title(&v.name, "局部·")))
            .collect(),
    }
}

/// The bound member can be renamed independently of a node's authored title.
pub(crate) fn variable_access_title<'a>(
    node: &BlueprintNode,
    titles: &'a VariableAccessTitles,
) -> Option<&'a str> {
    if node.title != node.template.title() {
        return None;
    }
    let (get, set) = match node.property {
        NodeProperty::Export(Some(id))
            if matches!(
                node.template,
                NodeTemplate::CallFunction | NodeTemplate::CallTask
            ) =>
        {
            return titles.calls.get(&id).map(String::as_str);
        }
        NodeProperty::Variable(Some(id)) => titles.instances.get(&id)?,
        NodeProperty::Local(Some(id)) => titles.locals.get(&id)?,
        _ => return None,
    };
    match node.template {
        NodeTemplate::GetVariable | NodeTemplate::GetLocal => Some(get),
        NodeTemplate::SetVariable | NodeTemplate::SetLocal => Some(set),
        _ => None,
    }
}

pub(super) struct VariableAccessMenuLease {
    pub(super) geometry: CanvasGeometry,
    source: WidgetId,
    scope: Option<PresentationId>,
    variable: SemanticRef,
    label: String,
    position: Vec2,
    get: MenuItemId,
    set: MenuItemId,
}

impl State {
    pub(super) fn variable_access_titles(&self) -> Option<&Arc<VariableAccessTitles>> {
        self.qualified_inspector_metadata()?;
        self.inspector.variable_access_titles.as_ref()
    }

    pub(super) fn variable_access_title(&self, node: &BlueprintNode) -> Option<&str> {
        variable_access_title(node, self.variable_access_titles()?)
    }

    pub(super) fn variable_access_allowed(&self, context: BlueprintEditContext) -> bool {
        self.author.context == Some(context)
            && !self.author.presentation_suspended
            && !self.read_only
            && !self.busy
            && self.operation_reason(NODE_CREATE).is_none()
    }

    pub(super) fn retire_variable_access(&mut self) {
        self.variable_access_menu = None;
        self.edits.retain(|edit| {
            !matches!(
                edit.kind,
                BlueprintEditKind::CreateVariableAccess { .. }
                    | BlueprintEditKind::CreateInterfaceCall { .. }
            )
        });
    }

    fn queue_variable_access(
        &mut self,
        context: BlueprintEditContext,
        template: NodeTemplate,
        variable: SemanticRef,
        label: &str,
        position: Vec2,
    ) {
        let template = match (variable.kind.as_str(), template) {
            ("blueprint.local", NodeTemplate::GetVariable) => NodeTemplate::GetLocal,
            ("blueprint.local", NodeTemplate::SetVariable) => NodeTemplate::SetLocal,
            _ => template,
        };
        let position = BlueprintPaint::variable_drop_origin(template, label, position);
        self.edits.push(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::CreateVariableAccess {
                template,
                variable,
                position,
            },
        });
    }
}

impl BlueprintViews {
    fn with_member_drop(
        &self,
        geometry: CanvasGeometry,
        point: Vec2,
        scene: &mut UiScene,
        accept: impl FnOnce(&mut View, Vec2) -> bool,
    ) -> bool {
        if !scene.is_window_focused() || scene.hit_test_widget(point) != Some(geometry.widget) {
            return false;
        }
        let Some(position) = geometry.screen_to_document(point) else {
            return false;
        };
        scene
            .with_widget_mut(geometry.widget, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<View>()
                    .is_some_and(|view| {
                        Rc::ptr_eq(&view.state, &self.state)
                            && view.member_drop_geometry_valid(geometry)
                            && accept(view, position)
                    })
            })
            .unwrap_or(false)
    }

    pub fn drop_function(
        &self,
        drop: crate::member_functions::FunctionDrop,
        scene: &mut UiScene,
    ) -> bool {
        self.with_member_drop(drop.geometry, drop.point, scene, |view, position| {
            view.state.borrow_mut().edits.push(BlueprintEditAction {
                context: drop.geometry.context,
                kind: BlueprintEditKind::CreateInterfaceCall {
                    template: drop.template,
                    interface: drop.interface,
                    position,
                },
            });
            true
        })
    }

    /// Accept a normalized variable drop over this view and use its presented transform.
    pub fn drop_variable(&self, drop: BlueprintVariableDrop, scene: &mut UiScene) -> bool {
        if drop.context != drop.geometry.context {
            return false;
        }
        let mode = drop.mode;
        let accepted = self.with_member_drop(drop.geometry, drop.point, scene, |view, position| {
            view.accept_variable_drop(drop, position)
        });
        if accepted
            && mode == BlueprintVariableDropMode::Choose
            && let Some(menu) = &self.state.borrow().variable_access_menu
        {
            scene.request_focus(menu.source);
        }
        accepted
    }

    /// Handle a ContextMenu selection or dismissal with the original canvas lease.
    pub fn handle_variable_drop_action(&self, action: &UiAction, scene: &mut UiScene) -> bool {
        if !matches!(
            action.kind,
            UiActionKind::Dismissed | UiActionKind::SelectionChanged
        ) {
            return false;
        }
        let canvas = self
            .state
            .borrow()
            .variable_access_menu
            .as_ref()
            .filter(|lease| lease.source == action.source)
            .map(|lease| lease.geometry.widget);
        let Some(canvas) = canvas else {
            return false;
        };
        let focused = scene.is_window_focused();
        scene
            .with_widget_mut(canvas, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<View>()
                    .is_some_and(|view| {
                        Rc::ptr_eq(&view.state, &self.state)
                            && view.handle_variable_access_menu(action, focused)
                    })
            })
            .unwrap_or(false)
    }
}

impl View {
    fn member_drop_geometry_valid(&self, geometry: CanvasGeometry) -> bool {
        let admitted = {
            let state = self.state.borrow();
            state.variable_access_allowed(geometry.context)
                && state.viewport.geometry == Some(geometry)
                && state.viewport.requested_zoom.is_none()
        };
        matches!(self.kind, Kind::Canvas)
            && admitted
            && self.capture_gesture_geometry(geometry.context) == Some(geometry)
    }

    fn accept_variable_drop(&mut self, drop: BlueprintVariableDrop, position: Vec2) -> bool {
        if let Some(result) = self.drop_on_pin(&drop) {
            if let Err(reason) = result {
                self.state.borrow_mut().ui_feedback.push(reason.to_owned());
            }
            // Consume a rejected pin drop too. It must never fall through to a blank-canvas creation.
            return true;
        }
        match drop.mode {
            BlueprintVariableDropMode::Choose => self.open_variable_access_menu(drop, position),
            BlueprintVariableDropMode::Get | BlueprintVariableDropMode::Set => {
                let template = if drop.mode == BlueprintVariableDropMode::Get {
                    NodeTemplate::GetVariable
                } else {
                    NodeTemplate::SetVariable
                };
                self.state.borrow_mut().queue_variable_access(
                    drop.context,
                    template,
                    drop.variable,
                    &drop.label,
                    position,
                );
                true
            }
        }
    }

    fn open_variable_access_menu(&mut self, drop: BlueprintVariableDrop, position: Vec2) -> bool {
        let mut menu = ContextMenu::themed();
        menu.apply_theme(&self.theme);
        menu.set_capture_keyboard(true);
        let get = MenuItem::new(format!("Get {}", drop.label)).with_shortcut("Ctrl / ⌘ 拖放");
        let set = MenuItem::new(format!("Set {}", drop.label)).with_shortcut("Alt / ⌥ 拖放");
        let (get_id, set_id) = (get.id, set.id);
        if menu.set_items(vec![get, set]).is_err() || !menu.open_at(drop.point, self.bounds) {
            return false;
        }
        self.variable_access_menu = menu;
        let mut state = self.state.borrow_mut();
        state.variable_access_menu = Some(VariableAccessMenuLease {
            source: self.variable_access_menu.id(),
            geometry: drop.geometry,
            scope: state.org.group_scope,
            variable: drop.variable,
            label: drop.label,
            position,
            get: get_id,
            set: set_id,
        });
        true
    }

    pub(super) fn variable_access_menu_valid(&self) -> bool {
        let geometry = {
            let state = self.state.borrow();
            state.variable_access_menu.as_ref().and_then(|lease| {
                (lease.source == self.variable_access_menu.id()
                    && lease.scope == state.org.group_scope)
                    .then_some(lease.geometry)
            })
        };
        geometry.is_some_and(|geometry| self.member_drop_geometry_valid(geometry))
    }

    pub(super) fn cancel_stale_variable_access_menu(&mut self) {
        if self.variable_access_menu.is_visible() && !self.variable_access_menu_valid() {
            self.close_variable_access_menu();
        }
    }

    pub(super) fn close_variable_access_menu(&mut self) {
        self.variable_access_menu.set_visible(false);
        let mut state = self.state.borrow_mut();
        if state
            .variable_access_menu
            .as_ref()
            .is_some_and(|lease| lease.source == self.variable_access_menu.id())
        {
            state.variable_access_menu = None;
        }
    }

    fn handle_variable_access_menu(&mut self, action: &UiAction, focused: bool) -> bool {
        if action.source != self.variable_access_menu.id() {
            return false;
        }
        if action.kind == UiActionKind::Dismissed {
            self.close_variable_access_menu();
            return true;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::StableId(item)),
            ..
        } = &action.value
        else {
            return false;
        };
        let valid = focused && self.variable_access_menu_valid();
        let mut state = self.state.borrow_mut();
        let Some(lease) = state.variable_access_menu.as_ref() else {
            return false;
        };
        let template = if *item == lease.get {
            NodeTemplate::GetVariable
        } else if *item == lease.set {
            NodeTemplate::SetVariable
        } else {
            return false;
        };
        let lease = state.variable_access_menu.take().unwrap();
        self.variable_access_menu.set_visible(false);
        if valid {
            state.queue_variable_access(
                lease.geometry.context,
                template,
                lease.variable,
                &lease.label,
                lease.position,
            );
        }
        true
    }
}

#[cfg(test)]
mod tests;
