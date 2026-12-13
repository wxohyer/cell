//! Maps host-authorized, bounded Blueprint captures to the Variable Inspector.
//! Keep this projection for one selection and discard it when its lease retires.

use blueprint::{
    CompiledTypeDeclaration, DebugFaultSnapshot, DebugFrameSnapshot, DebugPinSnapshot,
    DebugPinState, DebugValueSnapshot, FrameId, TypeTable, Value, ValueType,
};
use blueprint_editor::{PinType, VariableId};
use eui_components::variable_inspector::{
    Uuid, VariableInspectorChildren as Children, VariableInspectorContext as Context,
    VariableInspectorContextKind as ContextKind, VariableInspectorPage as Page,
    VariableInspectorRequest as Request, VariableInspectorRow as Row,
    VariableInspectorValue as DisplayValue,
};
use std::{collections::BTreeMap, fmt::Display};

const MAX_CHILDREN_PER_PAGE: usize = 64;
const MAX_DEPTH: usize = 8;
const MAX_CAPTURED_ROWS: usize = 4096;
const MAX_CAPTURED_VALUE_BYTES: usize = 512 * 1024;

/// Use only the disclosed type. Runtime type keys have no author-side import
/// path, so nominal values share the named-type color without inventing one.
pub fn debug_type_marker(ty: &ValueType) -> Option<eui::ThemedMarker> {
    let pin = match ty {
        ValueType::None => return None,
        ValueType::Typed(key) => PinType::NamedType(key.id),
        _ => blueprint_editor::program_compiler::author_type(ty).ok()?,
    };
    Some(crate::blueprint_theme::BlueprintTypePalette::marker(pin))
}

/// One Runtime instance-variable row, with its name resolved against the frozen
/// definition by the host. The display name is independent of the variable ID.
pub struct BlueprintMember<'a> {
    pub id: VariableId,
    pub name: &'a str,
    pub ty: &'a ValueType,
    pub value: Option<&'a Value>,
    pub truncated: bool,
}

/// The host maps a Runtime live or history page into this borrowed view. A next
/// cursor refers to another Runtime query under the same authorized lease.
pub struct BlueprintMemberPage<'a> {
    pub values: &'a [BlueprintMember<'a>],
    pub next_cursor: Option<u64>,
    pub truncated: bool,
}

pub struct BlueprintVariableInspection {
    context: Context,
    types: TypeTable,
    rows: Vec<Row>,
    type_markers: BTreeMap<Uuid, eui::ThemedMarker>,
    composites: BTreeMap<Uuid, Composite>,
    composite_bytes: usize,
    frame: Option<FrameId>,
    members: Option<(Uuid, Option<u64>)>,
    pins: Option<Uuid>,
}

#[derive(Clone)]
struct Composite {
    value: Value,
    comparison_scope: Option<Uuid>,
    depth: usize,
    bytes: usize,
}

struct Captured<'a> {
    name: &'a str,
    ty: &'a ValueType,
    value: Option<&'a Value>,
    absent: DisplayValue,
    truncated: bool,
}

impl BlueprintVariableInspection {
    pub fn paused(context: &Context, frame: &DebugFrameSnapshot, types: &TypeTable) -> Self {
        let mut inspection = Self::new(context, types);
        inspection.add_frame(frame);
        inspection
    }

    pub fn waiting(context: &Context, types: &TypeTable) -> Self {
        let mut inspection = Self::new(context, types);
        inspection.rows.push(status_row(
            key(context.capture, "status", "frame-unavailable"),
            None,
            "帧值",
            DisplayValue::Unavailable,
        ));
        inspection
    }

