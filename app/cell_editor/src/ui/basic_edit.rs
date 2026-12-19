//! Focus-bound basic author operations. Domain writes always use the existing project ports.
use super::*;
use crate::hierarchy_views::{HierarchyContext, HierarchyKind};
use blueprint_editor_frontend::organization_view::visible_node_ids;
use eui::{
    ClipboardClient, ClipboardCompletion, ClipboardOperation, ClipboardRequest, ClipboardRequestId,
    ClipboardSnapshot, ClipboardStatus, ClipboardTarget,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const CLIPBOARD_PREFIX: &str = "cell.editor-fragment.v1\n";
const FRAGMENT_SCHEMA_ID: &str = "cell.editor_fragment";
const MAX_CLIPBOARD_BYTES: usize = 16 * 1024 * 1024;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "blueprint_property_projection_p6_tests.rs"]
mod property_projection_p6_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "blueprint_copy_tests.rs"]
mod blueprint_copy_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AuthorTarget {
    kind: HierarchyKind,
    context: HierarchyContext,
    keys: Vec<String>,
    primary: Option<String>,
    widget: WidgetId,
    focus_generation: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FragmentEnvelope {
    schema_id: String,
    version: u32,
    kind: String,
    project: db::ProjectId,
    asset: db::AssetId,
    payload: String,
}

struct Offer {
    target: AuthorTarget,
    lease: ClipboardTarget,
    snapshot: ClipboardSnapshot,
}

enum PasteDestination {
    HierarchyParent(String),
    BlueprintPoint(Vec2),
}

struct QueuedEdit {
    paste_destination: Option<PasteDestination>,
    target: AuthorTarget,
    command: Option<CellEditorCommand>,
    delivered_text: Option<String>,
    /// Native menus suspend window activation without changing their author target.
    /// Only the immediately following activation generation may restore this lease.
    restore_activation_generation: Option<u64>,
}

#[derive(Default)]
pub(super) struct BasicEditState {
    client: ClipboardClient,
    // Native menu accelerators arrive between input batches, without their own sample.
    menu_pointer: Option<Vec2>,
    generation: u64,
    offer: Option<Offer>,
    commands: Vec<QueuedEdit>,
    pending: HashMap<ClipboardRequestId, (AuthorTarget, Option<PasteDestination>)>,
    requests: Vec<ClipboardRequest>,
    completions: Vec<ClipboardCompletion>,
    reports: Vec<eui::ClipboardReport>,
}

impl BasicEditState {
    pub(super) fn retire_view_offers(&mut self) {
        self.menu_pointer = None;
        self.offer = None;
        self.generation = self.generation.wrapping_add(1);
        self.pending.clear();
        self.requests.clear();
        self.commands.clear();
    }
    pub(super) fn needs_frame(&self) -> bool {
        !self.commands.is_empty()
            || !self.requests.is_empty()
            || !self.completions.is_empty()
            || !self.reports.is_empty()
    }
    pub(super) fn merge_frame(&mut self, frame: &mut UiFrame) {
        frame.clipboard_requests.append(&mut self.requests);
        frame.clipboard_reports.append(&mut self.reports);
    }
    pub(super) fn accepts(&self, completion: &ClipboardCompletion) -> bool {
        completion.session == self.client.session()
    }
    pub(super) fn complete(&mut self, completion: ClipboardCompletion) {
        self.completions.push(completion);
    }
}

pub(super) fn is_basic(command: CellEditorCommand) -> bool {
    matches!(
        command,
        CellEditorCommand::Copy
            | CellEditorCommand::Cut
            | CellEditorCommand::Paste
            | CellEditorCommand::Delete
            | CellEditorCommand::Duplicate
            | CellEditorCommand::Rename
            | CellEditorCommand::SelectAll
    )
}

fn kind_name(kind: HierarchyKind) -> &'static str {
    match kind {
        HierarchyKind::Blueprint => "blueprint",
        HierarchyKind::Ui => "ui",
        HierarchyKind::Scene => "scene",
    }
}
fn editor_kind(kind: HierarchyKind) -> crate::editor_registry::EditorKind {
    match kind {
        HierarchyKind::Blueprint => crate::editor_registry::EditorKind::Blueprint,
        HierarchyKind::Ui => crate::editor_registry::EditorKind::Ui,
        HierarchyKind::Scene => crate::editor_registry::EditorKind::Scene,
    }
}

impl CellEditor {
    fn current_or_offered_author_target(&self) -> Option<AuthorTarget> {
        self.author_target().or_else(|| {
            self.basic_edits
                .offer
                .as_ref()
                .map(|offer| offer.target.clone())
        })
    }

