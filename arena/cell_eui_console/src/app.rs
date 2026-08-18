use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cell_console::{ConsoleLineKind, ConsoleSession};
use cell_core::control::{
    ArgumentSpec, CommandOutput, CommandSpec, CommandState, ControlEventKind, ControlOperation,
    ControlPayload, ControlService, ControlStatus, ControlValue, EntryFlags, EntrySnapshot,
    Permission, Persistence, Principal, ValueConstraints, ValueKind, ValueSource, VariableSnapshot,
    VariableSpec, split_args,
};
use eui::widgets::ScrollView;
use eui::{
    ButtonEvent, Inspector, InspectorCategory, InspectorEvent, InspectorProperty, InspectorValue,
    ListItem, ListView, Modal, ModalEvent, Panel, SizeBox, TextInput, TreeNode, TreeNodeId,
    TreeView, UiFrame, UiMeshSnapshot, UiRuntime, UiScene, Widget, WidgetId,
};
use eui_components::{LogEntry, LogKind, LogView, StatOverlay, StatSnapshot};
use eui_winit::{EuiApplication, FrameOutput, HostFrameStats, UiDebugMode};
use input::{InputConfig, InputFrame};
use math::{UiMesh, Vec2};

use crate::stats::StatController;
use crate::workspace::{WorkspaceIds, build_workspace};

struct TaskAnimation {
    id: u64,
    progress: f32,
}

const UI_MESH_EXPORT_COMMAND: &str = "ui.export_obj";
const DEFAULT_UI_MESH_EXPORT_PATH: &str = "exports/ui/current-ui.obj";
const UI_GLTF_EXPORT_COMMAND: &str = "ui.export_gltf";
const DEFAULT_UI_GLTF_EXPORT_PATH: &str = "exports/ui/current-ui.gltf";

struct UiMeshExportRequest {
    line: String,
    path: PathBuf,
}

pub struct CellEuiConsole {
    runtime: UiRuntime,
    root_size: WidgetId,
    ids: WorkspaceIds,
    control: ControlService,
    session: ConsoleSession,
    principal: Principal,
    tree_entries: HashMap<TreeNodeId, String>,
    selected_entry: Option<String>,
    suggestion_names: Vec<String>,
    selected_suggestion: usize,
    filter_query: String,
    tasks: Vec<TaskAnimation>,
    stable_command_text: String,
    pending_clipboard_text: Option<String>,
    pending_ui_mesh_export: Option<UiMeshExportRequest>,
    pending_ui_gltf_export: Option<UiMeshExportRequest>,
    stats: StatController,
}

impl CellEuiConsole {
    fn new() -> anyhow::Result<Self> {
        let control = demo_control_service()?;
        let principal = Principal::local("cell-eui-console", Permission::Admin);
        let entries = control.registry().entries();
        let (tree, tree_entries, initial_selection) = build_namespace_tree(&entries);
        let initial_name = initial_selection.as_ref().map(|(_, name)| name.clone());
        let initial_snapshot = initial_name
            .as_deref()
            .and_then(|name| control.registry().variable(name).ok());
        let inspector = initial_snapshot
            .as_ref()
            .map(inspector_for)
            .unwrap_or_else(|| Inspector::new("变量详情"));
        let (workspace, ids) = build_workspace(tree, inspector);

        let mut root_size = SizeBox::new().with_child(workspace);
        root_size.set_padding(Vec2::ZERO);
        root_size.set_width(Some(1440.0));
        root_size.set_height(Some(900.0));
        let root_size_id = root_size.id();
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        root.push(root_size);
        let runtime = UiRuntime::new(UiScene::new(root));

        let mut app = Self {
            runtime,
            root_size: root_size_id,
            ids,
            control,
            session: ConsoleSession::default(),
            principal,
            tree_entries,
            selected_entry: initial_name,
            suggestion_names: Vec::new(),
            selected_suggestion: 0,
            filter_query: String::new(),
            tasks: Vec::new(),
            stable_command_text: String::new(),
            pending_clipboard_text: None,
            pending_ui_mesh_export: None,
            pending_ui_gltf_export: None,
            stats: StatController::default(),
        };

        if let Some((node, _)) = initial_selection
            && let Some(tree) = app.widget_mut::<TreeView>(app.ids.namespace_tree)
        {
            tree.set_selected(Some(node));
        }
        app.session
            .push_event("Cell Console 已连接 · cell_app (local)");
        for command in ["render.vsync", "render.fov 75", "describe app.fps_limit"] {
            app.submit(command.to_owned());
        }
        app.set_command_text("render.fo");
        app.refresh_suggestions();
        app.sync_output();
        Ok(app)
    }

