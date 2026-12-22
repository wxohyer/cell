//! Read-only projections of real VM frames, cached Pins and retained diagnostics.
use super::debugger::{DebugAccess, DebugHostProof};
use super::*;
use ::blueprint::{
    DebugFrameSnapshot, DebugPinSite, DebugPinSnapshot, DebugPinState, DebugSnapshotLimits,
    DebugTraceRecord, DefinitionSourceKey, FrameId, InvocationScope, SourceLocation, Value,
    ValueType,
};
use blueprint_editor_frontend::debugger::{DebugSourceTarget, DebuggerIntent, redacted_value};
use blueprint_editor_frontend::debugger_inspection::{DebugInspectionModel, DebugValueRow};
use blueprint_editor_frontend::variable_inspection::debug_type_marker;
use eui::Widget;
use std::collections::BTreeMap;

const WATCH_LIMIT: usize = 64;
const ROW_LIMIT: usize = 128;
const HISTORY_LIMIT: usize = 32;
const CALL_LIMIT: usize = 64;
fn limits() -> DebugSnapshotLimits {
    DebugSnapshotLimits::default()
}
fn caption(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect()
}
pub(super) fn short_id(id: impl std::fmt::Display) -> String {
    id.to_string()
        .chars()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}
fn execution_limit_caption(message: &str) -> Option<&'static str> {
    use ::blueprint::ExecutionLimitFault;
    Some(match ExecutionLimitFault::from_message(message)? {
        ExecutionLimitFault::Depth => "调用深度达到上限，请检查递归退出条件",
        ExecutionLimitFault::Steps => "执行步数达到上限，请检查循环和递归退出条件",
    })
}
fn diagnostic_caption(message: &str) -> &'static str {
    if let Some(reason) = execution_limit_caption(message) {
        return reason;
    }
    let message = message.to_ascii_lowercase();
    if message.contains("must execute through flow before its data output is read") {
        "读取了未执行节点的输出，请检查执行线或改用 Get 读取变量"
    } else if message.contains("division by zero") || message.contains("divide by zero") {
        "除零故障"
    } else if message.contains("budget") || message.contains("limit") {
        "资源预算或执行限制触发"
    } else if message.contains("finite") {
        "数值不是有限数"
    } else if message.contains("type") || message.contains("cast") || message.contains("conversion")
    {
        "类型或转换失败"
    } else {
        "运行故障（原始诊断文本已隐藏）"
    }
}
fn type_name(ty: &ValueType) -> &'static str {
    match ty {
        ValueType::Int => "Integer",
        ValueType::Float => "Number",
        ValueType::Bool => "Boolean",
        ValueType::Str => "String",
        ValueType::Text => "Text",
        ValueType::Name => "Name",
        ValueType::Color => "Color",
        ValueType::Vector => "Vector",
        ValueType::None => "Null",
        ValueType::Handle => "Handle",
        ValueType::Resource => "Resource",
        ValueType::Bytes => "Bytes",
        ValueType::Object => "Object",
        ValueType::Any => "Any",
        ValueType::Typed(_) => "Typed",
    }
}
#[derive(Default)]
pub(super) struct SourceNames {
    definition: Option<blueprint_editor::DefinitionId>,
    events: BTreeMap<blueprint_editor::EventId, String>,
    graphs: BTreeMap<blueprint_editor::GraphId, String>,
    nodes: BTreeMap<(blueprint_editor::GraphId, blueprint_editor::NodeId), String>,
    ports: BTreeMap<blueprint_editor::PortId, String>,
    public_nodes: BTreeMap<
        (blueprint_editor::GraphId, blueprint_editor::NodeId),
        BTreeMap<blueprint_editor::PortId, String>,
    >,
    variables: BTreeMap<blueprint_editor::VariableId, String>,
    entries: BTreeMap<::blueprint::EntryKey, String>,
}
impl SourceNames {
    pub(super) fn from_definition(definition: blueprint_editor::BlueprintDefinition) -> Self {
        let mut names = Self {
            definition: Some(definition.id),
            ..Self::default()
        };
        for graph in definition.graphs {
            names.graphs.insert(graph.id, caption(&graph.name));
            for node in graph.data.nodes {
                if let blueprint_editor::NodeProperty::PublicInterface(property) = &node.property {
                    // A foreign PortId is meaningful only within this node's exact
                    // frozen import. Never merge imported names into local ports.
                    let ports = names.public_nodes.entry((graph.id, node.id)).or_default();
                    if let Some(import) = property
                        .import
                        .and_then(|id| definition.imports.iter().find(|import| import.id == id))
                    {
                        for port in import
                            .signature
                            .inputs
                            .iter()
                            .chain(&import.signature.outputs)
                        {
                            ports.insert(port.id, caption(&port.name));
                        }
                    }
                }
                names.nodes.insert(
                    (graph.id, node.id),
                    if node.title.is_empty() {
                        format!("{:?}", node.template)
                    } else {
                        caption(&node.title)
                    },
                );
            }
        }
        for variable in definition.variables {
            names.variables.insert(variable.id, caption(&variable.name));
        }
        for event in definition.events {
            names.events.insert(event.id, caption(&event.name));
        }
        for interface in definition.interfaces {
            let key = if interface.kind == blueprint_editor::InterfaceKind::Task {
                ::blueprint::EntryKey::Task(interface.id)
            } else {
                ::blueprint::EntryKey::Function(interface.id)
            };
            names.entries.insert(key, caption(&interface.name));
            for port in interface.inputs.into_iter().chain(interface.outputs) {
                names.ports.insert(port.id, caption(&port.name));
            }
        }
        names
    }
    fn node(&self, source: &SourceLocation) -> String {
        source
            .node
            .and_then(|node| self.nodes.get(&(source.graph, node)))
            .cloned()
            .unwrap_or_else(|| format!("节点 {}", source.node.map(short_id).unwrap_or_default()))
    }
    fn graph(&self, graph: blueprint_editor::GraphId) -> String {
        self.graphs
            .get(&graph)
            .cloned()
            .unwrap_or_else(|| format!("图 {}", short_id(graph)))
    }
    fn port_name(
        &self,
        source: Option<&SourceLocation>,
        port: blueprint_editor::PortId,
    ) -> Option<&String> {
        if let Some(source) = source {
            if self.definition != Some(source.owner.definition) {
                return None;
            }
            if let Some(ports) = source
                .node
                .and_then(|node| self.public_nodes.get(&(source.graph, node)))
            {
                return ports.get(&port);
            }
        }
        self.ports.get(&port)
    }
    pub(super) fn pin_name(&self, source: &SourceLocation, runtime_pin: &str) -> String {
        source
            .port
            .or_else(|| runtime_pin.parse().ok())
            .map(|port| {
                self.port_name(Some(source), port)
                    .cloned()
                    .unwrap_or_else(|| format!("端口 {}", short_id(port)))
            })
            .unwrap_or_else(|| caption(runtime_pin))
    }
    pub(super) fn temporary_name(&self, name: &str, source: Option<&SourceLocation>) -> String {
        let (prefix, pin) = name
            .strip_prefix("output.")
            .map(|pin| ("output.", pin))
            .unwrap_or(("", name));
        match pin.parse::<blueprint_editor::PortId>() {
            Ok(port) => format!(
                "{prefix}{}",
                self.port_name(source, port)
                    .cloned()
                    .unwrap_or_else(|| format!("端口 {}", short_id(port)))
            ),
            Err(_) => caption(name),
        }
    }
}
#[derive(Clone)]
struct Watch {
    scope: InvocationScope,
    code: DefinitionSourceKey,
    frame: FrameId,
    source: SourceLocation,
    label: String,
}
#[derive(Clone)]
struct CallChoice {
    call: cell_runtime::PublicCallObservation,
    caller_code: Option<DefinitionSourceKey>,
    target_code: Option<DefinitionSourceKey>,
    caller_endpoint: Option<::blueprint::FrozenResourceRef>,
    target_endpoint: Option<::blueprint::FrozenResourceRef>,
}
fn call_kind(kind: blueprint_editor::InterfaceKind) -> &'static str {
    match kind {
        blueprint_editor::InterfaceKind::Function => "Function · 同步调用方",
        blueprint_editor::InterfaceKind::Task => "Task · 异步发起方",
        _ => "公开接口调用方",
    }
}
fn frozen_caption(
    input: &crate::run_compile::PreparedRunInput,
    source: Option<::blueprint::FrozenResourceRef>,
) -> String {
    let Some(source) = source else {
        return "冻结来源未提供".into();
    };
    let name = input
        .frozen
        .assets
        .values()
        .find(|asset| {
            asset.key.asset.into_raw() == source.resource
                && crate::run_compile::frozen_reference(
                    &input.frozen,
                    asset.key.asset,
                    asset.key.pinned,
                )
                .ok()
                    == Some(source)
        })
        .map(|asset| caption(asset.path.as_str()))
        .unwrap_or_else(|| "冻结资源".into());
    match source.version {
        ::blueprint::ResourceVersion::Published { revision } => {
            format!("{name} · 发布版本 {revision}")
        }
        ::blueprint::ResourceVersion::Author {
            project_revision,
            document_revision,
            fingerprint,
        } => {
            let fingerprint = fingerprint
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            format!(
                "{name} · 作者版本 P{project_revision}/D{document_revision} · 指纹 {fingerprint}"
            )
        }
    }
}
type CallChoiceIdentity = (
    InvocationScope,
    InvocationScope,
    ::blueprint::HostTaskHandle,
    Option<::blueprint::EffectCallId>,
    blueprint_editor::InterfaceKind,
    Option<DefinitionSourceKey>,
    Option<DefinitionSourceKey>,
    Option<::blueprint::FrozenResourceRef>,
    Option<::blueprint::FrozenResourceRef>,
);