    fn target_for_kind(&self, kind: HierarchyKind, widget: WidgetId) -> Option<AuthorTarget> {
        let context = self.hierarchy_context(kind)?;
        let active = self.project_controller.active_document();
        let embedded_logic = kind == HierarchyKind::Blueprint
            && self.author_surface_is_blueprint()
            && active.is_some_and(|(asset, kind)| {
                asset == context.asset
                    && matches!(
                        kind,
                        crate::editor_registry::EditorKind::Ui
                            | crate::editor_registry::EditorKind::Scene
                            | crate::editor_registry::EditorKind::Prefab
                            | crate::editor_registry::EditorKind::Effect
                    )
            });
        if active != Some((context.asset, editor_kind(kind))) && !embedded_logic {
            return None;
        }
        if kind == HierarchyKind::Ui
            && self.ui_author_surface()
                != Some(ui_editor_frontend::author_view::UiAuthorSurface::Layout)
        {
            return None;
        }
        if kind == HierarchyKind::Ui && !self.author_views.is_design_mode() {
            return None;
        }
        let (mut keys, primary) = match kind {
            HierarchyKind::Blueprint => (
                self.project_controller
                    .blueprint_selected_nodes()
                    .into_iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>(),
                self.project_controller
                    .blueprint_selected_node()
                    .map(|id| id.to_string()),
            ),
            HierarchyKind::Ui => (
                self.project_controller
                    .ui_selected_nodes()
                    .iter()
                    .map(|id| id.to_string())
                    .collect(),
                self.project_controller
                    .ui_selected_node()
                    .map(|id| id.to_string()),
            ),
            HierarchyKind::Scene => (
                self.project_controller
                    .scene_selected_entities()
                    .into_iter()
                    .map(|id| id.to_string())
                    .collect(),
                self.project_controller
                    .scene_selected_entity()
                    .map(|id| id.to_string()),
            ),
        };
        keys.sort();
        keys.dedup();
        Some(AuthorTarget {
            kind,
            context,
            keys,
            primary,
            widget,
            focus_generation: self.declarative.runtime().scene().focus_generation(),
        })
    }

    pub(super) fn author_target(&self) -> Option<AuthorTarget> {
        let scene = self.declarative.runtime().scene();
        if !scene.is_window_focused()
            || !self.editor_area_visible()
            || self.text_editor_focused()
            || scene.overlay_manager().focus_scopes().next().is_some()
        {
            return None;
        }
        let focused = scene.focused_widget()?;
        let kind = self
            .hierarchy_views
            .focused_kind(Some(focused))
            .or_else(|| {
                if self
                    .blueprint_views
                    .canvas_geometry()
                    .is_some_and(|g| g.widget == focused)
                {
                    Some(HierarchyKind::Blueprint)
                } else if self.author_views.canvas_widget_id(scene) == Some(focused) {
                    Some(HierarchyKind::Ui)
                } else if self
                    .editor_documents
                    .active_scene_ids()
                    .is_some_and(|ids| ids.viewport == focused)
                {
                    Some(HierarchyKind::Scene)
                } else {
                    None
                }
            })?;
        self.target_for_kind(kind, focused)
    }

    pub(super) fn author_interaction_active(&self, kind: HierarchyKind) -> bool {
        match kind {
            HierarchyKind::Blueprint => self
                .blueprint_views
                .has_active_interaction(self.declarative.runtime().scene()),
            HierarchyKind::Ui => self
                .author_views
                .has_active_edit(self.declarative.runtime().scene()),
            HierarchyKind::Scene => self.editor_documents.scene_interaction_active(),
        }
    }

    fn editable_keys(&self, target: &AuthorTarget) -> Vec<String> {
        let root = (target.kind == HierarchyKind::Ui)
            .then(|| {
                self.project_controller
                    .ui_snapshot()
                    .and_then(|snapshot| snapshot.document.as_ref())
                    .map(|doc| doc.root.to_string())
            })
            .flatten();
        target
            .keys
            .iter()
            .filter(|key| Some(*key) != root.as_ref())
            .cloned()
            .collect()
    }

    pub(super) fn blueprint_basic_target_active(&self) -> bool {
        self.current_or_offered_author_target()
            .is_some_and(|target| target.kind == HierarchyKind::Blueprint)
    }

    pub(super) fn basic_command_disabled_reason(
        &self,
        command: CellEditorCommand,
    ) -> Option<String> {
        let Some(target) = self.current_or_offered_author_target() else {
            return Some("请先聚焦画布或层级中的编辑对象".into());
        };
        if self.author_interaction_active(target.kind) {
            return Some("请先结束或取消当前交互".into());
        }
        if target.kind == HierarchyKind::Blueprint {
            if let Some(reason) = self.blueprint_fragment_denial(&target, command) {
                return Some(reason);
            }
            let operation = match command {
                CellEditorCommand::Copy | CellEditorCommand::SelectAll => None,
                CellEditorCommand::Paste => Some("blueprint.fragment_paste"),
                CellEditorCommand::Duplicate => Some("blueprint.nodes_duplicate"),
                CellEditorCommand::Rename => Some("blueprint.property_set"),
                CellEditorCommand::Delete if self.blueprint_views.has_selected_wire() => {
                    Some("blueprint.pin_disconnect")
                }
                CellEditorCommand::Delete | CellEditorCommand::Cut => {
                    Some("blueprint.nodes_delete")
                }
                _ => None,
            };
            if let Some(reason) = operation.and_then(|op| self.blueprint_views.operation_reason(op))
            {
                return Some(reason);
            }
        }
        if !matches!(
            command,
            CellEditorCommand::Copy | CellEditorCommand::SelectAll
        ) {
            if self.project_controller.has_pending_operation() {
                return Some("项目操作正在进行，请稍候".into());
            }
            if !self.project_controller.has_project_write_access() {
                return Some("项目为只读或尚未打开".into());
            }
        }
        let writable = self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation();
        let enabled = match command {
            CellEditorCommand::Copy => !self.editable_keys(&target).is_empty(),
            CellEditorCommand::SelectAll => true,
            CellEditorCommand::Paste => writable,
            CellEditorCommand::Rename => writable && target.primary.is_some(),
            CellEditorCommand::Delete => {
                writable
                    && (!self.editable_keys(&target).is_empty()
                        || target.kind == HierarchyKind::Blueprint
                            && self.blueprint_views.has_selected_wire())
            }
            CellEditorCommand::Cut | CellEditorCommand::Duplicate => {
                writable && !self.editable_keys(&target).is_empty()
            }
            _ => false,
        };
        if !enabled {
            return Some("请先选择可编辑对象".into());
        }
        if command == CellEditorCommand::Duplicate && target.kind == HierarchyKind::Scene {
            let entities = self
                .editable_keys(&target)
                .iter()
                .map(|key| key.parse())
                .collect::<Result<Vec<_>, _>>();
            return match entities {
                Ok(entities) => self
                    .project_controller
                    .scene_copy_fragment(&entities)
                    .err()
                    .map(scene_duplicate_reason),
                Err(_) => Some("场景选择身份无效，请重新选择".into()),
            };
        }
        None
    }