    fn widget_mut<T: Widget + 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        self.runtime
            .scene_mut()
            .widget_mut(id)?
            .as_any_mut()
            .downcast_mut::<T>()
    }

    fn widget<T: Widget + 'static>(&self, id: WidgetId) -> Option<&T> {
        self.runtime
            .scene()
            .widget(id)?
            .as_any()
            .downcast_ref::<T>()
    }

    fn command_text(&self) -> String {
        self.widget::<TextInput>(self.active_command_id())
            .map(|input| input.text().to_owned())
            .unwrap_or_default()
    }

    fn set_command_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        for id in [self.ids.command, self.ids.popup_command] {
            if let Some(input) = self.widget_mut::<TextInput>(id) {
                input.set_text(text.clone());
                input.clear_error();
            }
        }
        self.stable_command_text = text;
    }

    fn popup_open(&self) -> bool {
        self.widget::<Modal>(self.ids.popup)
            .is_some_and(Modal::is_visible)
    }

    fn active_command_id(&self) -> WidgetId {
        if self.popup_open() {
            self.ids.popup_command
        } else {
            self.ids.command
        }
    }

    fn set_popup_open(&mut self, open: bool) -> bool {
        let text = self.command_text();
        let Some(popup) = self.widget_mut::<Modal>(self.ids.popup) else {
            return false;
        };
        if popup.is_visible() == open {
            return false;
        }
        popup.set_visible(open);
        self.set_command_text(text);
        self.refresh_suggestions();
        self.runtime.focus_widget(self.active_command_id());
        true
    }

    fn toggle_popup(&mut self) -> bool {
        self.set_popup_open(!self.popup_open())
    }

    fn restore_command_before_shortcut(&mut self) {
        self.set_command_text(self.stable_command_text.clone());
    }

    fn submit(&mut self, line: String) -> bool {
        let line = line.trim().to_owned();
        if line.is_empty() {
            return false;
        }
        if let Some(request) = parse_ui_mesh_export_request(&line) {
            match request {
                Ok(request) if self.pending_ui_mesh_export.is_none() => {
                    self.pending_ui_mesh_export = Some(request);
                }
                Ok(_) => {
                    self.session.record_frontend_command(
                        line,
                        Err("已有 UI Mesh 导出请求等待当前帧完成".to_owned()),
                    );
                    self.sync_output();
                }
                Err(error) => {
                    self.session.record_frontend_command(line, Err(error));
                    self.sync_output();
                }
            }
            self.set_command_text("");
            self.refresh_suggestions();
            return true;
        }
        if let Some(request) = parse_ui_gltf_export_request(&line) {
            match request {
                Ok(request) if self.pending_ui_gltf_export.is_none() => {
                    self.pending_ui_gltf_export = Some(request);
                }
                Ok(_) => {
                    self.session.record_frontend_command(
                        line,
                        Err("已有 UI glTF 导出请求等待当前帧完成".to_owned()),
                    );
                    self.sync_output();
                }
                Err(error) => {
                    self.session.record_frontend_command(line, Err(error));
                    self.sync_output();
                }
            }
            self.set_command_text("");
            self.refresh_suggestions();
            return true;
        }
        if let Some(outcome) = self.stats.execute(&line) {
            self.session.record_frontend_command(line, outcome);
            self.sync_stat_overlay();
            self.set_command_text("");
            self.refresh_suggestions();
            self.sync_output();
            return true;
        }
        let response = self
            .session
            .submit_local(&mut self.control, self.principal.clone(), line);
        if let ControlPayload::Command(output) = &response.payload
            && let CommandState::Accepted { task_id } = output.state
        {
            self.tasks.push(TaskAnimation {
                id: task_id,
                progress: 0.0,
            });
        }
        self.drain_control_events();
        self.set_command_text("");
        self.refresh_suggestions();
        self.sync_output();
        true
    }

    fn drain_control_events(&mut self) -> bool {
        let events = self.control.drain_events().collect::<Vec<_>>();
        let mut changed = false;
        for event in events {
            if matches!(
                &event.kind,
                ControlEventKind::VariableChanged(change) if is_stat_metric(&change.name)
            ) {
                continue;
            }
            if matches!(
                &event.kind,
                ControlEventKind::Response(response)
                    if matches!(response.payload, ControlPayload::Entries(_))
            ) {
                continue;
            }
            changed |= self.session.ingest_event(&event);
        }
        changed
    }

    fn sync_stat_overlay(&mut self) -> bool {
        let active = self.stats.active();
        let snapshot = self.stats.snapshot();
        if let Some(overlay) = self.widget_mut::<StatOverlay>(self.ids.stat_overlay) {
            overlay.set_stats(active, snapshot);
            true
        } else {
            false
        }
    }

    fn publish_runtime_stats(&mut self, snapshot: StatSnapshot) {
        let counters = [
            ("render.draw_calls.total", snapshot.ui_draw_calls),
            ("render.draw_calls.ui", snapshot.ui_draw_calls),
            (
                "render.triangles.submitted",
                snapshot.ui_submitted_triangles,
            ),
            ("ui.mesh.vertices", snapshot.ui_vertices),
            ("ui.mesh.indices", snapshot.ui_indices),
            ("ui.mesh.primitive_ranges", snapshot.ui_primitive_ranges),
        ];
        let _ = self.control.publish_observed("perf.fps", snapshot.fps);
        let _ = self
            .control
            .publish_observed("perf.frame_interval_ms", snapshot.frame_interval_ms);
        let _ = self
            .control
            .publish_observed("perf.cpu_frame_ms", snapshot.cpu_frame_ms);
        for (name, value) in counters {
            let value = i64::try_from(value).unwrap_or(i64::MAX);
            let _ = self.control.publish_observed(name, value);
        }
        self.drain_control_events();
        if let Some(selected) = self.selected_entry.clone()
            && is_stat_metric(&selected)
        {
            self.select_entry(selected);
        }
    }

    fn refresh_suggestions(&mut self) -> bool {
        let command = self.command_text();
        let prefix = command.split_whitespace().next().unwrap_or("");
        let entries = if prefix.is_empty() || command.chars().any(char::is_whitespace) {
            Vec::new()
        } else {
            self.session.complete_local(
                &mut self.control,
                self.principal.clone(),
                prefix.to_owned(),
            )
        };
        self.drain_control_events();

        let mut suggestions = frontend_suggestions(&command);
        suggestions.extend(entries.iter().map(|entry| {
            let secondary = match entry {
                EntrySnapshot::Variable(variable) => {
                    format!("{} · {}", variable.spec.kind(), variable.spec.description)
                }
                EntrySnapshot::Command(command) => {
                    format!("命令 · {}", command.description)
                }
            };
            (entry.name().to_owned(), secondary)
        }));
        suggestions.sort_by(|left, right| left.0.cmp(&right.0));
        suggestions.dedup_by(|left, right| left.0 == right.0);
        suggestions.truncate(3);

        self.suggestion_names = suggestions.iter().map(|(name, _)| name.clone()).collect();
        self.selected_suggestion = self
            .selected_suggestion
            .min(self.suggestion_names.len().saturating_sub(1));

        let selected_index = self.selected_suggestion;
        for list_id in [self.ids.suggestions, self.ids.popup_suggestions] {
            if let Some(list) = self.widget_mut::<ListView>(list_id) {
                list.clear_items();
                let mut selected = None;
                for (index, (name, secondary)) in suggestions.iter().enumerate() {
                    let id =
                        list.add_item(ListItem::new(name).with_key(name).with_secondary(secondary));
                    if index == selected_index {
                        selected = Some(id);
                    }
                }
                list.set_selected(selected);
            }
        }
        true
    }

    fn move_suggestion(&mut self, delta: isize) -> bool {
        if self.suggestion_names.is_empty() {
            let history = if delta < 0 {
                self.session.previous_input()
            } else {
                self.session.next_input()
            };
            if let Some(history) = history {
                self.set_command_text(history);
                self.refresh_suggestions();
                return true;
            }
            return false;
        }
        let len = self.suggestion_names.len() as isize;
        self.selected_suggestion =
            (self.selected_suggestion as isize + delta).rem_euclid(len) as usize;
        self.refresh_suggestions()
    }

    fn accept_suggestion(&mut self) -> bool {
        let Some(name) = self.suggestion_names.get(self.selected_suggestion).cloned() else {
            return false;
        };
        self.set_command_text(name);
        self.runtime.focus_widget(self.active_command_id());
        self.refresh_suggestions();
        true
    }

    fn sync_output(&mut self) -> bool {
        let rows = self
            .session
            .output()
            .map(|line| {
                LogEntry::new(
                    line.sequence,
                    match line.kind {
                        ConsoleLineKind::Input => LogKind::Command,
                        ConsoleLineKind::Success => LogKind::Success,
                        ConsoleLineKind::Pending => LogKind::Pending,
                        ConsoleLineKind::Error => LogKind::Error,
                        ConsoleLineKind::Event => LogKind::Info,
                    },
                    line.text.clone(),
                )
                .with_progress(line.progress)
            })
            .collect::<Vec<_>>();
        let query = self.filter_query.clone();
        if let Some(output) = self.widget_mut::<LogView>(self.ids.output_view) {
            output.set_rows(rows);
            output.set_filter(query, Vec::new());
        }
        true
    }

    fn sync_output_viewport(&mut self) -> bool {
        let viewport = self
            .widget::<ScrollView>(self.ids.output_scroll)
            .map(ScrollView::viewport_rect);
        if let (Some(viewport), Some(output)) =
            (viewport, self.widget_mut::<LogView>(self.ids.output_view))
        {
            output.set_viewport(viewport);
            true
        } else {
            false
        }
    }

    fn select_entry(&mut self, name: String) -> bool {
        let Ok(snapshot) = self.control.registry().variable(&name) else {
            return false;
        };
        self.selected_entry = Some(name);
        let next = inspector_categories(&snapshot);
        if let Some(inspector) = self.widget_mut::<Inspector>(self.ids.inspector) {
            inspector.set_subtitle(snapshot.spec.description.clone());
            inspector.set_categories(next);
        }
        true
    }

    fn apply_inspector_value(&mut self, key: &str, value: &InspectorValue) -> bool {
        if key != "value" {
            return false;
        }
        let Some(name) = self.selected_entry.clone() else {
            return false;
        };
        let Ok(snapshot) = self.control.registry().variable(&name) else {
            return false;
        };
        if snapshot.spec.flags.read_only {
            return false;
        }
        let raw = match value {
            InspectorValue::Text(value) => value.clone(),
            InspectorValue::Number(value) => value.to_string(),
            InspectorValue::Boolean(value) => value.to_string(),
            InspectorValue::Choice { selected, options } => options
                .get(*selected)
                .cloned()
                .or_else(|| snapshot.spec.constraints.choices.get(*selected).cloned())
                .unwrap_or_default(),
            InspectorValue::ReadOnly(_)
            | InspectorValue::Vector2(_)
            | InspectorValue::Vector3(_) => return false,
        };
        let response = self.control.request(
            self.principal.clone(),
            self.session.target().to_owned(),
            ControlOperation::Set {
                name: name.clone(),
                value: raw,
                source: ValueSource::Session,
            },
        );
        self.session.ingest_response(&response);
        self.drain_control_events();
        if response.status == ControlStatus::Succeeded {
            self.select_entry(name);
        }
        self.sync_output();
        true
    }

    fn update_tasks(&mut self, delta: f32) -> bool {
        if self.tasks.is_empty() {
            return false;
        }
        let mut completed = Vec::new();
        for task in &mut self.tasks {
            task.progress = (task.progress + delta * 0.42).min(1.0);
            self.control.report_task_progress(
                task.id,
                task.progress,
                format!("正在编译着色器 · {:.0}%", task.progress * 100.0),
            );
            if task.progress >= 1.0 {
                self.control
                    .complete_task(task.id, Ok("着色器编译完成".to_owned()));
                completed.push(task.id);
            }
        }
        self.tasks.retain(|task| !completed.contains(&task.id));
        self.drain_control_events();
        self.sync_output();
        true
    }
}