#[derive(Clone, PartialEq, Eq)]
struct ChoiceStamp {
    proof: DebugHostProof,
    pause: Option<cell_runtime::DebugTaskLease>,
    selected_history: Option<cell_runtime::DebugHistoryLease>,
    histories: Vec<cell_runtime::DebugHistoryLease>,
    frames: Vec<FrameId>,
    selected_frame: Option<FrameId>,
    pins: Vec<(SourceLocation, bool)>,
    watches: Vec<(InvocationScope, FrameId, SourceLocation)>,
    trace: Vec<u64>,
    calls: Vec<CallChoiceIdentity>,
    selected_call: Option<usize>,
    wait_source: Option<SourceLocation>,
}
struct SourceView {
    proof: DebugHostProof,
    history: Option<cell_runtime::DebugHistoryLease>,
    pause: Option<cell_runtime::DebugTaskLease>,
    close: WidgetId,
    views: crate::blueprint_surface::BlueprintViews,
    node: blueprint_editor::NodeId,
    pending_focus: bool,
}
#[derive(Default)]
pub(super) struct InspectionUi {
    proof: Option<DebugHostProof>,
    pause: Option<cell_runtime::DebugTaskLease>,
    history: Vec<cell_runtime::DebugHistoryEntry>,
    selected_history: Option<cell_runtime::DebugHistoryLease>,
    frames: Vec<DebugFrameSnapshot>,
    selected_frame: Option<FrameId>,
    pins: Vec<DebugPinSite>,
    selected_pin: Option<SourceLocation>,
    watches: Vec<Watch>,
    selected_watch: Option<usize>,
    trace: Vec<DebugTraceRecord>,
    selected_trace: Option<u64>,
    fault_source: Option<SourceLocation>,
    code: Option<DefinitionSourceKey>,
    calls: Vec<CallChoice>,
    selected_call: Option<usize>,
    wait_source: Option<SourceLocation>,
    names_key: Option<(::blueprint::RunId, DefinitionSourceKey)>,
    names: SourceNames,
    types: ::blueprint::TypeTable,
    stamp: Option<ChoiceStamp>,
    pub(super) retire_widgets: bool,
    surfaced_fault: Option<cell_runtime::DebugHistoryLease>,
    automatic_fault: bool,
    changes: VariableChanges,
    source_view: Option<SourceView>,
}
/// Compare only bounded, display-authorized values. Never retain VM values or hidden text.
#[derive(Default)]
struct VariableChanges {
    instance: Option<::blueprint::InstanceHandle>,
    last: BTreeMap<String, String>,
    changes: BTreeMap<String, (String, Option<u64>, web_time::Instant)>,
}

impl VariableChanges {
    fn update(&mut self, key: String, row: &mut DebugValueRow, pause: Option<u64>) {
        if row.state != "已捕获" {
            self.last.remove(&key);
            self.changes.remove(&key);
            return;
        }
        if let Some(old) = self.last.insert(key.clone(), row.value.clone())
            && old != row.value
        {
            self.changes
                .insert(key.clone(), (old, pause, web_time::Instant::now()));
        }
        if let Some((before, at_pause, time)) = self.changes.get(&key) {
            if *at_pause != pause || (pause.is_none() && time.elapsed().as_secs() >= 2) {
                self.changes.remove(&key);
                return;
            }
            row.state = "已改变".into();
            row.value = format!("{before} → {}", row.value);
        }
    }
}

impl InspectionUi {
    // Resolve only the requested surface. A missing location never borrows
    // another tab's selection, nor an active pause behind a retained snapshot.
    fn source_for(&self, target: DebugSourceTarget) -> Option<&SourceLocation> {
        let code = self.code?;
        let source = match target {
            DebugSourceTarget::Frame => self
                .frames
                .iter()
                .find(|frame| Some(frame.frame) == self.selected_frame)?
                .source
                .as_ref()?,
            DebugSourceTarget::Trace => {
                &self
                    .trace
                    .iter()
                    .find(|record| Some(record.sequence) == self.selected_trace)?
                    .cursor
                    .source
            }
            DebugSourceTarget::Fault => {
                self.selected_history.as_ref()?;
                self.fault_source.as_ref()?
            }
            DebugSourceTarget::Wait => {
                if self.selected_history.is_some() || self.pause.is_none() {
                    return None;
                }
                self.wait_source.as_ref()?
            }
        };
        (source.node.is_some()
            && source.owner.project == code.resource.project
            && source.owner.resource == code.resource.resource
            && source.owner.definition == code.definition)
            .then_some(source)
    }

    pub(super) fn breakpoint_name(
        &self,
        target: crate::debug_breakpoints::BreakpointTarget,
    ) -> Option<&str> {
        let source = self.code?;
        if self.names_key != Some((self.proof?.run, source))
            || db::ProjectId::from_raw(source.resource.project) != target.project
            || db::AssetId::from_raw(source.resource.resource) != target.asset
            || source.definition != target.definition
        {
            return None;
        }
        self.names
            .nodes
            .get(&(target.graph, target.node))
            .map(String::as_str)
    }