    pub(super) fn basic_command_enabled(&self, command: CellEditorCommand) -> bool {
        self.basic_command_disabled_reason(command).is_none()
    }

    fn blueprint_paste_destination(
        &self,
        target: &AuthorTarget,
        point: Vec2,
    ) -> Option<PasteDestination> {
        let geometry = self.blueprint_views.canvas_hit(point)?;
        if target.kind != HierarchyKind::Blueprint
            || blueprint_context(target.context)? != geometry.context
            || !self
                .editor_documents
                .canvas_point_available(&self.declarative, point)
            || self
                .declarative
                .runtime()
                .scene()
                .overlay_manager()
                .topmost_blocking(point)
                .is_some()
        {
            return None;
        }
        geometry
            .screen_to_document(point)
            .map(PasteDestination::BlueprintPoint)
    }

    pub(super) fn queue_basic_input(&mut self, input: &InputFrame) {
        self.basic_edits.menu_pointer = input.ui().pointer_position();
        if self.blueprint_views.node_search_open() {
            return;
        }
        let Some(target) = self.author_target() else {
            return;
        };
        if self.author_interaction_active(target.kind) {
            return;
        }
        for edit in crate::editor_input::editing_commands(input) {
            let command = edit.command;
            if let Some(reason) = self.basic_command_disabled_reason(command) {
                self.basic_status(format!("{}不可用：{reason}", command.title()));
            } else if self.basic_edits.commands.len() < 64 {
                let paste_destination = edit
                    .position
                    .filter(|_| command == CellEditorCommand::Paste)
                    .and_then(|point| self.blueprint_paste_destination(&target, point));
                self.basic_edits.commands.push(QueuedEdit {
                    target: target.clone(),
                    command: Some(command),
                    delivered_text: edit.delivered_text,
                    paste_destination,
                    restore_activation_generation: None,
                });
            }
        }
        if input.just_triggered("editor.cancel")
            && !self.declarative.runtime().scene().overlay_keyboard_owned()
            && self.basic_edits.commands.len() < 64
        {
            self.basic_edits.commands.push(QueuedEdit {
                target,
                command: None,
                paste_destination: None,
                delivered_text: None,
                restore_activation_generation: None,
            });
        }
    }

    pub(super) fn queue_basic_menu(&mut self, command: CellEditorCommand) -> bool {
        if self.current_or_offered_author_target().is_none() {
            return false;
        }
        if let Some(reason) = self.basic_command_disabled_reason(command) {
            self.basic_status(format!("{}不可用：{reason}", command.title()));
            return true;
        }
        let Some(target) = self.current_or_offered_author_target() else {
            return false;
        };
        let scene = self.declarative.runtime().scene();
        let restore_activation_generation =
            (!scene.is_window_focused()).then(|| scene.focus_generation().wrapping_add(1));
        let paste_destination = self
            .basic_edits
            .menu_pointer
            .filter(|_| command == CellEditorCommand::Paste && scene.is_window_focused())
            .and_then(|point| self.blueprint_paste_destination(&target, point));
        self.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(target.widget);
        self.basic_edits.commands.push(QueuedEdit {
            target,
            command: Some(command),
            paste_destination,
            delivered_text: None,
            restore_activation_generation,
        });
        true
    }