impl EuiApplication for CellEuiConsole {
    fn init() -> Self {
        Self::new().expect("Cell EUI Console demo controls must be valid")
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn input_config() -> InputConfig {
        InputConfig::from_ron_str(
            r#"(
                contexts: [(
                    name: "cell-console",
                    priority: 100,
                    enabled: true,
                    actions: [
                        (name: "focus-console", consume: true, bindings: [(type: "keyboard", key: "Backquote")]),
                        (name: "close-console-popup", consume: true, bindings: [(type: "keyboard", key: "Escape")]),
                        (name: "history-previous", consume: true, bindings: [(type: "keyboard", key: "ArrowUp")]),
                        (name: "history-next", consume: true, bindings: [(type: "keyboard", key: "ArrowDown")]),
                        (name: "accept-completion", consume: true, bindings: [(type: "keyboard", key: "Tab")]),
                    ],
                )],
            )"#,
        )
        .expect("console input config must remain valid")
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        if input.just_triggered("focus-console") {
            self.restore_command_before_shortcut();
            self.toggle_popup();
        }
        if self.popup_open() && input.just_triggered("close-console-popup") {
            self.set_popup_open(false);
        }
        let command_focused =
            self.runtime.scene().focused_widget() == Some(self.active_command_id());
        let output_focused = self.runtime.scene().focused_widget() == Some(self.ids.output_view);
        if output_focused
            && input.ui().select_all_requested()
            && let Some(output) = self.widget_mut::<LogView>(self.ids.output_view)
        {
            output.select_all();
        }
        if output_focused && input.ui().copy_requested() {
            self.pending_clipboard_text = self
                .widget::<LogView>(self.ids.output_view)
                .and_then(LogView::selected_text);
        }
        if command_focused && input.just_triggered("history-previous") {
            self.move_suggestion(-1);
        }
        if command_focused && input.just_triggered("history-next") {
            self.move_suggestion(1);
        }
        if command_focused && input.just_triggered("accept-completion") {
            self.accept_suggestion();
        }
        self.update_tasks(input.ui().delta_seconds());
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        if let Some(snapshot) = self.stats.observe(stats) {
            self.publish_runtime_stats(snapshot);
            self.sync_stat_overlay();
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        !self.tasks.is_empty() || self.stats.active().any()
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        match self.control.registry().variable("render.force_wireframe") {
            Ok(snapshot) if snapshot.value == ControlValue::Bool(true) => UiDebugMode::Wireframe,
            _ => UiDebugMode::Normal,
        }
    }

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.pending_clipboard_text.take()
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        if let Some(root) = self.widget_mut::<SizeBox>(self.root_size) {
            root.set_width(Some(size.x));
            root.set_height(Some(size.y));
        }
        self.runtime.update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = false;
        let command_events = frame
            .text_input_events
            .iter()
            .filter(|(id, _)| [self.ids.command, self.ids.popup_command].contains(id))
            .map(|(_, event)| event.clone())
            .collect::<Vec<_>>();
        for event in command_events {
            if event.changed {
                let text = self.command_text();
                self.set_command_text(text);
                changed |= self.refresh_suggestions();
            }
            if event.submitted {
                changed |= self.submit(self.command_text());
            }
        }

        if frame
            .text_input_events
            .iter()
            .any(|(id, event)| *id == self.ids.filter && event.changed)
        {
            self.filter_query = self
                .widget::<TextInput>(self.ids.filter)
                .map(|input| input.text().to_owned())
                .unwrap_or_default();
            changed |= self.sync_output();
        }

        for (id, event) in &frame.button_events {
            if !matches!(event, ButtonEvent::Clicked) {
                continue;
            }
            if [self.ids.execute, self.ids.popup_execute].contains(id) {
                changed |= self.submit(self.command_text());
            } else if *id == self.ids.clear {
                self.session.clear_output();
                changed |= self.sync_output();
            }
        }

        for (id, event) in &frame.list_events {
            if [self.ids.suggestions, self.ids.popup_suggestions].contains(id)
                && event.selection_changed
                && let Some(selected) = event.selected
                && let Some((index, item)) = self
                    .widget::<ListView>(*id)
                    .and_then(|list| {
                        list.items()
                            .iter()
                            .enumerate()
                            .find(|(_, item)| item.id == selected)
                    })
                    .map(|(index, item)| (index, item.key.clone()))
            {
                self.selected_suggestion = index;
                self.set_command_text(item);
                changed |= self.refresh_suggestions();
            }
        }

        if frame
            .modal_events
            .iter()
            .any(|(id, event)| *id == self.ids.popup && *event == ModalEvent::Dismissed)
        {
            self.runtime.focus_widget(self.ids.command);
            changed = true;
        }

        for (id, event) in &frame.tree_events {
            if *id == self.ids.namespace_tree
                && event.selection_changed
                && let Some(selected) = event.selected
                && let Some(name) = self.tree_entries.get(&selected).cloned()
            {
                changed |= self.select_entry(name);
            }
        }

        let inspector_events = frame
            .inspector_events
            .iter()
            .filter(|(id, _)| *id == self.ids.inspector)
            .flat_map(|(_, response)| response.events.clone())
            .collect::<Vec<_>>();
        for event in inspector_events {
            if let InspectorEvent::ValueChanged { key, value } = event {
                changed |= self.apply_inspector_value(&key, &value);
            }
        }

        changed |= self.sync_output_viewport();
        let mut mesh_changed = changed || frame.mesh_changed;
        let mut mesh: UiMesh = if changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        };
        if let Some(request) = self.pending_ui_mesh_export.take() {
            let outcome = export_ui_mesh(&mesh, &request.path);
            self.session.record_frontend_command(request.line, outcome);
            self.sync_output();
            mesh = self.runtime.render(size);
            mesh_changed = true;
        }
        if let Some(request) = self.pending_ui_gltf_export.take() {
            let snapshot = self.runtime.scene_mut().mesh_snapshot(size);
            let outcome = export_ui_gltf(&snapshot, &request.path);
            self.session.record_frontend_command(request.line, outcome);
            self.sync_output();
            mesh = self.runtime.render(size);
            mesh_changed = true;
        }
        FrameOutput::new(mesh, mesh_changed)
    }
}