    /// Selects a frame from the retained fault itself. The fault's private
    /// diagnostic text and pins belonging to other frames are excluded.
    pub fn fault(
        context: &Context,
        fault: &DebugFaultSnapshot,
        selected: FrameId,
        types: &TypeTable,
    ) -> Option<Self> {
        let frame = fault.frames.iter().find(|frame| frame.frame == selected)?;
        let mut inspection = Self::new(context, types);
        inspection.add_frame(frame);
        for pin in fault.pins.iter().filter(|pin| pin.frame == selected) {
            let label = pin
                .source
                .port
                .map(|port| format!("端口 {}", short_id(port)))
                .or_else(|| pin.source.pin.map(|pin| format!("Pin {}", short_id(pin))))
                .unwrap_or_else(|| "捕获的 Pin".into());
            inspection.add_pin(&label, pin);
        }
        if fault.truncated && !frame.truncated {
            inspection.rows.push(status_row(
                key(context.capture, "status", "fault-truncated"),
                None,
                "故障快照",
                DisplayValue::Truncated,
            ));
        }
        Some(inspection)
    }

    fn new(context: &Context, types: &TypeTable) -> Self {
        Self {
            context: context.clone(),
            types: types.clone(),
            rows: Vec::new(),
            type_markers: BTreeMap::new(),
            composites: BTreeMap::new(),
            composite_bytes: 0,
            frame: None,
            members: None,
            pins: None,
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        self.rows.clone()
    }

    /// Hand the viewer the markers for the initial capture or a newly projected page.
    pub fn take_type_markers(&mut self) -> BTreeMap<Uuid, eui::ThemedMarker> {
        std::mem::take(&mut self.type_markers)
    }

    /// Installs the initial member page. Pass a new inspection for a new view
    /// context so its row and cursor registry follows the selected lease.
    pub fn set_members(&mut self, page: BlueprintMemberPage<'_>) {
        if self.members.is_some() {
            return;
        }
        let group = key(self.context.comparison_session, "group", "members");
        self.members = Some((group, page.next_cursor));
        let instance = caption(&self.context.instance);
        let title = if instance.is_empty() {
            "成员变量".into()
        } else {
            format!("成员变量 · {instance}")
        };
        self.rows.push(group_row(
            group,
            &title,
            page.next_cursor.map_or(Children::Complete, Children::More),
        ));
        let children = self.member_rows(group, page.values);
        self.rows.extend(children);
        if page.truncated {
            self.rows.push(status_row(
                key(group, "status", "capture-truncated"),
                Some(group),
                "实例变量快照",
                DisplayValue::Truncated,
            ));
        }
    }

    pub fn member_group(&self) -> Option<Uuid> {
        self.members.map(|(group, _)| group)
    }

    /// Returns the next Runtime offset for the instance group. The host still
    /// checks the current request and authorizes the Runtime read.
    pub fn member_request_offset(&self, request: &Request) -> Option<u64> {
        let (group, first_next) = self.members?;
        let offset = request.cursor?;
        (self.valid_request(request) && request.parent == group && offset >= first_next?)
            .then_some(offset)
    }

    /// Projects a continuation already fetched using this request's Runtime
    /// offset and context. Later member pages do not replace the first page.
    pub fn member_page(
        &mut self,
        request: &Request,
        page: BlueprintMemberPage<'_>,
    ) -> Option<Page> {
        let offset = self.member_request_offset(request)?;
        if page.values.len() > request.limit || page.next_cursor.is_some_and(|next| next <= offset)
        {
            return None;
        }
        let mut rows = self.member_rows(request.parent, page.values);
        let initial_reported = self
            .rows
            .iter()
            .any(|row| row.id == key(request.parent, "status", "capture-truncated"));
        if page.truncated
            && !initial_reported
            && page.next_cursor.is_none()
            && rows.len() < request.limit
        {
            rows.push(status_row(
                key(request.parent, "status", "capture-truncated"),
                Some(request.parent),
                "实例变量快照",
                DisplayValue::Truncated,
            ));
        }
        Some(Page {
            rows,
            next_cursor: page.next_cursor,
        })
    }

    /// Adds an already authorized snapshot such as a live watch. Pin identity
    /// includes the whole source and actual frame, independent of its caption.
    pub fn add_pin(&mut self, label: &str, pin: &DebugPinSnapshot) {
        if self.frame != Some(pin.frame) {
            return;
        }
        let group = *self.pins.get_or_insert_with(|| {
            let group = key(self.context.capture, "group", "pins");
            self.rows.push(group_row(group, "Pin", Children::Complete));
            group
        });
        let frame = key(group, "frame", pin.frame);
        let id = key(frame, "pin", format!("{:?}", pin.source));
        if self.rows.iter().any(|row| row.id == id) {
            return;
        }
        let (value, absent, truncated) = match pin.state {
            DebugPinState::Cached => (pin.value.as_ref(), DisplayValue::Unavailable, false),
            DebugPinState::NotEvaluated => (None, DisplayValue::Unevaluated, false),
            DebugPinState::Unavailable => (None, DisplayValue::Unavailable, false),
            DebugPinState::Truncated => (None, DisplayValue::Unavailable, true),
        };
        let row = self.value_row(
            id,
            group,
            Captured {
                name: label,
                ty: &pin.ty,
                value,
                absent,
                truncated,
            },
            None,
            0,
        );
        self.rows.push(row);
    }

    /// Pages previously captured children. Expansion never evaluates a pin,
    /// runs the VM or consults a newer value source.
    pub fn page(&mut self, request: &Request) -> Option<Page> {
        if !self.valid_request(request) {
            return None;
        }
        let composite = self.composites.get(&request.parent)?.clone();
        let start = usize::try_from(request.cursor.unwrap_or(0)).ok()?;
        let end = start.saturating_add(request.limit);
        let mut rows = Vec::new();
        let count = match &composite.value {
            Value::Array(array) => {
                for (index, value) in array
                    .items()
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take(request.limit)
                {
                    let id = key(request.parent, "item", index);
                    rows.push(self.value_row(
                        id,
                        request.parent,
                        child(&format!("[{index}]"), &value.value_type(), value),
                        composite.comparison_scope,
                        composite.depth + 1,
                    ));
                }
                array.items().len()
            }
            Value::Struct(object) => {
                for (field, value) in object.fields().iter().skip(start).take(request.limit) {
                    let name = match self.types.get(object.ty()) {
                        Some(CompiledTypeDeclaration::Struct { fields }) => fields.get(field),
                        _ => None,
                    }
                    .map(|field| caption(&field.name))
                    .unwrap_or_else(|| format!("字段 {}", short_id(field)));
                    let id = key(request.parent, "field", field);
                    rows.push(self.value_row(
                        id,
                        request.parent,
                        child(&name, &value.value_type(), value),
                        composite.comparison_scope,
                        composite.depth + 1,
                    ));
                }
                object.fields().len()
            }
            _ => return None,
        };
        (start < count).then_some(Page {
            rows,
            next_cursor: (end < count).then_some(end as u64),
        })
    }

    fn valid_request(&self, request: &Request) -> bool {
        request.context == self.context.id && (1..=MAX_CHILDREN_PER_PAGE).contains(&request.limit)
    }

    fn member_rows(&mut self, group: Uuid, values: &[BlueprintMember<'_>]) -> Vec<Row> {
        let comparison_scope = self.comparison_scope(group);
        values
            .iter()
            .map(|row| {
                self.value_row(
                    key(group, "variable", row.id),
                    group,
                    Captured {
                        name: row.name,
                        ty: row.ty,
                        value: row.value,
                        absent: DisplayValue::Unavailable,
                        truncated: row.truncated,
                    },
                    comparison_scope,
                    0,
                )
            })
            .collect()
    }

    fn add_frame(&mut self, frame: &DebugFrameSnapshot) {
        self.frame = Some(frame.frame);
        let scope = key(self.context.comparison_session, "frame", frame.frame);
        self.add_frame_values(scope, "parameters", "参数", &frame.arguments, true);
        if !frame.locals.is_empty() {
            let group = key(scope, "group", "locals");
            let comparison_scope = self.comparison_scope(scope);
            self.rows
                .push(group_row(group, "局部变量", Children::Complete));
            for row in &frame.locals {
                let value = self.value_row(
                    key(group, "local", row.id),
                    group,
                    Captured {
                        name: &row.name,
                        ty: &row.ty,
                        value: row.value.as_ref(),
                        absent: DisplayValue::Unevaluated,
                        truncated: row.truncated,
                    },
                    comparison_scope,
                    0,
                );
                self.rows.push(value);
            }
        }
        self.add_frame_values(scope, "returns", "返回值", &frame.outputs, true);
        // Temporaries refer to the current evaluator position, so equal
        // names do not imply the same slot at a later pause.
        let snapshot_scope = key(self.context.capture, "frame", frame.frame);
        self.add_frame_values(
            snapshot_scope,
            "temporaries",
            "临时值",
            &frame.temporaries,
            false,
        );
        if frame.truncated {
            self.rows.push(status_row(
                key(snapshot_scope, "status", "frame-truncated"),
                None,
                "帧快照",
                DisplayValue::Truncated,
            ));
        }
    }

    fn add_frame_values(
        &mut self,
        scope: Uuid,
        category: &str,
        title: &str,
        values: &[DebugValueSnapshot],
        comparable: bool,
    ) {
        if values.is_empty() {
            return;
        }
        let group = key(scope, "group", category);
        let comparison_scope = comparable.then(|| self.comparison_scope(scope)).flatten();
        self.rows.push(group_row(group, title, Children::Complete));
        for (index, row) in values.iter().enumerate() {
            let id = row
                .port
                .map(|port| key(group, "port", port))
                .unwrap_or_else(|| key(group, "capture-row", index));
            let value = self.value_row(
                id,
                group,
                Captured {
                    name: &row.name,
                    ty: &row.ty,
                    value: row.value.as_ref(),
                    absent: DisplayValue::Unevaluated,
                    truncated: row.truncated,
                },
                comparison_scope.filter(|_| row.port.is_some()),
                0,
            );
            self.rows.push(value);
        }
    }

    fn comparison_scope(&self, scope: Uuid) -> Option<Uuid> {
        (self.context.kind != ContextKind::Fault).then_some(scope)
    }

    fn value_row(
        &mut self,
        id: Uuid,
        parent: Uuid,
        captured: Captured<'_>,
        comparison_scope: Option<Uuid>,
        depth: usize,
    ) -> Row {
        let mut children = Children::Complete;
        let value = if captured.truncated {
            DisplayValue::Truncated
        } else if let Some(value) = captured.value {
            let (display, composite_bytes) = display_value(value, &self.types);
            if let Some(bytes) = composite_bytes {
                let previous = self.composites.get(&id);
                let total = self
                    .composite_bytes
                    .saturating_sub(previous.map_or(0, |entry| entry.bytes))
                    .saturating_add(bytes);
                if depth >= MAX_DEPTH
                    || total > MAX_CAPTURED_VALUE_BYTES
                    || (self.composites.len() >= MAX_CAPTURED_ROWS && previous.is_none())
                {
                    DisplayValue::Truncated
                } else {
                    children = Children::Lazy;
                    self.composite_bytes = total;
                    self.composites.insert(
                        id,
                        Composite {
                            value: value.clone(),
                            comparison_scope,
                            depth,
                            bytes,
                        },
                    );
                    display
                }
            } else {
                display
            }
        } else {
            captured.absent
        };
        let comparable = matches!(value, DisplayValue::Public(_) | DisplayValue::Null);
        let actual_type = match (captured.ty, captured.value, comparable) {
            (ValueType::Any, Some(value), true) => Some(value.value_type()),
            _ => None,
        };
        let ty = actual_type.as_ref().unwrap_or(captured.ty);
        if self.type_markers.len() < MAX_CAPTURED_ROWS
            && let Some(marker) = debug_type_marker(ty)
        {
            self.type_markers.insert(id, marker);
        }
        Row {
            id,
            parent: Some(parent),
            name: caption(captured.name),
            type_name: type_caption(ty, &self.types).into(),
            comparison_scope: comparison_scope.filter(|_| comparable),
            value,
            children,
            default_expanded: false,
        }
    }
}

fn child<'a>(name: &'a str, ty: &'a ValueType, value: &'a Value) -> Captured<'a> {
    Captured {
        name,
        ty,
        value: Some(value),
        absent: DisplayValue::Unavailable,
        truncated: false,
    }
}