    fn encode_author_fragment(&self, target: &AuthorTarget) -> Result<String, String> {
        let keys = self.editable_keys(target);
        if keys.is_empty() {
            return Err("请先选择可复制的对象".into());
        }
        let payload = match target.kind {
            HierarchyKind::Blueprint => self.project_controller.blueprint_copy_fragment(
                &keys
                    .iter()
                    .map(|key| key.parse())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "蓝图选择身份无效")?,
            ),
            HierarchyKind::Ui => self.project_controller.ui_copy_fragment(
                &keys
                    .iter()
                    .map(|key| key.parse())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "UI 选择身份无效")?,
            ),
            HierarchyKind::Scene => self.project_controller.scene_copy_fragment(
                &keys
                    .iter()
                    .map(|key| key.parse())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "场景选择身份无效")?,
            ),
        }?;
        let envelope = FragmentEnvelope {
            schema_id: FRAGMENT_SCHEMA_ID.into(),
            version: 1,
            kind: kind_name(target.kind).into(),
            project: target.context.project,
            asset: target.context.asset,
            payload,
        };
        let text = format!(
            "{CLIPBOARD_PREFIX}{}",
            serde_json::to_string(&envelope).map_err(|error| error.to_string())?
        );
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err("复制内容超过 16 MiB 剪贴板预算".into());
        }
        Ok(text)
    }

    fn decode_author_fragment(&self, target: &AuthorTarget, text: &str) -> Result<String, String> {
        if text.len() > MAX_CLIPBOARD_BYTES {
            return Err("剪贴板内容超过 16 MiB 预算".into());
        }
        let json = text
            .strip_prefix(CLIPBOARD_PREFIX)
            .ok_or("剪贴板中没有 Cell 编辑对象")?;
        let envelope: FragmentEnvelope =
            serde_json::from_str(json).map_err(|_| "Cell 剪贴板内容无效")?;
        if envelope.schema_id != FRAGMENT_SCHEMA_ID
            || envelope.version != 1
            || envelope.kind != kind_name(target.kind)
        {
            return Err("剪贴板对象与当前编辑器类型不匹配".into());
        }
        if envelope.project != target.context.project {
            return Err("请在来源项目中粘贴；跨项目资源引用尚未接入".into());
        }
        Ok(envelope.payload)
    }

    pub(super) fn sync_basic_clipboard_offer(&mut self) {
        self.sync_scene_duplicate_menu();
        let target = self.author_target();
        if target.is_none() && !self.declarative.runtime().scene().is_window_focused() {
            // macOS temporarily deactivates the window while its global menu is open.
            // Preserve the last validated editor target so menu state and dispatch agree.
            return;
        }
        if self.basic_edits.offer.as_ref().map(|offer| &offer.target) == target.as_ref() {
            return;
        }
        self.basic_edits.generation = self.basic_edits.generation.wrapping_add(1);
        self.basic_edits.offer = target.map(|target| {
            let selected_text = self.encode_author_fragment(&target).ok();
            let writable = self.project_controller.can_modify_project()
                && !self.project_controller.has_pending_operation()
                && !self.author_interaction_active(target.kind);
            let lease = ClipboardTarget {
                widget: target.widget,
                edit_revision: self.basic_edits.generation,
                focus_generation: target.focus_generation,
            };
            Offer {
                target,
                lease,
                snapshot: ClipboardSnapshot {
                    edit_revision: lease.edit_revision,
                    can_cut: writable && selected_text.is_some(),
                    can_paste: writable,
                    selected_text,
                },
            }
        });
    }

    fn sync_scene_duplicate_menu(&mut self) {
        let context = self.hierarchy_context(HierarchyKind::Scene);
        let mut reasons = std::collections::BTreeMap::new();
        if let Some(snapshot) = self.project_controller.scene_snapshot()
            && context.is_some_and(|context| {
                context.project == snapshot.project
                    && context.asset == snapshot.scene_asset
                    && context.project_revision == snapshot.project_revision
                    && context.document_revision == snapshot.author_revision
            })
            && let Some(slot) = snapshot.scene.attachment.as_ref().map(|a| &a.slot)
        {
            // A parent selection captures its whole subtree. Project validation remains
            // authoritative; this projection only explains the existing binding policy.
            for target in slot.targets.values() {
                let mut entity = Some(match target {
                    cell_3d::document::SceneBehaviorTarget::Entity { entity }
                    | cell_3d::document::SceneBehaviorTarget::Component { entity, .. } => *entity,
                });
                while let Some(id) = entity {
                    if reasons
                        .insert(id.to_string(), "子树含场景逻辑绑定目标".into())
                        .is_some()
                    {
                        break;
                    }
                    entity = snapshot
                        .scene
                        .entities
                        .get(&id)
                        .and_then(|entity| entity.parent);
                }
            }
        }
        self.hierarchy_views.set_duplicate_disabled_reasons(
            self.declarative.runtime_mut().scene_mut(),
            HierarchyKind::Scene,
            context,
            reasons,
        );
    }

    pub(super) fn basic_clipboard_context(
        &self,
    ) -> Option<(eui::ClipboardSessionId, ClipboardTarget, ClipboardSnapshot)> {
        let offer = self.basic_edits.offer.as_ref()?;
        (self.author_target().as_ref() == Some(&offer.target)).then(|| {
            (
                self.basic_edits.client.session(),
                offer.lease,
                offer.snapshot.clone(),
            )
        })
    }

    fn begin_author_clipboard(
        &mut self,
        target: &AuthorTarget,
        operation: ClipboardOperation,
        delivered: Option<String>,
        paste_destination: Option<PasteDestination>,
    ) {
        self.sync_basic_clipboard_offer();
        if self
            .basic_edits
            .offer
            .as_ref()
            .is_none_or(|offer| offer.target != *target)
        {
            self.basic_edits.generation = self.basic_edits.generation.wrapping_add(1);
            let selected_text = self.encode_author_fragment(target).ok();
            let writable = self.project_controller.can_modify_project()
                && !self.project_controller.has_pending_operation()
                && !self.author_interaction_active(target.kind);
            let lease = ClipboardTarget {
                widget: target.widget,
                edit_revision: self.basic_edits.generation,
                focus_generation: target.focus_generation,
            };
            self.basic_edits.offer = Some(Offer {
                target: target.clone(),
                lease,
                snapshot: ClipboardSnapshot {
                    edit_revision: lease.edit_revision,
                    can_cut: writable && selected_text.is_some(),
                    can_paste: writable,
                    selected_text,
                },
            });
        }
        let Some(offer) = self
            .basic_edits
            .offer
            .as_ref()
            .filter(|offer| offer.target == *target)
        else {
            return;
        };
        let text = if operation == ClipboardOperation::Paste {
            None
        } else {
            match self.encode_author_fragment(target) {
                Ok(text) => Some(text),
                Err(message) => {
                    self.basic_status(message);
                    return;
                }
            }
        };
        let request = self
            .basic_edits
            .client
            .request(offer.lease, operation, text);
        self.basic_edits
            .pending
            .insert(request.id, (target.clone(), paste_destination));
        if operation == ClipboardOperation::Paste && delivered.is_some() {
            self.basic_edits
                .completions
                .push(request.completion(Ok(delivered)));
        } else {
            self.basic_edits.requests.push(request);
        }
        for report in self.basic_edits.client.take_reports() {
            self.basic_edits.pending.remove(&report.id);
            self.basic_edits.reports.push(report);
        }
    }

    fn basic_status(&mut self, message: impl Into<String>) {
        self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = message.into());
    }

    fn delete_author_target(&mut self, target: &AuthorTarget) {
        let keys = self.editable_keys(target);
        if keys.is_empty() && target.kind == HierarchyKind::Blueprint {
            if let Some(action) = self.blueprint_views.selected_wire_delete_action() {
                self.apply_blueprint_action(action);
            }
            return;
        }
        if keys.is_empty() {
            return;
        }
        match target.kind {
            HierarchyKind::Blueprint => {
                let Some(context) = blueprint_context(target.context) else {
                    self.basic_status("蓝图目标缺少完整图身份，请重新选择");
                    return;
                };
                self.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
                    context,
                    kind: crate::blueprint_actions::BlueprintEditKind::DeleteMany {
                        nodes: keys.iter().filter_map(|key| key.parse().ok()).collect(),
                    },
                })
            }
            HierarchyKind::Ui => {
                let outcome = self
                    .project_controller
                    .ui_delete_nodes(keys.iter().filter_map(|key| key.parse().ok()).collect());
                self.apply_project_outcome(outcome);
            }
            HierarchyKind::Scene => {
                let outcome = self.project_controller.scene_delete_entities(
                    keys.iter().filter_map(|key| key.parse().ok()).collect(),
                );
                self.apply_project_outcome(outcome);
            }
        }
    }

    fn paste_author_target(
        &mut self,
        target: &AuthorTarget,
        text: &str,
        destination: Option<PasteDestination>,
    ) {
        let (parent, anchor) = match destination {
            Some(PasteDestination::HierarchyParent(key)) => (Some(key), None),
            Some(PasteDestination::BlueprintPoint(point)) => (None, Some(point)),
            None => (None, None),
        };
        let payload = match self.decode_author_fragment(target, text) {
            Ok(payload) => payload,
            Err(message) => {
                self.basic_status(message);
                return;
            }
        };
        match target.kind {
            HierarchyKind::Blueprint => {
                let Some(context) = blueprint_context(target.context) else {
                    self.basic_status("蓝图目标缺少完整图身份，请重新选择");
                    return;
                };
                let Ok(fragment) = blueprint_editor::preview_blueprint_fragment(&payload) else {
                    self.basic_status("剪贴板中的蓝图片段无效");
                    return;
                };
                let Some(snapshot) = self.project_controller.blueprint_snapshot() else {
                    self.basic_status("蓝图尚未加载");
                    return;
                };
                let Some(offset) = self.blueprint_views.copy_placement_offset(
                    self.declarative.runtime().scene(),
                    context,
                    &snapshot.document,
                    &fragment,
                    None,
                    anchor,
                ) else {
                    self.basic_status("剪贴板中没有可粘贴的节点");
                    return;
                };
                self.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
                    context,
                    kind: crate::blueprint_actions::BlueprintEditKind::Paste { payload, offset },
                })
            }
            HierarchyKind::Ui => {
                let outcome = self
                    .project_controller
                    .ui_paste_fragment(payload, parent.and_then(|key| key.parse().ok()));
                self.apply_project_outcome(outcome);
            }
            HierarchyKind::Scene => {
                let outcome = self
                    .project_controller
                    .scene_paste_fragment(payload, parent.and_then(|key| key.parse().ok()));
                self.apply_project_outcome(outcome);
            }
        }
    }

    fn blueprint_fragment_denial(
        &self,
        target: &AuthorTarget,
        command: CellEditorCommand,
    ) -> Option<String> {
        let duplicate = match command {
            CellEditorCommand::Duplicate => true,
            CellEditorCommand::Copy | CellEditorCommand::Cut => false,
            _ => return None,
        };
        self.hierarchy_views.fragment_disabled_reason(
            self.declarative.runtime().scene(),
            target.kind,
            target.context,
            &target.keys,
            duplicate,
        )
    }

    fn execute_author_basic(
        &mut self,
        target: &AuthorTarget,
        command: CellEditorCommand,
        delivered: Option<String>,
        paste_destination: Option<PasteDestination>,
    ) {
        if target.kind == HierarchyKind::Blueprint
            && let Some(reason) = self.blueprint_fragment_denial(target, command)
        {
            self.basic_status(reason);
            return;
        }
        match command {
            CellEditorCommand::Copy => {
                self.begin_author_clipboard(target, ClipboardOperation::Copy, delivered, None)
            }
            CellEditorCommand::Cut => {
                self.begin_author_clipboard(target, ClipboardOperation::Cut, delivered, None)
            }
            CellEditorCommand::Paste => self.begin_author_clipboard(
                target,
                ClipboardOperation::Paste,
                delivered,
                paste_destination,
            ),
            CellEditorCommand::Delete => self.delete_author_target(target),
            CellEditorCommand::Duplicate => {
                let keys = self.editable_keys(target);
                match target.kind {
                    HierarchyKind::Blueprint => {
                        let Some(context) = blueprint_context(target.context) else {
                            self.basic_status("蓝图目标缺少完整图身份，请重新选择");
                            return;
                        };
                        let nodes = keys
                            .iter()
                            .filter_map(|key| key.parse().ok())
                            .collect::<Vec<_>>();
                        let Some(snapshot) = self.project_controller.blueprint_snapshot() else {
                            self.basic_status("蓝图尚未加载");
                            return;
                        };
                        let Some(offset) = self.blueprint_views.copy_placement_offset(
                            self.declarative.runtime().scene(),
                            context,
                            &snapshot.document,
                            &snapshot.document,
                            Some(&nodes),
                            None,
                        ) else {
                            self.basic_status("请选择要生成副本的节点");
                            return;
                        };
                        self.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
                            context,
                            kind: crate::blueprint_actions::BlueprintEditKind::DuplicateMany {
                                nodes,
                                offset,
                            },
                        })
                    }
                    HierarchyKind::Ui => {
                        let ids: Vec<ui_editor::UiNodeId> =
                            keys.iter().filter_map(|key| key.parse().ok()).collect();
                        let offset_edits = self
                            .project_controller
                            .ui_snapshot()
                            .and_then(|s| s.document.as_ref())
                            .and_then(|doc| {
                                let mut edits = Vec::new();
                                let mut any_free = false;
                                for &id in &ids {
                                    let slot = *doc.layout(id)?;
                                    let shifted = match slot {
                                        ui_editor::layout_document::StoredSlot::Canvas {
                                            x,
                                            y,
                                            width,
                                            height,
                                            z_index,
                                        } => {
                                            any_free = true;
                                            ui_editor::layout_document::StoredSlot::Canvas {
                                                x: x + 16.0,
                                                y: y + 16.0,
                                                width,
                                                height,
                                                z_index,
                                            }
                                        }
                                        ui_editor::layout_document::StoredSlot::Anchor {
                                            item,
                                            mut x,
                                            mut y,
                                            pivot,
                                        } => {
                                            any_free = true;
                                            for axis in [&mut x, &mut y] {
                                                match axis {
                                                    ui_editor::layout_document::StoredAnchorAxis::Point {
                                                        offset,
                                                        ..
                                                    } => *offset += 16.0,
                                                    ui_editor::layout_document::StoredAnchorAxis::Stretch {
                                                        start_inset,
                                                        end_inset,
                                                        ..
                                                    } => {
                                                        *start_inset += 16.0;
                                                        *end_inset -= 16.0;
                                                    }
                                                }
                                            }
                                            ui_editor::layout_document::StoredSlot::Anchor {
                                                item,
                                                x,
                                                y,
                                                pivot,
                                            }
                                        }
                                        other => other,
                                    };
                                    edits.push((id, shifted));
                                }
                                any_free.then_some(edits)
                            });
                        let outcome = if let Some(edits) = offset_edits {
                            self.project_controller.ui_duplicate_nodes_with_slots(edits)
                        } else {
                            self.project_controller.ui_duplicate_nodes(ids)
                        };
                        self.apply_project_outcome(outcome);
                    }
                    HierarchyKind::Scene => {
                        let outcome = self.project_controller.scene_duplicate_entities(
                            keys.iter().filter_map(|key| key.parse().ok()).collect(),
                        );
                        self.apply_project_outcome(outcome);
                    }
                }
            }
            CellEditorCommand::SelectAll => {
                let keys = match target.kind {
                    HierarchyKind::Blueprint => {
                        let canvas_focused = self
                            .blueprint_views
                            .canvas_geometry()
                            .is_some_and(|geometry| geometry.widget == target.widget);
                        let scope = self.blueprint_views.organization_scope();
                        self.project_controller
                            .blueprint_snapshot()
                            .map(|s| {
                                if canvas_focused {
                                    visible_node_ids(&s.document, scope)
                                        .map(|id| id.to_string())
                                        .collect()
                                } else {
                                    s.document
                                        .nodes
                                        .iter()
                                        .map(|node| node.id.to_string())
                                        .collect()
                                }
                            })
                            .unwrap_or_default()
                    }
                    HierarchyKind::Ui => self
                        .project_controller
                        .ui_snapshot()
                        .and_then(|s| s.document.as_ref())
                        .map(|doc| {
                            doc.nodes
                                .keys()
                                .filter(|id| **id != doc.root)
                                .map(|id| id.to_string())
                                .collect()
                        })
                        .unwrap_or_default(),
                    HierarchyKind::Scene => self
                        .project_controller
                        .scene_snapshot()
                        .map(|s| s.scene.entities.keys().map(|id| id.to_string()).collect())
                        .unwrap_or_default(),
                };
                self.select_author_keys(target.kind, keys, None);
            }
            CellEditorCommand::Rename => {
                if self
                    .hierarchy_views
                    .focused_kind(Some(target.widget))
                    .is_some()
                {
                    if let Some(key) = &target.primary {
                        self.hierarchy_views.begin_rename(
                            self.declarative.runtime_mut().scene_mut(),
                            target.kind,
                            target.context,
                            key,
                        );
                    }
                } else {
                    match target.kind {
                        HierarchyKind::Blueprint => {
                            self.blueprint_views
                                .begin_rename(self.declarative.runtime_mut().scene_mut());
                        }
                        HierarchyKind::Ui => {
                            self.author_views
                                .begin_rename(self.declarative.runtime_mut().scene_mut());
                        }
                        HierarchyKind::Scene => {
                            self.show_hierarchy(editor_kind(target.kind));
                            if let Some(key) = &target.primary {
                                self.hierarchy_views.begin_rename(
                                    self.declarative.runtime_mut().scene_mut(),
                                    target.kind,
                                    target.context,
                                    key,
                                );
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn select_author_keys(
        &mut self,
        kind: HierarchyKind,
        mut keys: Vec<String>,
        primary: Option<String>,
    ) {
        keys.sort();
        keys.dedup();
        let primary = primary
            .filter(|key| keys.contains(key))
            .or_else(|| keys.last().cloned());
        if kind == HierarchyKind::Scene {
            self.editor_documents.cancel_scene_gestures();
        }
        let outcome = match kind {
            HierarchyKind::Blueprint => {
                self.blueprint_views.clear_wire_selection();
                self.select_blueprint_nodes_from_ui(
                    keys.iter().filter_map(|key| key.parse().ok()).collect(),
                    primary.and_then(|key| key.parse().ok()),
                );
                return;
            }
            HierarchyKind::Ui => self.project_controller.ui_select_nodes(
                primary.and_then(|key| key.parse().ok()),
                keys.iter().filter_map(|key| key.parse().ok()).collect(),
            ),
            HierarchyKind::Scene => self.project_controller.select_scene_entities(
                keys.iter().filter_map(|key| key.parse().ok()).collect(),
                primary.and_then(|key| key.parse().ok()),
            ),
        };
        self.inspector_owner = InspectorOwner::Editor;
        self.apply_project_outcome(outcome);
    }

    pub(super) fn process_basic_edits(&mut self) -> bool {
        self.sync_basic_clipboard_offer();
        let mut changed = false;
        // Completions are deliberately consumed after ordered UI input and view actions.
        for completion in std::mem::take(&mut self.basic_edits.completions) {
            let captured = self.basic_edits.pending.remove(&completion.id);
            let current = self.basic_edits.offer.as_ref().map(|offer| offer.lease);
            let result = self.basic_edits.client.complete(completion, current);
            if let (Some(edit), Some((target, paste_destination))) = (result.edit, captured) {
                if self.author_target().as_ref() == Some(&target)
                    && self.project_controller.can_modify_project()
                    && !self.project_controller.has_pending_operation()
                    && !self.author_interaction_active(target.kind)
                {
                    match edit.operation {
                        ClipboardOperation::Cut => self.delete_author_target(&target),
                        ClipboardOperation::Paste => {
                            if let Some(text) = edit.text {
                                self.paste_author_target(&target, &text, paste_destination);
                            }
                        }
                        ClipboardOperation::Copy => {}
                    }
                } else {
                    self.basic_status("编辑目标已变化，已取消剪贴板修改");
                }
            } else {
                match &result.report.status {
                    ClipboardStatus::Copied => self.basic_status("已复制所选对象"),
                    ClipboardStatus::Failed(error) => {
                        self.basic_status(format!("剪贴板操作失败，作品未改变：{error:?}"))
                    }
                    ClipboardStatus::Rejected(_) => {
                        self.basic_status("编辑目标已变化，已取消剪贴板修改")
                    }
                    _ => {}
                }
            }
            self.basic_edits.reports.push(result.report);
            changed = true;
            self.sync_basic_clipboard_offer();
        }
        for queued in std::mem::take(&mut self.basic_edits.commands) {
            if let Some(generation) = queued.restore_activation_generation {
                let scene = self.declarative.runtime().scene();
                if !scene.is_window_focused()
                    && scene.focus_generation().wrapping_add(1) == generation
                {
                    // The native menu callback can arrive before window reactivation.
                    // Keep the exact captured author target until that one transition.
                    self.basic_edits.commands.push(queued);
                    continue;
                }
            }
            let current = self.author_target();
            let target_valid = current.as_ref().is_some_and(|current| {
                if queued.restore_activation_generation == Some(current.focus_generation) {
                    let mut restored = queued.target.clone();
                    restored.focus_generation = current.focus_generation;
                    *current == restored
                } else {
                    *current == queued.target
                }
            });
            if !target_valid {
                self.basic_status("编辑目标或焦点已变化，已取消编辑命令");
                changed = true;
                continue;
            }
            if let Some(command) = queued.command {
                if let Some(reason) = self.basic_command_disabled_reason(command) {
                    self.basic_status(format!("{}不可用：{reason}", command.title()));
                    changed = true;
                    continue;
                }
                self.execute_author_basic(
                    current.as_ref().expect("validated author target"),
                    command,
                    queued.delivered_text,
                    queued.paste_destination,
                );
            } else if !self.author_interaction_active(queued.target.kind) {
                self.select_author_keys(queued.target.kind, Vec::new(), None);
            }
            changed = true;
            self.sync_basic_clipboard_offer();
        }
        changed
    }

    pub(super) fn hierarchy_basic_command(
        &mut self,
        kind: HierarchyKind,
        keys: &[String],
        key: &str,
        command: crate::hierarchy_views::HierarchyCommand,
    ) {
        use crate::hierarchy_views::HierarchyCommand as H;
        let Some(widget) = self.hierarchy_views.tree_id(kind) else {
            return;
        };
        let Some(target) = self.target_for_kind(kind, widget) else {
            return;
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(widget);
        let mut expected = keys.to_vec();
        expected.sort();
        expected.dedup();
        if expected != target.keys {
            return;
        }
        let command = match command {
            H::Copy => CellEditorCommand::Copy,
            H::Cut => CellEditorCommand::Cut,
            H::Paste => CellEditorCommand::Paste,
            H::Duplicate => CellEditorCommand::Duplicate,
            H::Delete => CellEditorCommand::Delete,
            H::Rename => CellEditorCommand::Rename,
            H::CreateSceneObject(_) => return,
        };
        if command == CellEditorCommand::Duplicate && kind == HierarchyKind::Scene {
            let entities = target
                .keys
                .iter()
                .filter_map(|key| key.parse().ok())
                .collect::<Vec<_>>();
            if let Err(error) = self.project_controller.scene_copy_fragment(&entities) {
                self.basic_status(format!("生成副本不可用：{}", scene_duplicate_reason(error)));
                return;
            }
        }
        // The menu captures its source identity. Closing the menu restores the tree focus.
        if command == CellEditorCommand::Rename {
            self.hierarchy_views.begin_rename(
                self.declarative.runtime_mut().scene_mut(),
                kind,
                target.context,
                key,
            );
        } else if command == CellEditorCommand::Copy
            || (self.project_controller.can_modify_project()
                && !self.project_controller.has_pending_operation())
        {
            self.execute_author_basic(
                &target,
                command,
                None,
                (command == CellEditorCommand::Paste)
                    .then(|| PasteDestination::HierarchyParent(key.to_owned())),
            );
        }
    }
}

fn scene_duplicate_reason(error: String) -> String {
    if error.contains("behavior-bound targets") {
        "所选子树包含场景逻辑绑定目标；请复制整个资源，或先显式移除绑定".into()
    } else {
        format!("场景对象无法复制：{error}")
    }
}

fn blueprint_context(
    context: HierarchyContext,
) -> Option<crate::blueprint_actions::BlueprintEditContext> {
    let (definition, graph) = context.subdocument?;
    Some(crate::blueprint_actions::BlueprintEditContext {
        graph: blueprint_editor::GraphTarget::Definition {
            definition: blueprint_editor::DefinitionId::from_raw(definition),
            graph: blueprint_editor::GraphId::from_raw(graph),
        },
        project: context.project,
        asset: context.asset,
        project_revision: context.project_revision,
        document_revision: context.document_revision,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod format_tests {
    use super::super::blueprint_tests::fixture;
    use super::*;
    #[test]
    fn foreign_clipboard_headers_are_rejected_before_payload_and_leave_author_history_unchanged() {
        let (_temporary, mut app, asset) = fixture();
        let context = app.hierarchy_context(HierarchyKind::Blueprint).unwrap();
        let target = AuthorTarget {
            kind: HierarchyKind::Blueprint,
            context,
            keys: Vec::new(),
            primary: None,
            widget: app.blueprint_views.canvas_geometry().unwrap().widget,
            focus_generation: 0,
        };
        let project = context.project;
        let session = app.project_controller.automation_session().unwrap();
        let read_author = |session: &cell_project::ProjectSessionHandle| {
            let revision = cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            );
            let body = pollster::block_on(session.read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: revision,
                    max_bytes: 32 * 1024 * 1024,
                },
                Default::default(),
            ))
            .unwrap();
            (
                body.document.bytes,
                body.document.revision,
                body.document.dirty,
            )
        };
        let before_author = read_author(&session);
        let before = (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
        );
        let envelope = serde_json::json!({
            "schema_id":FRAGMENT_SCHEMA_ID,
            "version":1,"kind":kind_name(target.kind),"project":project,"asset":asset,
            "payload":"inner payload deliberately is not decoded for rejected envelopes"
        });
        for (field, value) in [
            ("schema_id", None),
            ("schema_id", Some(serde_json::json!("cell.scene"))),
            ("version", Some(serde_json::json!(99))),
        ] {
            let mut candidate = envelope.clone();
            match value {
                Some(value) => {
                    candidate[field] = value;
                }
                None => {
                    candidate.as_object_mut().unwrap().remove(field);
                }
            }
            let text = format!("{CLIPBOARD_PREFIX}{}", candidate);
            assert!(app.decode_author_fragment(&target, &text).is_err());
            app.paste_author_target(&target, &text, None);
            assert!(!app.project_controller.has_pending_operation());
            assert_eq!(read_author(&session), before_author);
            assert_eq!(
                (
                    session.current_catalog().unwrap(),
                    session.history_state().unwrap()
                ),
                before
            );
        }
        let old_prefix = format!("cell-editor-fragment-v1\n{}", envelope);
        assert!(app.decode_author_fragment(&target, &old_prefix).is_err());
        app.paste_author_target(&target, &old_prefix, None);
        assert_eq!(read_author(&session), before_author);
        assert_eq!(
            (
                session.current_catalog().unwrap(),
                session.history_state().unwrap()
            ),
            before
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn placement_pastes_the_frozen_fragment_twice_in_distinct_slots() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use crate::ui::blueprint_tests::{fixture, settle};
    use blueprint_editor::NodeTemplate;

    let (_temporary, mut app, _) = fixture();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::new(340., 240.),
        },
    });
    settle(&mut app, None);
    let original = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .last()
        .unwrap()
        .clone();
    let selected = app
        .project_controller
        .blueprint_select_node(Some(original.id));
    settle(&mut app, Some(selected));
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    // A headless fixture has no OS window focus. Resolve the canvas just as the menu does.
    let canvas_target = |app: &CellEditor| {
        app.target_for_kind(HierarchyKind::Blueprint, canvas)
            .unwrap()
    };
    let text = app.encode_author_fragment(&canvas_target(&app)).unwrap();
    let mut positions = vec![original.position];
    for _ in 0..2 {
        let target = canvas_target(&app);
        let before = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision;
        app.paste_author_target(&target, &text, None);
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document_revision, before + 1);
        let copy = snapshot.document.nodes.last().unwrap();
        assert_eq!(copy.template, original.template);
        assert!(positions.iter().all(|p| {
            let d = copy.position - *p;
            d.x.abs() >= original.size.x || d.y.abs() >= original.size.y
        }));
        positions.push(copy.position);
    }
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(
        snapshot.document.nodes.last().unwrap().position,
        positions[1]
    );
}