fn parse_ui_mesh_export_request(line: &str) -> Option<Result<UiMeshExportRequest, String>> {
    if line.split_whitespace().next()? != UI_MESH_EXPORT_COMMAND {
        return None;
    }
    let mut arguments = match split_args(line) {
        Ok(arguments) => arguments,
        Err(error) => return Some(Err(error.to_string())),
    };
    arguments.remove(0);
    if arguments.len() > 1 {
        return Some(Err(format!("用法：{UI_MESH_EXPORT_COMMAND} [path.obj]")));
    }
    let path = arguments
        .pop()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_UI_MESH_EXPORT_PATH));
    let path = match normalize_obj_path(path) {
        Ok(path) => path,
        Err(error) => return Some(Err(error)),
    };
    Some(Ok(UiMeshExportRequest {
        line: line.to_owned(),
        path,
    }))
}

fn parse_ui_gltf_export_request(line: &str) -> Option<Result<UiMeshExportRequest, String>> {
    if line.split_whitespace().next()? != UI_GLTF_EXPORT_COMMAND {
        return None;
    }
    let mut arguments = match split_args(line) {
        Ok(arguments) => arguments,
        Err(error) => return Some(Err(error.to_string())),
    };
    arguments.remove(0);
    if arguments.len() > 1 {
        return Some(Err(format!("用法：{UI_GLTF_EXPORT_COMMAND} [path.gltf]")));
    }
    let path = arguments
        .pop()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_UI_GLTF_EXPORT_PATH));
    let path = match normalize_export_path(path, "gltf", "UI glTF") {
        Ok(path) => path,
        Err(error) => return Some(Err(error)),
    };
    Some(Ok(UiMeshExportRequest {
        line: line.to_owned(),
        path,
    }))
}