    pub(super) fn limit_status(&self) -> Option<String> {
        let selected = self.selected_history.as_ref()?;
        let entry = self.history.iter().find(|entry| &entry.lease == selected)?;
        let reason = execution_limit_caption(entry.fault_message.as_deref()?)?;
        let Some(frame) = self.frames.first() else {
            return Some(reason.into());
        };
        let node = frame.source.as_ref().map(|source| self.names.node(source));
        Some(format!(
            "{reason} · {} · {} 帧",
            node.unwrap_or_else(|| self.names.graph(frame.graph)),
            self.frames.len()
        ))
    }

    pub(super) fn terminal_status(&self) -> Option<&'static str> {
        let selected = self.selected_history.as_ref()?;
        let entry = self.history.iter().find(|entry| &entry.lease == selected)?;
        match &entry.state {
            cell_runtime::DebugTargetState::Completed => Some("保留现场：调用已完成，只读。"),
            cell_runtime::DebugTargetState::Cancelled => Some("保留现场：调用已取消，只读。"),
            cell_runtime::DebugTargetState::Faulted => Some("保留现场：调用已发生故障，只读。"),
            _ => None,
        }
    }

    pub(super) fn needs_frame(&self) -> bool {
        self.changes
            .changes
            .values()
            .any(|(_, pause, time)| pause.is_none() && time.elapsed().as_secs() < 2)
            || self
                .source_view
                .as_ref()
                .is_some_and(|view| view.pending_focus)
    }
}

fn value_rows(
    rows: &mut Vec<DebugValueRow>,
    group: &str,
    name: &str,
    (ty, value): (&ValueType, Option<&Value>),
    omitted: bool,
    table: &::blueprint::TypeTable,
    depth: usize,
) {
    if rows.len() >= ROW_LIMIT || depth > 8 {
        return;
    }
    let display = match value {
        Some(Value::Array(array)) => format!("[数组 · {} 项]", array.items().len()),
        Some(Value::Struct(object)) => format!("[结构体 · {} 字段]", object.fields().len()),
        Some(Value::Enum(value)) => match table.get(value.ty()) {
            Some(::blueprint::CompiledTypeDeclaration::Enum { variants }) => variants
                .get(&value.variant())
                .map(|name| caption(name))
                .unwrap_or_else(|| "[枚举]".into()),
            _ => "[枚举]".into(),
        },
        _ => redacted_value(value),
    };
    rows.push(DebugValueRow {
        depth,
        group: group.into(),
        name: caption(name),
        type_name: type_name(ty).into(),
        type_marker: debug_type_marker(ty),
        value: if omitted {
            "[达到快照预算]".into()
        } else {
            display
        },
        state: if omitted {
            "已省略"
        } else if value.is_some() {
            "已捕获"
        } else {
            "未求值"
        }
        .into(),
    });
    if omitted {
        return;
    }
    match value {
        Some(Value::Array(array)) => {
            for (index, item) in array.items().iter().take(16).enumerate() {
                value_rows(
                    rows,
                    group,
                    &format!("{name}[{index}]"),
                    (&item.value_type(), Some(item)),
                    false,
                    table,
                    depth + 1,
                );
            }
        }
        Some(Value::Struct(object)) => {
            for (id, item) in object.fields().iter().take(16) {
                let field = match table.get(object.ty()) {
                    Some(::blueprint::CompiledTypeDeclaration::Struct { fields }) => {
                        fields.get(id).map(|field| caption(&field.name))
                    }
                    _ => None,
                }
                .unwrap_or_else(|| format!("字段 {}", short_id(id)));
                value_rows(
                    rows,
                    group,
                    &format!("{name}.{field}"),
                    (&item.value_type(), Some(item)),
                    false,
                    table,
                    depth + 1,
                );
            }
        }
        _ => {}
    }
}
// A retained snapshot owns the complete candidate set. The matching frozen
// program supplies labels and directions only; no live instance is required.
fn captured_pin_sites(
    input: &crate::run_compile::PreparedRunInput,
    history: cell_runtime::DebugHistoryLease,
    code: Option<DefinitionSourceKey>,
    frame: &DebugFrameSnapshot,
    fault: Option<&::blueprint::DebugFaultSnapshot>,
) -> Vec<DebugPinSite> {
    let (Some(code), Some(fault)) = (code, fault) else {
        return Vec::new();
    };
    if fault.scope != history.scope || fault.definition_source != Some(code) {
        return Vec::new();
    }
    let captured = fault
        .pins
        .iter()
        .filter(|pin| {
            pin.frame == frame.frame
                && pin.source.graph == frame.graph
                && pin.state == DebugPinState::Cached
                && pin.value.is_some()
        })
        .map(|pin| (pin.source.clone(), &pin.ty))
        .collect::<std::collections::HashMap<_, _>>();
    if captured.is_empty() {
        return Vec::new();
    }
    let Some(program) = input
        .programs
        .values()
        .find(|p| p.definition_source == Some(code))
    else {
        return Vec::new();
    };
    program
        .debug_pin_sites()
        .into_iter()
        .filter(|site| captured.get(&site.source).copied() == Some(&site.ty))
        .collect()
}

fn pin_state(snapshot: &DebugPinSnapshot) -> &'static str {
    match snapshot.state {
        DebugPinState::Cached => "已缓存",
        DebugPinState::NotEvaluated => "未求值",
        DebugPinState::Unavailable => "不可用",
        DebugPinState::Truncated => "达到预算",
    }
}
fn pin_description(snapshot: &DebugPinSnapshot) -> String {
    format!(
        "{} · {} · {}",
        type_name(&snapshot.ty),
        pin_state(snapshot),
        redacted_value(snapshot.value.as_ref())
    )
}