fn key(namespace: Uuid, category: &str, part: impl Display) -> Uuid {
    Uuid::new_v5(&namespace, format!("{category}/{part}").as_bytes())
}

fn caption(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control())
        .take(64)
        .collect()
}

fn short_id(id: impl Display) -> String {
    let id = id.to_string();
    id[id.len().saturating_sub(8)..].into()
}

fn group_row(id: Uuid, name: &str, children: Children) -> Row {
    Row {
        id,
        parent: None,
        name: name.into(),
        type_name: String::new(),
        value: DisplayValue::Group,
        comparison_scope: None,
        children,
        default_expanded: true,
    }
}

fn status_row(id: Uuid, parent: Option<Uuid>, name: &str, value: DisplayValue) -> Row {
    Row {
        id,
        parent,
        name: name.into(),
        type_name: String::new(),
        value,
        comparison_scope: None,
        children: Children::Complete,
        default_expanded: false,
    }
}

fn display_value(value: &Value, types: &TypeTable) -> (DisplayValue, Option<usize>) {
    match value {
        Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Color(_) | Value::Vector(_) => {
            (DisplayValue::Public(redacted_value(Some(value))), None)
        }
        Value::None => (DisplayValue::Null, None),
        Value::Str(_)
        | Value::Text(_)
        | Value::Name(_)
        | Value::Object(_)
        | Value::Handle(_)
        | Value::Resource(_)
        | Value::Bytes(_) => (DisplayValue::Hidden, None),
        Value::Array(value) => (
            DisplayValue::Summary(format!("{} 项", value.items().len())),
            (!value.items().is_empty()).then_some(value.cost().bytes),
        ),
        Value::Struct(value) => (
            DisplayValue::Summary(format!("{} 个字段", value.fields().len())),
            (!value.fields().is_empty()).then_some(value.cost().bytes),
        ),
        Value::Enum(value) => {
            let variant = match types.get(value.ty()) {
                Some(CompiledTypeDeclaration::Enum { variants }) => variants.get(&value.variant()),
                _ => None,
            };
            (
                DisplayValue::Summary(
                    variant
                        .map(|name| caption(name))
                        .unwrap_or_else(|| "枚举".into()),
                ),
                None,
            )
        }
    }
}