fn normalize_obj_path(mut path: PathBuf) -> Result<PathBuf, String> {
    normalize_export_path_inner(&mut path, "obj", "UI Mesh")?;
    absolute_export_path(path)
}

fn normalize_export_path(
    mut path: PathBuf,
    extension: &str,
    label: &str,
) -> Result<PathBuf, String> {
    normalize_export_path_inner(&mut path, extension, label)?;
    absolute_export_path(path)
}

fn normalize_export_path_inner(
    path: &mut PathBuf,
    extension: &str,
    label: &str,
) -> Result<(), String> {
    match path.extension().and_then(|extension| extension.to_str()) {
        None => {
            path.set_extension(extension);
        }
        Some(actual) if actual.eq_ignore_ascii_case(extension) => {}
        Some(_) => return Err(format!("{label} 导出路径必须使用 .{extension} 扩展名")),
    }
    Ok(())
}

fn absolute_export_path(path: PathBuf) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path)
    } else {
        std::env::current_dir()
            .map(|directory| directory.join(path))
            .map_err(|error| format!("无法解析 UI Mesh 导出目录：{error}"))
    }
}

fn export_ui_mesh(mesh: &UiMesh, path: &Path) -> Result<String, String> {
    mesh.write_obj(path)
        .map_err(|error| format!("UI Mesh OBJ 导出失败：{error}"))?;
    let vertex_count = mesh.vertices.len() + mesh.glyphs.len() * 4;
    let triangle_count = mesh.indices.len() / 3 + mesh.glyphs.len() * 2;
    Ok(format!(
        "UI Mesh OBJ 已导出：{}（{} vertices，{} triangles，{} glyph quads）",
        path.display(),
        vertex_count,
        triangle_count,
        mesh.glyphs.len()
    ))
}

fn export_ui_gltf(snapshot: &UiMeshSnapshot, path: &Path) -> Result<String, String> {
    let exported = snapshot
        .write_gltf(path)
        .map_err(|error| format!("UI glTF 导出失败：{error}"))?;
    Ok(format!(
        "UI glTF 已导出：{}（{} nodes，{} meshes，贴图与 .bin 位于同目录）",
        exported.gltf_path.display(),
        exported.node_count,
        exported.mesh_count
    ))
}