impl CellEditor {
    fn retire_inspection_source(&mut self) {
        let Some(view) = self.debugger_ui.inspection.source_view.take() else {
            return;
        };
        view.views.set_debug_context(None);
        if self.shared_event_navigation.close == Some(view.close) {
            if let Some(id) = self.shared_event_modal() {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Modal>()
                            .unwrap()
                            .set_visible(false);
                    });
            }
            self.shared_event_navigation.views = None;
            self.shared_event_navigation.close = None;
        }
    }
    /// Each projection reauthorizes; selectors are backed by complete runtime identities.
    pub(super) fn debug_inspection_model(&mut self) -> DebugInspectionModel {
        let mut model = DebugInspectionModel::default();
        let mut trace_summary = String::new();
        let Ok(proof) = self.authorize_debug_access(DebugAccess::Inspect) else {
            self.retire_inspection_source();
            self.debugger_ui.inspection = Default::default();
            model.status = "没有已授权的运行现场；个人断点可离线编辑。".into();
            return model;
        };
        if self.debugger_ui.inspection.proof != Some(proof) {
            self.retire_inspection_source();
            self.debugger_ui.inspection = Default::default();
            self.debugger_ui.inspection.proof = Some(proof);
        }
        let shared = self.application_run_ui.shared.borrow();
        let Some(live) = shared.as_ref() else {
            return model;
        };
        let session = live.run.session();
        let state = &mut self.debugger_ui.inspection;
        let history = match session.debug_history(HISTORY_LIMIT) {
            Ok(history) => history,
            Err(error) => {
                model.status = error.to_string();
                return model;
            }
        };
        state.history = history;
        if state
            .selected_history
            .as_ref()
            .is_some_and(|selected| !state.history.iter().any(|entry| &entry.lease == selected))
        {
            state.selected_history = None;
        }
        state.pause = session.debug_selection();
        let trial = self.application_run_ui.graph_trial_canvas.as_ref();
        let latest = trial.and_then(|canvas| {
            state
                .history
                .iter()
                .rev()
                .find(|entry| entry.code_source == Some(canvas.source))
                .map(|entry| entry.lease)
        });
        if state.automatic_fault
            && (state.pause.is_some()
                || latest.is_some_and(|lease| {
                    state.selected_history.is_some_and(|old| {
                        old.scope.instance == lease.scope.instance && old != lease
                    })
                }))
        {
            state.selected_history = None;
            state.automatic_fault = false;
            state.selected_frame = None;
            state.selected_trace = None;
            self.debugger_ui.status = "已返回实时现场".into();
        }
        let mut instance = state.pause.as_ref().map(|lease| lease.scope.instance);
        state.calls.clear();
        state.wait_source = None;
        state.fault_source = None;
        let mut fault = None;
        let mut instance_values = Vec::new();
        if let Some(selected) = state.selected_history.as_ref() {
            if let Some(entry) = state.history.iter().find(|entry| &entry.lease == selected) {
                state.code = entry.code_source;
                model.truncated |= entry.calls_truncated;
                state.calls = entry
                    .calls
                    .iter()
                    .map(|row| CallChoice {
                        call: row.call.clone(),
                        caller_code: row.caller_code_source,
                        target_code: row.target_code_source,
                        caller_endpoint: row.caller_endpoint_source,
                        target_endpoint: row.target_endpoint_source,
                    })
                    .collect();
                model.wait_detail = "终态现场；等待已结束，不读取其他活动调用代替。".into();
                if matches!(entry.state, cell_runtime::DebugTargetState::Faulted) {
                    match session.debug_history_fault(selected, limits()) {
                        Ok(snapshot) => {
                            model.truncated |= snapshot.truncated;
                            fault = Some(snapshot);
                        }
                        Err(error) => model.fault = error.to_string(),
                    }
                    if let Ok(page) = session.debug_history_variables(selected, 0, 64, 16 * 1024) {
                        model.truncated |= page.truncated || page.next_offset.is_some();
                        instance_values = page.values;
                    }
                }
            }
            state.frames = fault
                .as_ref()
                .map(|fault| fault.frames.clone())
                .unwrap_or_default();
            match session.debug_history_trace(selected, 128, 32 * 1024) {
                Ok(trace) => {
                    trace_summary = format!(
                        "轨迹 {} 条 / 累计 {} · 已淘汰 {}",
                        trace.events.len(),
                        trace.total,
                        trace.dropped
                    );
                    model.truncated |= trace.truncated;
                    state.trace = trace.events;
                }
                Err(error) => {
                    state.trace.clear();
                    model.trace_detail = error.to_string();
                }
            }
        } else if let Some(lease) = &state.pause {
            state.code = session
                .debug_code_source(lease.scope.instance)
                .ok()
                .flatten();
            match session.debug_call_chain(lease, CALL_LIMIT) {
                Ok(calls) => {
                    let targets = session
                        .debug_targets(session.limits().tasks)
                        .unwrap_or_default();
                    state.calls = calls
                        .into_iter()
                        .map(|call| {
                            let caller = targets.iter().find(|target| target.scope == call.caller);
                            let target = targets.iter().find(|target| target.scope == call.target);
                            CallChoice {
                                caller_code: caller.and_then(|target| target.code_source),
                                target_code: target.and_then(|target| target.code_source),
                                caller_endpoint: caller.and_then(|target| target.endpoint_source),
                                target_endpoint: target.and_then(|target| target.endpoint_source),
                                call,
                            }
                        })
                        .collect();
                }
                Err(error) => model.causal_detail = error.to_string(),
            }
            match session.debug_wait(lease) {
                Ok(Some(wait)) => {
                    state.wait_source = wait.source;
                    model.wait_detail = match wait.kind {
                        cell_runtime::DebugWaitKind::Delay { remaining } => format!(
                            "Delay · 活动时间剩余 {:.3} 秒；暂停期间不计时。",
                            remaining.as_secs_f64()
                        ),
                        cell_runtime::DebugWaitKind::Event {
                            event,
                            target,
                            barrier,
                        } => format!(
                            "等待事件 {} · 注册序号 {barrier}\n接收端 {}",
                            short_id(event),
                            frozen_caption(
                                live.run.prepared_input(),
                                session
                                    .debug_code_source(target)
                                    .ok()
                                    .flatten()
                                    .map(|source| source.resource)
                            )
                        ),
                        cell_runtime::DebugWaitKind::HostTask { ticket } => {
                            let relation = session
                                .observe_public_calls()
                                .into_iter()
                                .find(|call| call.caller == lease.scope && call.ticket == ticket);
                            match relation.map(|call| call.kind) {
                                Some(blueprint_editor::InterfaceKind::Function) => {
                                    "Function · 等待目标 Owner 的同步队列／返回；不是独立异步 Task。".into()
                                }
                                Some(blueprint_editor::InterfaceKind::Task) => {
                                    "等待独立 Task 的 HostTask 回执。".into()
                                }
                                _ => "等待 HostTask 回执；完整票据绑定当前调用。".into(),
                            }
                        }
                    };
                }
                Ok(None) => {}
                Err(error) => model.wait_detail = error.to_string(),
            }
            if lease.core_pause_generation.is_some() {
                match session.debug_frames(lease, limits()) {
                    Ok(snapshot) => {
                        model.truncated |= snapshot.truncated;
                        state.frames = snapshot.frames;
                    }
                    Err(error) => {
                        state.frames.clear();
                        model.status = error.to_string();
                    }
                }
            } else {
                state.frames.clear();
                model.status = "当前调用正在等待；来源查询不推进 VM、队列或活动时钟。".into();
            }
            if let Ok(page) = session.debug_variables(lease, 0, 64, 16 * 1024) {
                model.truncated |= page.next_offset.is_some();
                instance_values = page.values;
            }
            match session.debug_trace(lease, 128, 32 * 1024) {
                Ok(trace) => {
                    trace_summary = if trace.enabled {
                        format!(
                            "轨迹 {} 条 / 累计 {} · 已淘汰 {}",
                            trace.events.len(),
                            trace.total,
                            trace.dropped
                        )
                    } else {
                        "轨迹记录未开启".into()
                    };
                    model.truncated |= trace.truncated;
                    state.trace = trace.events;
                }
                Err(error) => {
                    state.trace.clear();
                    model.trace_detail = error.to_string();
                }
            }
        } else {
            state.frames.clear();
            state.trace.clear();
            state.code = None;
            // Input events can finish entirely between two UI frames. Follow the live
            // trial instance, never substitute these values for a selected history row.
            if let Some(lease) = latest
                && matches!(
                    live.run.observe().state,
                    cell_runtime::RunState::Running
                        | cell_runtime::RunState::Paused
                        | cell_runtime::RunState::Completed
                )
                && let Ok((values, next, _)) =
                    session.debug_instance_variables(lease.scope.instance, 0, 64, 16 * 1024)
            {
                instance = Some(lease.scope.instance);
                state.code = trial.map(|canvas| canvas.source);
                model.truncated |= next.is_some();
                instance_values = values;
            }
        }
        let pause = state
            .pause
            .as_ref()
            .and_then(|lease| lease.core_pause_generation);
        let track = state.selected_history.is_none() && instance.is_some();
        if (track && state.changes.instance != instance)
            || (state.selected_history.is_some() && !state.automatic_fault)
        {
            state.changes = VariableChanges {
                instance,
                ..Default::default()
            };
        }
        let mut visible_keys = std::collections::BTreeSet::new();
        if let Some(source) = state.code {
            let key = (proof.run, source);
            if state.names_key != Some(key) {
                state.names = Default::default();
                state.types = Default::default();
                if let Some(program) = live
                    .run
                    .prepared_input()
                    .programs
                    .values()
                    .find(|program| program.definition_source == Some(source))
                {
                    state.types = program.types.clone();
                    if let Some(site) = program.debug_sites().first()
                        && let Ok(definition) = super::blueprint_navigation::frozen_pause_definition(
                            live.run.prepared_input(),
                            source,
                            &site.source,
                            &site.runtime_node,
                        )
                    {
                        state.names = SourceNames::from_definition(definition);
                    }
                }
                state.names_key = Some(key);
            }
        }
        if let Some(source) = &state.wait_source {
            if !model.wait_detail.is_empty() {
                model.wait_detail.push('\n');
            }
            model.wait_detail.push_str(&format!(
                "等待节点 {}\n代码 {}",
                state.names.node(source),
                frozen_caption(
                    live.run.prepared_input(),
                    state.code.map(|source| source.resource)
                )
            ));
        }
        state.selected_call = state
            .selected_call
            .filter(|index| *index < state.calls.len())
            .or_else(|| (!state.calls.is_empty()).then_some(0));
        model.causal = state
            .calls
            .iter()
            .map(|row| {
                format!(
                    "{} · {} → {}",
                    call_kind(row.call.kind),
                    frozen_caption(
                        live.run.prepared_input(),
                        row.caller_code.map(|source| source.resource)
                    ),
                    frozen_caption(
                        live.run.prepared_input(),
                        row.target_code.map(|source| source.resource)
                    )
                )
            })
            .collect();
        model.selected_causal = state.selected_call;
        if let Some(row) = state.selected_call.and_then(|index| state.calls.get(index)) {
            model.causal_detail = format!(
                "{}\n调用方代码 {}\n被调用方代码 {}\n调用方端点 {}\n被调用方端点 {}\n关系来自真实公开请求；不是合成调用帧。",
                call_kind(row.call.kind),
                frozen_caption(
                    live.run.prepared_input(),
                    row.caller_code.map(|source| source.resource)
                ),
                frozen_caption(
                    live.run.prepared_input(),
                    row.target_code.map(|source| source.resource)
                ),
                frozen_caption(live.run.prepared_input(), row.caller_endpoint),
                frozen_caption(live.run.prepared_input(), row.target_endpoint)
            );
            model.can_select_caller = state.selected_history.is_none()
                && session
                    .debug_targets(session.limits().tasks)
                    .is_ok_and(|targets| {
                        targets.iter().any(|target| target.scope == row.call.caller)
                    });
        }
        if state
            .selected_frame
            .is_none_or(|selected| !state.frames.iter().any(|frame| frame.frame == selected))
        {
            state.selected_frame = state.frames.first().map(|frame| frame.frame);
        }
        model.frames = state
            .frames
            .iter()
            .enumerate()
            .map(|(index, frame)| {
                let entry = frame
                    .entry
                    .and_then(|entry| state.names.entries.get(&entry))
                    .cloned()
                    .unwrap_or_else(|| state.names.graph(frame.graph));
                format!("#{} · {} · 帧 {}", index + 1, entry, short_id(frame.frame))
            })
            .collect();
        model.selected_frame = state
            .frames
            .iter()
            .position(|frame| Some(frame.frame) == state.selected_frame);
        if let Some(frame) = state
            .frames
            .iter()
            .find(|frame| Some(frame.frame) == state.selected_frame)
        {
            for (group, values) in [
                ("parameters", &frame.arguments),
                ("returns", &frame.outputs),
                ("temporaries", &frame.temporaries),
            ] {
                for value in values {
                    let name = if group == "temporaries" {
                        state
                            .names
                            .temporary_name(&value.name, frame.source.as_ref())
                    } else {
                        caption(&value.name)
                    };
                    value_rows(
                        &mut model.frame_values,
                        group,
                        &name,
                        (&value.ty, value.value.as_ref()),
                        value.truncated,
                        &state.types,
                        0,
                    );
                }
            }
            for value in &frame.locals {
                let first = model.frame_values.len();
                value_rows(
                    &mut model.frame_values,
                    "locals",
                    &value.name,
                    (&value.ty, value.value.as_ref()),
                    value.truncated,
                    &state.types,
                    0,
                );
                if track && let Some(lease) = &state.pause {
                    for (index, row) in model.frame_values[first..].iter_mut().enumerate() {
                        let key = format!(
                            "{:?}/{:?}/{:?}/{index}",
                            lease.scope.invocation, frame.frame, value.id
                        );
                        visible_keys.insert(key.clone());
                        state.changes.update(key, row, pause);
                    }
                }
            }
            model.truncated |= frame.truncated || model.frame_values.len() >= ROW_LIMIT;
            if let Some(history) = state.selected_history {
                // History leases are immutable. Reuse only this exact captured
                // frame, never a different recursion level in the same graph.
                if !state.stamp.as_ref().is_some_and(|old| {
                    old.selected_history == Some(history) && old.selected_frame == Some(frame.frame)
                }) {
                    state.pins = captured_pin_sites(
                        live.run.prepared_input(),
                        history,
                        state.code,
                        frame,
                        fault.as_ref(),
                    );
                }
            } else {
                state.pins = state
                    .pause
                    .as_ref()
                    .and_then(|lease| session.debug_pin_sites(lease.scope.instance).ok())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|pin| pin.source.graph == frame.graph)
                    .collect();
            }
            model.truncated |= state.pins.len() > 256;
            state.pins.truncate(256);
        } else {
            state.pins.clear();
        }
        if state
            .selected_pin
            .as_ref()
            .is_none_or(|source| !state.pins.iter().any(|pin| &pin.source == source))
        {
            state.selected_pin = state.pins.first().map(|pin| pin.source.clone());
        }
        (model.pin_choices, model.pin_markers) = state
            .pins
            .iter()
            .map(|pin| {
                let name = state.names.pin_name(&pin.source, &pin.pin);
                let label = format!(
                    "{} · {} {} : {}",
                    state.names.node(&pin.source),
                    if pin.input { "输入" } else { "输出" },
                    name,
                    type_name(&pin.ty)
                );
                (label, debug_type_marker(&pin.ty))
            })
            .unzip();
        model.selected_pin = state
            .pins
            .iter()
            .position(|pin| Some(&pin.source) == state.selected_pin.as_ref());
        for variable in instance_values {
            let first = model.instance_values.len();
            let name = state
                .names
                .variables
                .get(&variable.id)
                .cloned()
                .unwrap_or_else(|| format!("变量 {}", short_id(variable.id)));
            value_rows(
                &mut model.instance_values,
                "instance",
                &name,
                (&variable.ty, variable.value.as_ref()),
                variable.truncated,
                &state.types,
                0,
            );
            if track {
                for (index, row) in model.instance_values[first..].iter_mut().enumerate() {
                    let key = format!("{}/{index}", variable.id);
                    visible_keys.insert(key.clone());
                    state.changes.update(key, row, pause);
                }
            }
        }
        if track {
            state
                .changes
                .last
                .retain(|key, _| visible_keys.contains(key));
            state
                .changes
                .changes
                .retain(|key, _| visible_keys.contains(key));
        }
        for (index, watch) in state.watches.iter().enumerate() {
            // A completed/cancelled record or missing fault snapshot must never
            // borrow a live value, even for another call of this exact program.
            let captured = if let Some(history) = state.selected_history {
                fault
                    .as_ref()
                    .filter(|fault| {
                        history.scope == watch.scope
                            && fault.scope == history.scope
                            && fault.definition_source == Some(watch.code)
                    })
                    .and_then(|fault| {
                        fault
                            .pins
                            .iter()
                            .find(|pin| pin.frame == watch.frame && pin.source == watch.source)
                    })
                    .cloned()
            } else {
                state
                    .pause
                    .as_ref()
                    .filter(|lease| lease.scope == watch.scope && state.code == Some(watch.code))
                    .and_then(|lease| {
                        session
                            .debug_watch(
                                &cell_runtime::DebugFrameLease {
                                    task: lease.clone(),
                                    frame: watch.frame,
                                },
                                &watch.source,
                                limits(),
                            )
                            .ok()
                    })
            };
            let value = captured.as_ref().map(pin_description).unwrap_or_else(|| {
                if state.selected_history.is_some() {
                    "不可用 · 所选历史现场未保留该监视值".into()
                } else {
                    "不可用 · 此帧已返回或未保留该值".into()
                }
            });
            let summary = captured.as_ref().map_or_else(
                || "不可用".into(),
                |pin| {
                    format!(
                        "{} · {}",
                        redacted_value(pin.value.as_ref()),
                        pin_state(pin)
                    )
                },
            );
            model.watches.push(format!("{} = {summary}", watch.label));
            if state.selected_watch == Some(index) {
                model.watch_detail =
                    format!("{}\n帧 {}\n{value}", watch.label, short_id(watch.frame));
            }
        }
        state.selected_watch = state
            .selected_watch
            .filter(|index| *index < state.watches.len());
        model.selected_watch = state.selected_watch;
        model.trace = state
            .trace
            .iter()
            .map(|record| {
                format!(
                    "#{} · {:?} · {} · 访问 {}",
                    record.sequence,
                    record.cursor.phase,
                    state.names.node(&record.cursor.source),
                    record.cursor.ordinal
                )
            })
            .collect();
        if state
            .selected_trace
            .is_none_or(|sequence| !state.trace.iter().any(|record| record.sequence == sequence))
        {
            state.selected_trace = state.trace.last().map(|record| record.sequence);
        }
        model.selected_trace = state
            .trace
            .iter()
            .position(|record| Some(record.sequence) == state.selected_trace);
        if let Some(record) = state
            .trace
            .iter()
            .find(|record| Some(record.sequence) == state.selected_trace)
        {
            model.trace_detail = format!(
                "轨迹 #{} · {:?}\n{} / {}\n帧 {} · 访问 {} · 执行步数 {}\n{}",
                record.sequence,
                record.cursor.phase,
                state.names.graph(record.cursor.source.graph),
                state.names.node(&record.cursor.source),
                short_id(record.cursor.frame),
                record.cursor.ordinal,
                record.steps_used,
                source_caption(state.code)
            );
        }
        model.history = state
            .history
            .iter()
            .map(|entry| {
                format!(
                    "{:?} · 调用 {}{}",
                    entry.state,
                    short_id(entry.lease.scope.invocation),
                    entry
                        .fault_message
                        .as_ref()
                        .map(|error| format!(" · {}", diagnostic_caption(error)))
                        .unwrap_or_default()
                )
            })
            .collect();
        model.selected_history = state
            .history
            .iter()
            .position(|entry| Some(&entry.lease) == state.selected_history.as_ref());
        if let Some(fault) = fault {
            if state
                .selected_history
                .is_some_and(|lease| lease.scope == fault.scope)
                && fault.definition_source == state.code
            {
                state.fault_source = fault.source.clone();
            }
            model.fault = format!(
                "故障：{}\n{} / {}\n{} 个已捕获调用帧 · 执行步数 {}\n{}",
                diagnostic_caption(&fault.message),
                fault
                    .source
                    .as_ref()
                    .map(|source| state.names.graph(source.graph))
                    .unwrap_or_default(),
                fault
                    .source
                    .as_ref()
                    .map(|source| state.names.node(source))
                    .unwrap_or_default(),
                fault.frames.len(),
                fault.steps_used,
                source_caption(fault.definition_source)
            );
        } else if state.selected_history.is_some() && model.fault.is_empty() {
            model.fault = "此调用已完成，保留执行轨迹；没有故障现场。".into();
        }
        model.trace_enabled = session.debug_capture_policy().trace_events > 0;
        model.can_inspect = true;
        model.can_reveal_frame = state.source_for(DebugSourceTarget::Frame).is_some();
        model.can_reveal_trace = state.source_for(DebugSourceTarget::Trace).is_some();
        model.can_reveal_fault = state.source_for(DebugSourceTarget::Fault).is_some();
        model.can_reveal_wait = state.source_for(DebugSourceTarget::Wait).is_some();
        model.can_watch =
            !state.pins.is_empty() && state.selected_frame.is_some() && state.code.is_some();
        model.can_record = state.selected_history.is_none()
            && matches!(
                session.observe().state,
                cell_runtime::RunState::Running | cell_runtime::RunState::Paused
            );
        if model.status.is_empty() {
            model.status = format!(
                "{}\n{}\n值读取不执行节点 · 文本默认隐藏",
                source_caption(state.code),
                trace_summary
            );
        }
        let stamp = ChoiceStamp {
            proof,
            pause: state.pause.clone(),
            selected_history: state.selected_history,
            histories: state.history.iter().map(|entry| entry.lease).collect(),
            frames: state.frames.iter().map(|frame| frame.frame).collect(),
            selected_frame: state.selected_frame,
            pins: state
                .pins
                .iter()
                .map(|pin| (pin.source.clone(), pin.input))
                .collect(),
            watches: state
                .watches
                .iter()
                .map(|watch| (watch.scope, watch.frame, watch.source.clone()))
                .collect(),
            trace: state.trace.iter().map(|record| record.sequence).collect(),
            calls: state
                .calls
                .iter()
                .map(|row| {
                    (
                        row.call.caller,
                        row.call.target,
                        row.call.ticket,
                        row.call.caller_effect.clone(),
                        row.call.kind,
                        row.caller_code,
                        row.target_code,
                        row.caller_endpoint,
                        row.target_endpoint,
                    )
                })
                .collect(),
            selected_call: state.selected_call,
            wait_source: state.wait_source.clone(),
        };
        state.retire_widgets |= state.stamp.as_ref().is_some_and(|old| old != &stamp);
        state.stamp = Some(stamp);
        let source_valid = state.source_view.as_ref().is_none_or(|view| {
            view.proof == proof
                && self.shared_event_navigation.close == Some(view.close)
                && view
                    .history
                    .as_ref()
                    .is_none_or(|lease| state.history.iter().any(|entry| &entry.lease == lease))
                && view
                    .pause
                    .as_ref()
                    .is_none_or(|pause| state.pause.as_ref() == Some(pause))
        });
        drop(shared);
        if !source_valid {
            self.retire_inspection_source();
        }
        if let Some(view) = self
            .debugger_ui
            .inspection
            .source_view
            .as_ref()
            .filter(|view| view.pending_focus)
        {
            let views = view.views.clone();
            let node = view.node;
            if views.focus_node(self.declarative.runtime_mut().scene_mut(), node)
                && let Some(view) = self.debugger_ui.inspection.source_view.as_mut()
            {
                view.pending_focus = false;
            }
        }
        model
    }

    pub(super) fn execute_debug_inspection_intent(
        &mut self,
        intent: DebuggerIntent,
    ) -> Option<Result<(), String>> {
        if !matches!(
            intent,
            DebuggerIntent::SelectFrame(_)
                | DebuggerIntent::SelectCausal(_)
                | DebuggerIntent::SelectCaller
                | DebuggerIntent::SelectWatchPin(_)
                | DebuggerIntent::AddWatch
                | DebuggerIntent::SelectWatch(_)
                | DebuggerIntent::RemoveWatch
                | DebuggerIntent::ToggleTrace
                | DebuggerIntent::ClearTrace
                | DebuggerIntent::SelectTrace(_)
                | DebuggerIntent::SelectHistory(_)
                | DebuggerIntent::InspectLive
                | DebuggerIntent::RevealSource(_)
        ) {
            return None;
        }
        Some((|| {
            let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
            if self.debugger_ui.inspection.proof != Some(proof) {
                return Err("调试展示来源已退休".into());
            }
            {
                let shared = self.application_run_ui.shared.borrow();
                let live = shared.as_ref().ok_or("运行已退休")?;
                if let Some(lease) = &self.debugger_ui.inspection.selected_history {
                    if !live
                        .run
                        .session()
                        .debug_history(HISTORY_LIMIT)
                        .map_err(|error| error.to_string())?
                        .iter()
                        .any(|entry| &entry.lease == lease)
                    {
                        return Err("保留现场已退休".into());
                    }
                } else if self.debugger_ui.inspection.pause != live.run.session().debug_selection()
                {
                    return Err("暂停现场已变化，请重新选择".into());
                }
            }
            let state = &mut self.debugger_ui.inspection;
            match intent {
                DebuggerIntent::SelectCausal(index) => {
                    state.calls.get(index).ok_or("因果来源已退休")?;
                    state.selected_call = Some(index);
                }
                DebuggerIntent::SelectCaller => {
                    if state.selected_history.is_some() {
                        return Err("保留来源只读，不能选择活动调用代替历史".into());
                    }
                    let row = state
                        .selected_call
                        .and_then(|index| state.calls.get(index))
                        .ok_or("请先选择因果来源")?
                        .clone();
                    let lease = state.pause.clone().ok_or("当前调用租约已退休")?;
                    let task = {
                        let shared = self.application_run_ui.shared.borrow();
                        let session = shared.as_ref().ok_or("运行已退休")?.run.session();
                        let calls = session
                            .debug_call_chain(&lease, CALL_LIMIT)
                            .map_err(|error| error.to_string())?;
                        if !calls.iter().any(|call| {
                            call.caller == row.call.caller
                                && call.target == row.call.target
                                && call.ticket == row.call.ticket
                                && call.caller_effect == row.call.caller_effect
                                && call.kind == row.call.kind
                        }) || session
                            .debug_code_source(row.call.caller.instance)
                            .ok()
                            .flatten()
                            != row.caller_code
                        {
                            return Err("确切调用关系或冻结版本已变化".into());
                        }
                        session
                            .debug_targets(session.limits().tasks)
                            .map_err(|error| error.to_string())?
                            .into_iter()
                            .find(|target| target.scope == row.call.caller)
                            .ok_or("真实调用方已退休")?
                            .task
                    };
                    let control = self.authorize_debug_access(DebugAccess::Control)?;
                    if control != proof {
                        return Err("调用方选择授权已变化".into());
                    }
                    self.debug_pause_task(control, task)?;
                    self.debugger_ui.inspection.selected_frame = None;
                    self.debugger_ui.inspection.selected_call = None;
                }
                DebuggerIntent::SelectFrame(index) => {
                    state.selected_frame =
                        Some(state.frames.get(index).ok_or("调用帧已退休")?.frame);
                    state.selected_pin = None;
                }
                DebuggerIntent::SelectWatchPin(index) => {
                    state.selected_pin =
                        Some(state.pins.get(index).ok_or("Pin 已退休")?.source.clone());
                }
                DebuggerIntent::AddWatch => {
                    let frame = state.selected_frame.ok_or("请先选择调用帧")?;
                    let source = state.selected_pin.clone().ok_or("请先选择数据 Pin")?;
                    if !state.stamp.as_ref().is_some_and(|stamp| {
                        stamp.selected_history == state.selected_history
                            && stamp.selected_frame == Some(frame)
                    }) {
                        return Err("监视来源已变化，请重新选择引脚".into());
                    }
                    let pin = state
                        .pins
                        .iter()
                        .find(|pin| pin.source == source)
                        .ok_or("所选帧没有此监视引脚")?;
                    let scope = state
                        .selected_history
                        .as_ref()
                        .map(|lease| lease.scope)
                        .or_else(|| state.pause.as_ref().map(|lease| lease.scope))
                        .ok_or("没有可观察调用")?;
                    let code = state.code.ok_or("缺少冻结代码版本")?;
                    if let Some(index) = state.watches.iter().position(|watch| {
                        watch.scope == scope
                            && watch.code == code
                            && watch.frame == frame
                            && watch.source == source
                    }) {
                        state.selected_watch = Some(index);
                    } else {
                        if state.watches.len() >= WATCH_LIMIT {
                            return Err("Pin 监视已达 64 项上限".into());
                        }
                        let name = state.names.pin_name(&pin.source, &pin.pin);
                        let label = format!("{}.{name}", state.names.node(&source));
                        state.watches.push(Watch {
                            scope,
                            code,
                            frame,
                            source,
                            label,
                        });
                        state.selected_watch = state.watches.len().checked_sub(1);
                    }
                }
                DebuggerIntent::SelectWatch(index) => {
                    if index >= state.watches.len() {
                        return Err("监视项已退休".into());
                    }
                    state.selected_watch = Some(index);
                }
                DebuggerIntent::RemoveWatch => {
                    let index = state
                        .selected_watch
                        .filter(|index| *index < state.watches.len())
                        .ok_or("请先选择监视项")?;
                    state.watches.remove(index);
                    state.selected_watch = None;
                }
                DebuggerIntent::SelectTrace(index) => {
                    state.selected_trace =
                        Some(state.trace.get(index).ok_or("轨迹项已退休")?.sequence);
                }
                DebuggerIntent::SelectHistory(index) => {
                    state.automatic_fault = false;
                    state.selected_history =
                        Some(state.history.get(index).ok_or("保留现场已退休")?.lease);
                    state.selected_frame = None;
                    state.selected_trace = None;
                    state.selected_pin = None;
                }
                DebuggerIntent::InspectLive => {
                    state.automatic_fault = false;
                    state.selected_history = None;
                    state.selected_frame = None;
                    state.selected_trace = None;
                }
                DebuggerIntent::ToggleTrace => {
                    self.authorize_debug_access(DebugAccess::Control)?;
                    let mut shared = self.application_run_ui.shared.borrow_mut();
                    let live = shared.as_mut().ok_or("运行已退休")?;
                    let mut policy = live.run.session().debug_capture_policy();
                    if policy.trace_events == 0 {
                        policy.trace_events = 128;
                        policy.trace_bytes = 32 * 1024;
                    } else {
                        policy.trace_events = 0;
                        policy.trace_bytes = 0;
                    }
                    live.run
                        .session_mut()
                        .set_debug_capture_policy(
                            policy,
                            cell_runtime::DebugHistoryLimits::default(),
                        )
                        .map_err(|error| error.to_string())?;
                }
                DebuggerIntent::ClearTrace => {
                    self.authorize_debug_access(DebugAccess::Control)?;
                    let lease = self
                        .debugger_ui
                        .inspection
                        .pause
                        .clone()
                        .ok_or("请先暂停当前调用")?;
                    if self.debugger_ui.inspection.selected_history.is_some() {
                        return Err("归档轨迹只读".into());
                    }
                    let mut shared = self.application_run_ui.shared.borrow_mut();
                    shared
                        .as_mut()
                        .ok_or("运行已退休")?
                        .run
                        .session_mut()
                        .clear_debug_trace(&lease)
                        .map_err(|error| error.to_string())?;
                }
                DebuggerIntent::RevealSource(target) => {
                    self.reveal_debug_inspection_source(target)?
                }
                _ => unreachable!(),
            }
            Ok(())
        })())
    }

    pub(super) fn poll_debug_inspection_fault(&mut self) -> bool {
        let Ok(proof) = self.authorize_debug_access(DebugAccess::Inspect) else {
            if let Some(canvas) = &mut self.application_run_ui.graph_trial_canvas {
                canvas.last_trace = None;
                canvas.views.set_last_executed_node(None);
                canvas
                    .views
                    .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
            }
            return false;
        };
        let fault = {
            let shared = self.application_run_ui.shared.borrow();
            let Some(session) = shared.as_ref().map(|live| live.run.session()) else {
                return false;
            };
            let Ok(history) = session.debug_history(HISTORY_LIMIT) else {
                return false;
            };
            if let Some(canvas) = &mut self.application_run_ui.graph_trial_canvas {
                let latest = if session.debug_capture_policy().trace_events != 0 {
                    history
                        .iter()
                        .rev()
                        .find(|entry| entry.code_source == Some(canvas.source))
                        .map(|entry| entry.lease)
                } else {
                    None
                };
                if latest != canvas.last_trace {
                    let node = latest
                        .and_then(|lease| {
                            session
                                .debug_history_trace(&lease, ROW_LIMIT, 32 * 1024)
                                .ok()
                        })
                        .and_then(|trace| {
                            trace.events.iter().rev().find_map(|record| {
                                let source = &record.cursor.source;
                                (source.graph == canvas.graph)
                                    .then_some(source.node)
                                    .flatten()
                            })
                        });
                    canvas.last_trace = latest;
                    if node.is_some() || latest.is_none() {
                        canvas.views.set_last_executed_node(node);
                        canvas
                            .views
                            .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                    }
                }
            }
            history
                .into_iter()
                .rev()
                .find(|entry| matches!(entry.state, cell_runtime::DebugTargetState::Faulted))
        };
        let Some(fault) = fault else { return false };
        if self.debugger_ui.inspection.surfaced_fault.as_ref() == Some(&fault.lease) {
            return false;
        }
        let _ = self.debug_inspection_model();
        self.debugger_ui.inspection.surfaced_fault = Some(fault.lease);
        self.debugger_ui.inspection.selected_history = Some(fault.lease);
        self.debugger_ui.inspection.automatic_fault = true;
        self.debugger_ui.proof = Some(proof);
        self.show_runtime_debugger_panel();
        if let Err(error) = self.open_runtime_debugger() {
            self.debugger_ui.status = error;
        }
        self.sync_runtime_debugger();
        true
    }

    fn reveal_debug_inspection_source(&mut self, target: DebugSourceTarget) -> Result<(), String> {
        let proof = self.authorize_debug_access(DebugAccess::Inspect)?;
        let state = &self.debugger_ui.inspection;
        let source = state.code.ok_or("没有冻结代码来源")?;
        let location = state
            .source_for(target)
            .ok_or("所选现场没有对应的冻结作者节点位置")?;
        let (definition, canonical) = {
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref().ok_or("运行已退休")?;
            let program = live
                .run
                .prepared_input()
                .programs
                .values()
                .find(|program| program.definition_source == Some(source))
                .ok_or("冻结程序已退休")?;
            let site = program
                .debug_sites()
                .into_iter()
                .find(|site| {
                    site.source.owner == location.owner
                        && site.source.graph == location.graph
                        && site.source.node == location.node
                })
                .ok_or("此位置不是作者可执行节点")?;
            let definition = super::blueprint_navigation::frozen_pause_definition(
                live.run.prepared_input(),
                source,
                &site.source,
                &site.runtime_node,
            )?;
            (definition, site.source)
        };
        let graph = definition
            .graphs
            .iter()
            .find(|graph| graph.id == canonical.graph)
            .ok_or("冻结图缺失")?;
        let editor = blueprint_editor::BlueprintEditor::from_graph_data(&graph.data)
            .map_err(|error| error.to_string())?;
        let (canvas, document) =
            blueprint_editor_frontend::document::BlueprintDocument::new_with_theme(
                &self.declarative.theme(),
            );
        document.views.sync(
            Some(std::sync::Arc::new(editor)),
            None,
            "调试现场 · 只读".into(),
        );
        document.views.set_edit_context(None, true, false);
        document.views.set_debug_context(Some(
            blueprint_editor_frontend::blueprint_debug::BlueprintDebugContext {
                project: db::ProjectId::from_raw(source.resource.project),
                asset: db::AssetId::from_raw(source.resource.resource),
                definition: source.definition,
                graph: canonical.graph,
                session_generation: proof.session_generation,
                config_generation: self
                    .project_controller
                    .breakpoint_configuration()?
                    .generation(),
                source: Some(source),
            },
        ));
        if let Some(node) = canonical.node {
            document.views.set_debug_markers(vec![
                blueprint_editor_frontend::blueprint_debug::BlueprintBreakpointMarker {
                    node,
                    configured: false,
                    enabled: false,
                    bound: false,
                    current: true,
                },
            ]);
        }
        let close = eui::Button::new("关闭只读现场");
        let close_id = close.id();
        let mut body = eui::VBox::new();
        body.add_child(Box::new(eui::Label::new(format!(
            "调试现场 · {} · 只读\n代码 {} · 记录来自本次冻结运行",
            caption(&graph.name),
            short_id(source.resource.resource)
        ))));
        body.add_child(canvas);
        body.add_child(Box::new(close));
        let modal = self.shared_event_modal().ok_or("现场视图容器缺失")?;
        self.retire_inspection_source();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(modal, |widget| {
                let modal = widget.as_any_mut().downcast_mut::<eui::Modal>().unwrap();
                let mut size = eui::SizeBox::new();
                size.set_width(Some(900.));
                size.set_height(Some(620.));
                size.set_child(Box::new(body));
                modal.set_content(Box::new(size));
                modal.set_visible(true);
            });
        self.shared_event_navigation.close = Some(close_id);
        self.shared_event_navigation.views = Some(document.views.clone());
        self.debugger_ui.inspection.source_view = Some(SourceView {
            proof,
            history: self.debugger_ui.inspection.selected_history,
            pause: self
                .debugger_ui
                .inspection
                .selected_history
                .is_none()
                .then(|| self.debugger_ui.inspection.pause.clone())
                .flatten(),
            close: close_id,
            views: document.views,
            node: canonical.node.ok_or("现场位置没有作者节点")?,
            pending_focus: true,
        });
        // Focus is applied after the retained view has an actual layout.
        if let Some(view) = &self.debugger_ui.inspection.source_view
            && let Some(node) = canonical.node
        {
            view.views
                .focus_node(self.declarative.runtime_mut().scene_mut(), node);
        }
        Ok(())
    }
}
fn source_caption(source: Option<DefinitionSourceKey>) -> String {
    source
        .map(|source| match source.resource.version {
            ::blueprint::ResourceVersion::Author {
                project_revision,
                document_revision,
                ..
            } => format!(
                "代码 {} · 作者版本 P{project_revision}/D{document_revision}",
                short_id(source.resource.resource)
            ),
            ::blueprint::ResourceVersion::Published { revision } => format!(
                "代码 {} · 发布版本 {}",
                short_id(source.resource.resource),
                short_id(revision)
            ),
        })
        .unwrap_or_else(|| "未选择代码现场".into())
}