fn type_caption(ty: &ValueType, types: &TypeTable) -> &'static str {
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
        ValueType::Typed(key) => match types.get(key) {
            Some(CompiledTypeDeclaration::Array { .. }) => "Array",
            Some(CompiledTypeDeclaration::Struct { .. }) => "Struct",
            Some(CompiledTypeDeclaration::Enum { .. }) => "Enum",
            None => "Typed",
        },
    }
}

/// Formats public scalars and hides private runtime values.
pub fn redacted_value(value: Option<&blueprint::Value>) -> String {
    use blueprint::Value::*;
    match value {
        Some(Int(v)) => v.to_string(),
        Some(Float(v)) => v.to_string(),
        Some(Bool(v)) => v.to_string(),
        Some(None) => "空".into(),
        Some(Color(v)) => format!("RGBA {v:?}"),
        Some(Vector(v)) => format!("向量 {v:?}"),
        Some(Str(_) | Text(_) | Name(_) | Object(_)) => "[文本已隐藏]".into(),
        Some(Array(_)) => "[数组]".into(),
        Some(Struct(_)) => "[结构体]".into(),
        Some(Enum(_)) => "[枚举]".into(),
        Some(Handle(_)) => "[运行句柄]".into(),
        Some(Resource(_)) => "[冻结资源]".into(),
        Some(Bytes(_)) => "[字节数据已隐藏]".into(),
        Option::None => "[未提供]".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint_theme::BlueprintTypePalette;
    use blueprint::{
        DebugLocalSnapshot, DefinitionSourceKey, FrozenResourceRef, ResourceKind, ResourceVersion,
        TypeKey, TypedArrayValue,
    };
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

    fn context() -> Context {
        Context {
            id: Uuid::from_u128(1),
            capture: Uuid::from_u128(2),
            comparison_session: Uuid::from_u128(3),
            kind: ContextKind::Paused,
            reason: String::new(),
            instance: String::new(),
            frame: None,
        }
    }

    #[test]
    fn debug_markers_follow_the_disclosed_runtime_type_under_both_themes() {
        for (ty, pin) in [
            (ValueType::Int, PinType::Integer),
            (ValueType::Float, PinType::Number),
            (ValueType::Str, PinType::String),
            (ValueType::Text, PinType::Text),
            (ValueType::Name, PinType::Name),
            (ValueType::Bytes, PinType::Bytes),
            (ValueType::Any, PinType::Any),
        ] {
            let marker = debug_type_marker(&ty).unwrap();
            for theme in [eui::Theme::light(), eui::Theme::dark()] {
                assert_eq!(
                    marker.color(theme.mode),
                    BlueprintTypePalette::from_theme(&theme).color(pin)
                );
            }
        }
        assert_eq!(debug_type_marker(&ValueType::None), None);
    }

    #[test]
    fn locals_keep_real_frame_and_variable_identity_and_redact_private_values() {
        let mut ids = SequenceIdGenerator::new(24_000);
        let mut frame = DebugFrameSnapshot {
            frame: ids.generate(),
            graph: ids.generate(),
            entry: None,
            source: None,
            arguments: Vec::new(),
            locals: vec![
                DebugLocalSnapshot {
                    id: ids.generate(),
                    name: "same".into(),
                    ty: ValueType::Int,
                    value: Some(Value::Int(2)),
                    truncated: false,
                },
                DebugLocalSnapshot {
                    id: ids.generate(),
                    name: "same".into(),
                    ty: ValueType::Text,
                    value: Some(Value::Text("SECRET display value".into())),
                    truncated: false,
                },
                DebugLocalSnapshot {
                    id: ids.generate(),
                    name: "omitted".into(),
                    ty: ValueType::Int,
                    value: None,
                    truncated: true,
                },
            ],
            local_epoch: 0,
            outputs: Vec::new(),
            temporaries: Vec::new(),
            truncated: true,
        };
        let types = TypeTable::new();
        let mut selected = context();
        let mut inspector = BlueprintVariableInspection::paused(&selected, &frame, &types);
        let rows = inspector.rows();
        let markers = inspector.take_type_markers();
        assert!(!markers.contains_key(&rows[0].id));
        assert_eq!(
            markers.get(&rows[1].id).copied(),
            debug_type_marker(&ValueType::Int)
        );
        assert_eq!(
            markers.get(&rows[2].id).copied(),
            debug_type_marker(&ValueType::Text)
        );
        assert!(!markers.contains_key(&rows[4].id));
        assert_ne!(rows[1].id, rows[2].id);
        assert_eq!(rows[1].value, DisplayValue::Public("2".into()));
        assert_eq!(rows[2].value, DisplayValue::Hidden);
        assert_eq!(rows[2].comparison_scope, None);
        assert_eq!(rows[3].value, DisplayValue::Truncated);
        assert_eq!(rows[4].value, DisplayValue::Truncated);
        assert!(!format!("{rows:?}").contains("SECRET"));

        selected.id = Uuid::from_u128(4);
        selected.capture = Uuid::from_u128(5);
        let from_same_frame = BlueprintVariableInspection::paused(&selected, &frame, &types).rows();
        assert_eq!(rows[1].id, from_same_frame[1].id);
        assert_eq!(
            rows[1].comparison_scope,
            from_same_frame[1].comparison_scope
        );
        frame.frame = ids.generate();
        let from_new_frame = BlueprintVariableInspection::paused(&selected, &frame, &types).rows();
        assert_ne!(rows[1].id, from_new_frame[1].id);
        assert_ne!(rows[1].comparison_scope, from_new_frame[1].comparison_scope);
    }

    #[test]
    fn members_page_an_authorized_captured_array_after_the_input_is_dropped() {
        let mut ids = SequenceIdGenerator::new(25_000);
        let ty = TypeKey {
            source: DefinitionSourceKey {
                resource: FrozenResourceRef {
                    project: ids.next_raw(),
                    resource: ids.next_raw(),
                    kind: ResourceKind::Blueprint,
                    version: ResourceVersion::Published {
                        revision: ids.next_raw(),
                    },
                },
                definition: ids.generate(),
            }
            .into(),
            id: ids.generate(),
        };
        let types = TypeTable::from([(
            ty.clone(),
            CompiledTypeDeclaration::Array {
                element: ValueType::Text,
                max_items: 128,
                element_numeric: None,
            },
        )]);
        let mut selected = context();
        selected.kind = ContextKind::Waiting;
        let mut inspector = BlueprintVariableInspection::waiting(&selected, &types);
        let array_marker = BlueprintTypePalette::marker(PinType::NamedType(ty.id));
        {
            let array = Value::Array(
                TypedArrayValue::new(
                    &types,
                    ty,
                    vec![Value::Text("SECRET nested text".into()); 65],
                )
                .unwrap(),
            );
            inspector.set_members(BlueprintMemberPage {
                values: &[BlueprintMember {
                    id: ids.generate(),
                    name: "Messages",
                    ty: &array.value_type(),
                    value: Some(&array),
                    truncated: false,
                }],
                next_cursor: Some(1),
                truncated: false,
            });
        }
        let rows = inspector.rows();
        assert_eq!(
            inspector.take_type_markers().get(&rows[2].id),
            Some(&array_marker)
        );
        let members = inspector.member_group().unwrap();
        assert_eq!(rows[1].children, Children::More(1));
        assert_eq!(rows[2].children, Children::Lazy);
        assert_eq!(rows[2].value, DisplayValue::Summary("65 项".into()));

        let mut request = Request {
            id: Uuid::from_u128(6),
            context: Uuid::from_u128(7),
            parent: rows[2].id,
            cursor: None,
            limit: 64,
        };
        assert!(inspector.page(&request).is_none());
        request.context = selected.id;
        let first = inspector.page(&request).unwrap();
        assert_eq!(first.rows.len(), 64);
        let markers = inspector.take_type_markers();
        assert_eq!(markers.len(), 64);
        assert_eq!(
            markers.get(&first.rows[0].id).copied(),
            debug_type_marker(&ValueType::Text)
        );
        assert_eq!(first.next_cursor, Some(64));
        assert!(
            first
                .rows
                .iter()
                .all(|row| row.value == DisplayValue::Hidden)
        );
        assert!(!format!("{first:?}").contains("SECRET"));

        request.cursor = first.next_cursor;
        let last = inspector.page(&request).unwrap();
        assert_eq!(inspector.take_type_markers().len(), 1);
        assert_eq!(last.rows[0].name, "[64]");
        assert_ne!(last.rows[0].id, first.rows[0].id);
        assert_eq!(last.next_cursor, None);

        request.parent = members;
        request.cursor = Some(1);
        assert_eq!(inspector.member_request_offset(&request), Some(1));
        let next = inspector
            .member_page(
                &request,
                BlueprintMemberPage {
                    values: &[BlueprintMember {
                        id: ids.generate(),
                        name: "Counter",
                        ty: &ValueType::Int,
                        value: Some(&Value::Int(9)),
                        truncated: false,
                    }],
                    next_cursor: None,
                    truncated: false,
                },
            )
            .unwrap();
        assert_eq!(next.rows[0].parent, Some(members));
        assert_eq!(
            inspector.take_type_markers().get(&next.rows[0].id).copied(),
            debug_type_marker(&ValueType::Int)
        );
        assert_eq!(next.rows[0].value, DisplayValue::Public("9".into()));
    }
}