fn demo_control_service() -> anyhow::Result<ControlService> {
    let mut service = ControlService::default();
    service.registry_mut().register_variable(
        VariableSpec::new("render.vsync", true)
            .with_description("等待垂直同步后提交画面")
            .with_persistence(Persistence::Project),
    )?;
    service.registry_mut().register_variable(
        VariableSpec::new("render.fov", 60.0_f64)
            .with_description("活动相机的水平视野角度")
            .with_constraints(ValueConstraints::numeric_range(40.0, 120.0))
            .with_persistence(Persistence::Project),
    )?;
    service.registry_mut().register_variable(
        VariableSpec::new("render.force_wireframe", false)
            .with_description("强制使用线框方式绘制场景"),
    )?;
    service.registry_mut().register_variable(
        VariableSpec::observed("app.fps_limit", 60_i64)
            .with_description("当前 EUI Host 的固定前台目标帧率"),
    )?;
    service.registry_mut().register_variable(
        VariableSpec::observed("app.build", env!("CARGO_PKG_VERSION"))
            .with_description("当前 Console 演示程序版本"),
    )?;
    service.registry_mut().register_variable(
        VariableSpec::new("ui.scale", 1.0_f64)
            .with_description("EUI 逻辑缩放比例")
            .with_constraints(ValueConstraints::numeric_range(0.75, 2.0))
            .with_persistence(Persistence::User),
    )?;
    service.registry_mut().register_variable(
        VariableSpec::new("console.log_level", "info")
            .with_description("Console 展示的最低日志级别")
            .with_constraints(ValueConstraints::choices([
                "trace", "debug", "info", "warn", "error",
            ]))
            .with_persistence(Persistence::User),
    )?;
    service.registry_mut().register_variable(
        VariableSpec::observed("blueprint.state", "running")
            .with_description("当前蓝图运行实例状态"),
    )?;
    for (name, description) in [
        ("perf.fps", "基于相邻重绘间隔滑动平均得到的实时 FPS"),
        ("perf.frame_interval_ms", "相邻两次重绘开始之间的平均毫秒数"),
        ("perf.cpu_frame_ms", "EUI Host 当前帧的 CPU 工作毫秒数"),
    ] {
        service.registry_mut().register_variable(
            VariableSpec::observed(name, 0.0_f64).with_description(description),
        )?;
    }
    for (name, description) in [
        (
            "render.draw_calls.total",
            "当前 Arena 一帧提交的总 Draw Call",
        ),
        (
            "render.draw_calls.ui",
            "当前 Arena 一帧提交的 EUI Draw Call",
        ),
        (
            "render.triangles.submitted",
            "当前 Arena 一帧提交的 EUI 三角形数",
        ),
        ("ui.mesh.vertices", "当前 EUI GPU Mesh 顶点数"),
        ("ui.mesh.indices", "当前 EUI GPU Mesh 索引数"),
        ("ui.mesh.primitive_ranges", "当前 EUI Mesh primitive 区段数"),
    ] {
        service
            .registry_mut()
            .register_variable(VariableSpec::observed(name, 0_i64).with_description(description))?;
    }

    service.registry_mut().register_command(
        CommandSpec::new("console.echo")
            .with_description("将文字写入结构化 Console 输出")
            .with_argument(ArgumentSpec::variadic("text", ValueKind::Text)),
        |invocation| {
            Ok(CommandOutput::completed(
                invocation
                    .arguments
                    .iter()
                    .map(ControlValue::display_text)
                    .collect::<Vec<_>>()
                    .join(" "),
            ))
        },
    )?;
    let next_task = Arc::new(AtomicU64::new(1));
    service.registry_mut().register_command(
        CommandSpec::new("render.reload_shaders")
            .with_description("重新编译并热替换所有着色器")
            .with_flags(EntryFlags::default().developer_only()),
        move |_| {
            let task_id = next_task.fetch_add(1, Ordering::Relaxed);
            Ok(CommandOutput::accepted(task_id, "着色器编译任务已接受"))
        },
    )?;
    Ok(service)
}

fn is_stat_metric(name: &str) -> bool {
    name.starts_with("perf.")
        || name.starts_with("render.draw_calls.")
        || name == "render.triangles.submitted"
        || name.starts_with("ui.mesh.")
}

fn frontend_suggestions(command: &str) -> Vec<(String, String)> {
    let mut suggestions = stat_suggestions(command);
    let normalized = command.trim_start().to_ascii_lowercase();
    if !normalized.contains(char::is_whitespace)
        && UI_MESH_EXPORT_COMMAND.starts_with(normalized.as_str())
    {
        suggestions.push((
            UI_MESH_EXPORT_COMMAND.to_owned(),
            "将当前帧 EUI Mesh 导出为 Blender 可读取的 OBJ".to_owned(),
        ));
    }
    if !normalized.contains(char::is_whitespace)
        && UI_GLTF_EXPORT_COMMAND.starts_with(normalized.as_str())
    {
        suggestions.push((
            UI_GLTF_EXPORT_COMMAND.to_owned(),
            "按控件层级导出 Mesh、UV 与贴图为 glTF".to_owned(),
        ));
    }
    suggestions
}

fn stat_suggestions(command: &str) -> Vec<(String, String)> {
    let command = command.trim_start();
    let normalized = command.to_ascii_lowercase();
    if !normalized.contains(char::is_whitespace) {
        return if "stat".starts_with(normalized.as_str()) {
            vec![("stat".to_owned(), "本地性能统计面板".to_owned())]
        } else {
            Vec::new()
        };
    }
    if !normalized.starts_with("stat ") {
        return Vec::new();
    }
    [
        ("stat fps", "切换 FPS 与帧耗时"),
        ("stat drawcalls", "切换真实 EUI Draw Call 与 Mesh 统计"),
        ("stat scene", "检查场景资源 Provider 状态"),
        ("stat all", "开启全部可用统计分组"),
        ("stat none", "关闭全部统计分组"),
    ]
    .into_iter()
    .filter(|(name, _)| name.starts_with(normalized.as_str()))
    .map(|(name, description)| (name.to_owned(), description.to_owned()))
    .collect()
}

fn build_namespace_tree(
    entries: &[EntrySnapshot],
) -> (
    TreeView,
    HashMap<TreeNodeId, String>,
    Option<(TreeNodeId, String)>,
) {
    let mut grouped = BTreeMap::<String, Vec<&EntrySnapshot>>::new();
    for entry in entries {
        let namespace = entry.name().split('.').next().unwrap_or("other");
        grouped.entry(namespace.to_owned()).or_default().push(entry);
    }
    let mut tree = TreeView::new();
    let mut mapping = HashMap::new();
    let mut initial = None;
    for (namespace, entries) in grouped {
        let mut root = TreeNode::new(namespace);
        for entry in entries {
            let mut child = TreeNode::new(entry.name());
            if matches!(entry, EntrySnapshot::Command(_)) {
                child.enabled = false;
            }
            let id = child.id;
            if entry.name() == "render.fov" {
                initial = Some((id, entry.name().to_owned()));
            }
            if matches!(entry, EntrySnapshot::Variable(_)) {
                mapping.insert(id, entry.name().to_owned());
            }
            root.add_child(child);
        }
        tree.add_root(root);
    }
    (tree, mapping, initial)
}

fn inspector_for(snapshot: &VariableSnapshot) -> Inspector {
    let mut inspector = Inspector::new(snapshot.spec.name.clone());
    inspector.set_subtitle(snapshot.spec.description.clone());
    inspector.set_categories(inspector_categories(snapshot));
    inspector
}

fn inspector_categories(snapshot: &VariableSnapshot) -> Vec<InspectorCategory> {
    let value = if snapshot.spec.flags.read_only {
        InspectorValue::ReadOnly(snapshot.value.display_text())
    } else {
        match &snapshot.value {
            ControlValue::Bool(value) => InspectorValue::Boolean(*value),
            ControlValue::Integer(value) => InspectorValue::Number(*value as f64),
            ControlValue::Float(value) => InspectorValue::Number(*value),
            ControlValue::Text(value) if !snapshot.spec.constraints.choices.is_empty() => {
                let options = snapshot.spec.constraints.choices.clone();
                let selected = options
                    .iter()
                    .position(|option| option == value)
                    .unwrap_or(0);
                InspectorValue::Choice { selected, options }
            }
            ControlValue::Text(value) => InspectorValue::Text(value.clone()),
        }
    };
    let value_property = InspectorProperty::new("value", "有效值", value)
        .with_range(snapshot.spec.constraints.min, snapshot.spec.constraints.max)
        .with_step(if snapshot.spec.kind() == ValueKind::Float {
            0.1
        } else {
            1.0
        });
    vec![
        InspectorCategory::new("value", "值").with_property(value_property),
        InspectorCategory::new("metadata", "元数据")
            .with_property(InspectorProperty::new(
                "type",
                "类型",
                InspectorValue::ReadOnly(snapshot.spec.kind().to_string()),
            ))
            .with_property(InspectorProperty::new(
                "source",
                "来源层",
                InspectorValue::ReadOnly(format!("{:?}", snapshot.source)),
            ))
            .with_property(InspectorProperty::new(
                "permission",
                "权限",
                InspectorValue::ReadOnly(format!("{:?}", snapshot.spec.write_permission)),
            ))
            .with_property(InspectorProperty::new(
                "persistence",
                "持久化",
                InspectorValue::ReadOnly(format!("{:?}", snapshot.spec.persistence)),
            )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_registry_builds_variable_navigation_and_inspector() {
        let service = demo_control_service().unwrap();
        let entries = service.registry().entries();
        let (_tree, mapping, initial) = build_namespace_tree(&entries);
        let (_, name) = initial.expect("render.fov should be selected initially");
        let snapshot = service.registry().variable(&name).unwrap();

        assert!(mapping.values().any(|name| name == "render.fov"));
        assert_eq!(inspector_categories(&snapshot).len(), 2);
    }

    #[test]
    fn app_projects_seed_commands_into_visible_workspace_widgets() {
        let app = CellEuiConsole::new().unwrap();

        assert_eq!(app.command_text(), "render.fo");
        assert!(app.session.output().count() >= 7);
        assert!(
            app.widget::<LogView>(app.ids.output_view)
                .is_some_and(|output| output.filtered_count() >= 7)
        );
        assert!(
            app.widget::<ListView>(app.ids.suggestions)
                .is_some_and(|suggestions| !suggestions.items().is_empty())
        );
    }

    #[test]
    fn force_wireframe_variable_controls_the_desktop_ui_renderer() {
        let mut app = CellEuiConsole::new().unwrap();
        assert_eq!(app.ui_debug_mode(), UiDebugMode::Normal);

        assert!(app.submit("render.force_wireframe true".to_owned()));
        assert_eq!(app.ui_debug_mode(), UiDebugMode::Wireframe);

        assert!(app.submit("render.force_wireframe false".to_owned()));
        assert_eq!(app.ui_debug_mode(), UiDebugMode::Normal);
    }

    #[test]
    fn stat_command_is_local_and_drives_continuous_redraw() {
        let mut app = CellEuiConsole::new().unwrap();
        assert!(!app.needs_continuous_redraw());

        assert!(app.submit("stat fps on".to_owned()));
        assert!(app.needs_continuous_redraw());
        assert_eq!(app.session.previous_input().as_deref(), Some("stat fps on"));

        assert!(app.submit("stat none".to_owned()));
        assert!(!app.needs_continuous_redraw());
    }

    #[test]
    fn stat_completion_includes_groups_without_registering_core_commands() {
        let suggestions = stat_suggestions("stat d");
        assert_eq!(suggestions[0].0, "stat drawcalls");
        let service = demo_control_service().unwrap();
        assert!(service.registry().entry("stat").is_none());
    }

    #[test]
    fn ui_mesh_export_command_is_frontend_owned_and_accepts_quoted_paths() {
        let request =
            parse_ui_mesh_export_request("ui.export_obj \"exports/topology checks/current frame\"")
                .expect("command should be recognized")
                .expect("quoted path should be valid");
        assert!(request.path.is_absolute());
        assert!(
            request
                .path
                .ends_with("exports/topology checks/current frame.obj")
        );

        let suggestions = frontend_suggestions("ui.exp");
        assert_eq!(suggestions[0].0, UI_MESH_EXPORT_COMMAND);
        let service = demo_control_service().unwrap();
        assert!(service.registry().entry(UI_MESH_EXPORT_COMMAND).is_none());
        assert!(
            parse_ui_mesh_export_request("ui.export_obj invalid.txt")
                .unwrap()
                .is_err()
        );

        let gltf =
            parse_ui_gltf_export_request("ui.export_gltf \"exports/topology checks/current ui\"")
                .expect("glTF command should be recognized")
                .expect("quoted glTF path should be valid");
        assert!(
            gltf.path
                .ends_with("exports/topology checks/current ui.gltf")
        );
        assert!(service.registry().entry(UI_GLTF_EXPORT_COMMAND).is_none());
    }

    #[test]
    fn ui_mesh_export_command_writes_the_current_frame_as_obj() {
        let mut app = CellEuiConsole::new().unwrap();
        let path = std::env::temp_dir().join(format!("cell-ui-mesh-{}.obj", uuid::Uuid::new_v4()));
        let command = format!("{UI_MESH_EXPORT_COMMAND} \"{}\"", path.display());

        assert!(app.submit(command));
        assert!(app.pending_ui_mesh_export.is_some());
        let size = Vec2::new(1440.0, 900.0);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        let output = app.process_frame(frame, size);

        assert!(output.mesh_changed);
        assert!(app.pending_ui_mesh_export.is_none());
        let obj = std::fs::read_to_string(&path).expect("OBJ should be written");
        assert!(obj.lines().any(|line| line.starts_with("v ")));
        assert!(obj.lines().any(|line| line.starts_with("f ")));
        assert!(
            app.session
                .output()
                .any(|line| line.text.contains(&path.display().to_string()))
        );
        std::fs::remove_file(path).expect("temporary OBJ should be removable");
    }

    #[test]
    fn ui_gltf_export_writes_widget_hierarchy_meshes_and_textures() {
        let mut app = CellEuiConsole::new().unwrap();
        let directory = std::env::temp_dir().join(format!("cell-ui-gltf-{}", uuid::Uuid::new_v4()));
        let path = directory.join("current-ui.gltf");
        let command = format!("{UI_GLTF_EXPORT_COMMAND} \"{}\"", path.display());

        assert!(app.submit(command));
        assert!(app.pending_ui_gltf_export.is_some());
        let size = Vec2::new(720.0, 450.0);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        let output = app.process_frame(frame, size);

        assert!(output.mesh_changed);
        assert!(app.pending_ui_gltf_export.is_none());
        let document = std::fs::read_to_string(&path).expect("glTF should be written");
        assert!(document.contains("Panel_"));
        assert!(document.contains("eui_has_mesh"));
        assert!(document.contains("TEXCOORD_1"));
        assert!(directory.join("current-ui.bin").is_file());
        assert!(directory.join("current-ui-baked.png").is_file());
        assert!(directory.join("current-ui-font-atlas.png").is_file());
        assert!(directory.join("current-ui-image-atlas.png").is_file());
        let imported = gltf::import(&path).expect("Blender-compatible glTF should import");
        assert!(!imported.0.nodes().collect::<Vec<_>>().is_empty());
        assert!(!imported.0.meshes().collect::<Vec<_>>().is_empty());
        std::fs::remove_dir_all(directory).expect("temporary glTF bundle should be removable");
    }

    #[test]
    fn host_frames_publish_real_metrics_without_flooding_console_output() {
        let mut app = CellEuiConsole::new().unwrap();
        app.submit("stat all".to_owned());
        let output_lines = app.session.output().count();
        let mut frame = HostFrameStats {
            frame_interval_ms: 1_000.0 / 60.0,
            cpu_frame_ms: 2.25,
            ..HostFrameStats::default()
        };
        frame.ui.draw_calls = 3;
        frame.ui.vertices = 1_200;
        frame.ui.indices = 1_800;
        frame.ui.primitive_ranges = 24;
        frame.ui.submitted_triangles = 600;

        for _ in 0..20 {
            app.observe_host_frame(frame);
        }

        let fps = app.control.registry().variable("perf.fps").unwrap();
        assert!(matches!(fps.value, ControlValue::Float(value) if (value - 60.0).abs() < 0.01));
        let draws = app
            .control
            .registry()
            .variable("render.draw_calls.ui")
            .unwrap();
        assert_eq!(draws.value, ControlValue::Integer(3));
        assert_eq!(app.session.output().count(), output_lines);
    }

    #[test]
    fn console_shortcut_target_is_a_modal_popup_with_shared_command_state() {
        let mut app = CellEuiConsole::new().unwrap();
        assert!(!app.popup_open());

        assert!(app.toggle_popup());
        assert!(app.popup_open());
        assert_eq!(app.command_text(), "render.fo");
        app.update(&eui::UiInputFrame::default(), Vec2::new(1440.0, 900.0));
        assert_eq!(
            app.runtime.scene().focused_widget(),
            Some(app.ids.popup_command)
        );
        assert!(
            app.widget::<ListView>(app.ids.popup_suggestions)
                .is_some_and(|suggestions| !suggestions.items().is_empty())
        );

        app.widget_mut::<TextInput>(app.ids.popup_command)
            .unwrap()
            .set_text("render.fo§");
        app.restore_command_before_shortcut();
        assert_eq!(app.command_text(), "render.fo");

        app.set_command_text("render.force_wireframe true");
        assert!(app.toggle_popup());
        assert!(!app.popup_open());
        assert_eq!(app.command_text(), "render.force_wireframe true");
    }

    #[test]
    fn large_console_output_exposes_and_moves_the_workspace_scrollbar() {
        let mut app = CellEuiConsole::new().unwrap();
        for index in 0..64 {
            app.session.push_event(format!("diagnostic row {index}"));
        }
        app.sync_output();
        app.update(&eui::UiInputFrame::default(), Vec2::new(1440.0, 900.0));

        let scroll = app
            .widget::<ScrollView>(app.ids.output_scroll)
            .expect("workspace output scroll view");
        assert!(scroll.vertical_scroll_range() > 0.0);
        assert_eq!(scroll.scroll_offset().y, 0.0);

        app.widget_mut::<ScrollView>(app.ids.output_scroll)
            .unwrap()
            .scroll_by(Vec2::new(0.0, 96.0));
        assert!(
            app.widget::<ScrollView>(app.ids.output_scroll)
                .unwrap()
                .scroll_offset()
                .y
                > 0.0
        );
    }
}
