//! Version-one wire DTOs and explicit runtime conversion. No author graph or presentation.
use crate::convert::*;
use blueprint as bp;
use blueprint::*;
use blueprint_definition as def;
use blueprint_definition::{
    BehaviorSlotId, BindingId, BlueprintPinId, DefinitionId, EventId, ExportId, FieldId, GraphId,
    HandlerId, ImportId, PortId, PublicInterfaceSignature, QualifiedInterface, TypeId, VariableId,
    VariantId,
};
use cell_id::CellId;
use def::function_library::LibraryTarget;
type AuthorNodeId = def::NodeId;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

struct_codec!(SourceOwner, SourceOwnerData, {
    project: CellId,
    resource: CellId,
    definition: DefinitionId,
});

struct_codec!(SourceLocation, SourceLocationData, {
    owner: SourceOwner,
    graph: GraphId,
    node: Option<AuthorNodeId>,
    pin: Option<BlueprintPinId>,
    port: Option<PortId>,
});

struct_codec!(DefinitionSourceKey, DefinitionSourceKeyData, {
    resource: FrozenResourceRef,
    definition: DefinitionId,
});

struct_codec!(TypeKey, TypeKeyData, {
    source: bp::TypeSource,
    id: TypeId,
});

struct_codec!(CompiledStructField, CompiledStructFieldData, {
    name: String,
    data_type: ValueType,
    numeric: Option<def::NumericContract>,
});

struct_codec!(EntryPort, EntryPortData, {
    id: PortId,
    name: String,
    ty: ValueType,
});

struct_codec!(CompiledEntry, CompiledEntryData, {
    graph: GraphId,
    node: String,
    inputs: Vec<EntryPort>,
    outputs: Vec<EntryPort>,
});

struct_codec!(CompiledHandler, CompiledHandlerData, {
    event: EventId,
    entry: EntryKey,
    order: u32,
    host_event: String,
    target: Option<def::BindingId>,
});

struct_codec!(CompiledPublicInterface, CompiledPublicInterfaceData, {
    signature: def::PublicInterfaceSignature,
    implementation: CompiledPublicImplementation,
});

struct_codec!(CompiledInterfaceImport, CompiledInterfaceImportData, {
    resource: FrozenResourceRef,
    signature: def::PublicInterfaceSignature,
});

struct_codec!(HostParameter, HostParameterData, {
    name: String,
    ty: ValueType,
    object_kind: Option<ObjectKind>,
});

struct_codec!(HostOperationSpec, HostOperationSpecData, {
    operation: HostOperation,
    version: u32,
    kind: HostOperationKind,
    inputs: Vec<HostParameter>,
    outputs: Vec<HostParameter>,
});

struct_codec!(BindingOwner, BindingOwnerData, {
    project: CellId,
    asset: CellId,
    slot: BehaviorSlotId,
});

struct_codec!(OwnerLocalSource, OwnerLocalSourceData, {
    owner: BindingOwner,
    kind: ObjectKind,
    object: CellId,
});

struct_codec!(CompiledPublicSignature, CompiledPublicSignatureData, {
    declaration: PublicInterfaceSignature,
    definition_source: DefinitionSourceKey,
    inputs: Vec<EntryPort>,
    outputs: Vec<EntryPort>,
    type_sources: BTreeMap<ImportId, DefinitionSourceKey>,
    library_type_sources: BTreeMap<def::LibraryImportId, Arc<bp::LibraryTypeSource>>,
});

struct_codec!(ResolvedPublicImport, ResolvedPublicImportData, {
    endpoint_source: FrozenResourceRef,
    definition_source: DefinitionSourceKey,
    qualified: QualifiedInterface,
    signature: CompiledPublicSignature,
    binding_owner: BindingOwner,
});

struct_codec!(InstanceBindingPlan, InstanceBindingPlanData, {
    binding_owner: BindingOwner,
    endpoint_source: FrozenResourceRef,
    definition_source: DefinitionSourceKey,
    bindings: BTreeMap<BindingId, ResolvedBinding>,
    initial_values: BTreeMap<VariableId, Value>,
    variable_bindings: BTreeMap<VariableId, BindingId>,
    imports: BTreeMap<ImportId, ResolvedPublicImport>,
});

struct_codec!(CompiledInterfaceImportTemplate, CompiledInterfaceImportTemplateData, {
    binding: BindingId,
    signature: PublicInterfaceSignature,
});

struct_codec!(CompiledLocalVariable, CompiledLocalVariableData, {
    id: def::LocalVariableId,
    name: String,
    data_type: ValueType,
    default: Value,
});

struct_codec!(LocalSource, LocalSourceData, {
    owner: SourceOwner,
    kind: ObjectKind,
    object: CellId,
});

struct_codec!(SourceMap, SourceMapData, {
    debug_sources: HashMap<(GraphId, NodeId), bp::DebugSourceKind>,
    public_ports: HashMap<(GraphId, NodeId, String), (def::QualifiedInterface, PortId)>,
    nodes: HashMap<(GraphId, NodeId), SourceLocation>,
    pins: HashMap<(GraphId, NodeId, String), SourceLocation>,
});

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum CompiledBindingData {
    Resource(<FrozenResourceRef as Codec>::Data),
    Local(<LocalSource as Codec>::Data),
}
impl Codec for CompiledBinding {
    type Data = CompiledBindingData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Resource(f0) => CompiledBindingData::Resource(f0.encode(c)?),
            Self::Local(f0) => CompiledBindingData::Local(f0.encode(c)?),
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            CompiledBindingData::Resource(f0) => {
                Self::Resource(<FrozenResourceRef>::decode(f0, c)?)
            }
            CompiledBindingData::Local(f0) => Self::Local(<LocalSource>::decode(f0, c)?),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum EntryKeyData {
    Handler(<HandlerId as Codec>::Data),
    Function(<ExportId as Codec>::Data),
    Task(<ExportId as Codec>::Data),
}
impl Codec for EntryKey {
    type Data = EntryKeyData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Handler(f0) => EntryKeyData::Handler(f0.encode(c)?),
            Self::Function(f0) => EntryKeyData::Function(f0.encode(c)?),
            Self::Task(f0) => EntryKeyData::Task(f0.encode(c)?),
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            EntryKeyData::Handler(f0) => Self::Handler(<HandlerId>::decode(f0, c)?),
            EntryKeyData::Function(f0) => Self::Function(<ExportId>::decode(f0, c)?),
            EntryKeyData::Task(f0) => Self::Task(<ExportId>::decode(f0, c)?),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum CompiledPublicImplementationData {
    Property {
        variable: <VariableId as Codec>::Data,
    },
    Entry {
        entry: <EntryKey as Codec>::Data,
    },
    Event {
        event: <EventId as Codec>::Data,
        port_map: <BTreeMap<PortId, PortId> as Codec>::Data,
    },
}
impl Codec for CompiledPublicImplementation {
    type Data = CompiledPublicImplementationData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Property { variable } => CompiledPublicImplementationData::Property {
                variable: variable.encode(c)?,
            },
            Self::Entry { entry } => CompiledPublicImplementationData::Entry {
                entry: entry.encode(c)?,
            },
            Self::Event { event, port_map } => CompiledPublicImplementationData::Event {
                event: event.encode(c)?,
                port_map: port_map.encode(c)?,
            },
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            CompiledPublicImplementationData::Property { variable } => Self::Property {
                variable: <VariableId>::decode(variable, c)?,
            },
            CompiledPublicImplementationData::Entry { entry } => Self::Entry {
                entry: <EntryKey>::decode(entry, c)?,
            },
            CompiledPublicImplementationData::Event { event, port_map } => Self::Event {
                event: <EventId>::decode(event, c)?,
                port_map: <BTreeMap<PortId, PortId>>::decode(port_map, c)?,
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum CompiledTypeDeclarationData {
    Array {
        element: <ValueType as Codec>::Data,
        max_items: <u32 as Codec>::Data,
        element_numeric: <Option<def::NumericContract> as Codec>::Data,
    },
    Struct {
        fields: <BTreeMap<FieldId, CompiledStructField> as Codec>::Data,
    },
    Enum {
        variants: <BTreeMap<VariantId, String> as Codec>::Data,
    },
}
impl Codec for CompiledTypeDeclaration {
    type Data = CompiledTypeDeclarationData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Array {
                element,
                max_items,
                element_numeric,
            } => CompiledTypeDeclarationData::Array {
                element: element.encode(c)?,
                max_items: max_items.encode(c)?,
                element_numeric: element_numeric.encode(c)?,
            },
            Self::Struct { fields } => CompiledTypeDeclarationData::Struct {
                fields: fields.encode(c)?,
            },
            Self::Enum { variants } => CompiledTypeDeclarationData::Enum {
                variants: variants.encode(c)?,
            },
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            CompiledTypeDeclarationData::Array {
                element,
                max_items,
                element_numeric,
            } => Self::Array {
                element: <ValueType>::decode(element, c)?,
                max_items: <u32>::decode(max_items, c)?,
                element_numeric: <Option<def::NumericContract>>::decode(element_numeric, c)?,
            },
            CompiledTypeDeclarationData::Struct { fields } => Self::Struct {
                fields: <BTreeMap<FieldId, CompiledStructField>>::decode(fields, c)?,
            },
            CompiledTypeDeclarationData::Enum { variants } => Self::Enum {
                variants: <BTreeMap<VariantId, String>>::decode(variants, c)?,
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum TypeSourceData {
    Definition(<DefinitionSourceKey as Codec>::Data),
    Library(<Arc<LibraryTypeSource> as Codec>::Data),
}
impl Codec for TypeSource {
    type Data = TypeSourceData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Definition(f0) => TypeSourceData::Definition(f0.encode(c)?),
            Self::Library(f0) => TypeSourceData::Library(f0.encode(c)?),
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            TypeSourceData::Definition(f0) => {
                Self::Definition(<DefinitionSourceKey>::decode(f0, c)?)
            }
            TypeSourceData::Library(f0) => Self::Library(<Arc<LibraryTypeSource>>::decode(f0, c)?),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum LibraryTypePublicationData {
    Builtin {
        release: <String as Codec>::Data,
        targets: <Vec<LibraryTarget> as Codec>::Data,
    },
    Wasm {
        package_digest: <String as Codec>::Data,
    },
}
impl Codec for LibraryTypePublication {
    type Data = LibraryTypePublicationData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Builtin { release, targets } => LibraryTypePublicationData::Builtin {
                release: release.encode(c)?,
                targets: targets.encode(c)?,
            },
            Self::Wasm { package_digest } => LibraryTypePublicationData::Wasm {
                package_digest: package_digest.encode(c)?,
            },
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            LibraryTypePublicationData::Builtin { release, targets } => Self::Builtin {
                release: <String>::decode(release, c)?,
                targets: <Vec<LibraryTarget>>::decode(targets, c)?,
            },
            LibraryTypePublicationData::Wasm { package_digest } => Self::Wasm {
                package_digest: <String>::decode(package_digest, c)?,
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum ValueTypeData {
    Int,
    Float,
    Bool,
    Str,
    Text,
    Color,
    Name,
    Vector,
    Object,
    Handle,
    Resource,
    None,
    Any,
    Typed(<TypeKey as Codec>::Data),
    Bytes,
}
impl Codec for ValueType {
    type Data = ValueTypeData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Int => ValueTypeData::Int,
            Self::Float => ValueTypeData::Float,
            Self::Bool => ValueTypeData::Bool,
            Self::Str => ValueTypeData::Str,
            Self::Text => ValueTypeData::Text,
            Self::Color => ValueTypeData::Color,
            Self::Name => ValueTypeData::Name,
            Self::Vector => ValueTypeData::Vector,
            Self::Object => ValueTypeData::Object,
            Self::Handle => ValueTypeData::Handle,
            Self::Resource => ValueTypeData::Resource,
            Self::None => ValueTypeData::None,
            Self::Any => ValueTypeData::Any,
            Self::Typed(f0) => ValueTypeData::Typed(f0.encode(c)?),
            Self::Bytes => ValueTypeData::Bytes,
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            ValueTypeData::Int => Self::Int,
            ValueTypeData::Float => Self::Float,
            ValueTypeData::Bool => Self::Bool,
            ValueTypeData::Str => Self::Str,
            ValueTypeData::Text => Self::Text,
            ValueTypeData::Color => Self::Color,
            ValueTypeData::Name => Self::Name,
            ValueTypeData::Vector => Self::Vector,
            ValueTypeData::Object => Self::Object,
            ValueTypeData::Handle => Self::Handle,
            ValueTypeData::Resource => Self::Resource,
            ValueTypeData::None => Self::None,
            ValueTypeData::Any => Self::Any,
            ValueTypeData::Typed(f0) => Self::Typed(<TypeKey>::decode(f0, c)?),
            ValueTypeData::Bytes => Self::Bytes,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum NodeKindData {
    GetLocal {
        variable: <def::LocalVariableId as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    SetLocal {
        variable: <def::LocalVariableId as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    ArrayMake {
        ty: <bp::TypeKey as Codec>::Data,
        element: <ValueType as Codec>::Data,
        count: <u32 as Codec>::Data,
    },
    ArrayGet {
        ty: <bp::TypeKey as Codec>::Data,
        element: <ValueType as Codec>::Data,
    },
    ArraySet {
        ty: <bp::TypeKey as Codec>::Data,
        element: <ValueType as Codec>::Data,
    },
    StructMake {
        ty: <bp::TypeKey as Codec>::Data,
        fields: <BTreeMap<def::FieldId, ValueType> as Codec>::Data,
    },
    StructGet {
        ty: <bp::TypeKey as Codec>::Data,
        field: <def::FieldId as Codec>::Data,
        field_type: <ValueType as Codec>::Data,
    },
    StructSet {
        ty: <bp::TypeKey as Codec>::Data,
        field: <def::FieldId as Codec>::Data,
        field_type: <ValueType as Codec>::Data,
    },
    EnumConst {
        ty: <bp::TypeKey as Codec>::Data,
        variant: <def::VariantId as Codec>::Data,
    },
    EnumIs {
        ty: <bp::TypeKey as Codec>::Data,
        variant: <def::VariantId as Codec>::Data,
    },
    ForEach {
        ty: <bp::TypeKey as Codec>::Data,
        body: <bp::EntryKey as Codec>::Data,
    },
    BeginPlay,
    Branch,
    SwitchOnInt {
        start_index: i64,
        has_default: bool,
        cases: Vec<String>,
    },
    SwitchOnString {
        has_default: bool,
        case_sensitive: bool,
        cases: Vec<(String, String)>,
    },
    Sequence {
        outputs: Vec<String>,
    },
    MultiGate {
        outputs: Vec<String>,
    },
    DoN,
    DoOnce,
    FlipFlop,
    ForLoop,
    ForLoopWithBreak,
    Gate,
    WhileLoop,
    Delay,
    Input {
        name: <String as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    Const {
        value: <Value as Codec>::Data,
    },
    Add,
    Mul,
    Subtract,
    Divide,
    Equal,
    Compare {
        mode: <def::CompareMode as Codec>::Data,
    },
    Less,
    Not,
    And,
    Or,
    NearlyEqual,
    Clamp,
    Select,
    SelectInt,
    Cast {
        ty: <ValueType as Codec>::Data,
    },
    GetVariable {
        variable: <VariableId as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    SetVariable {
        variable: <VariableId as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    SelfValue,
    OwnerValue,
    GetBinding {
        binding: <BindingId as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    LibraryFunction {
        call: <Arc<bp::CompiledLibraryCall> as Codec>::Data,
    },
    LibraryTask {
        call: <Arc<bp::CompiledLibraryCall> as Codec>::Data,
    },
    HostQuery {
        operation: <HostOperation as Codec>::Data,
        inputs: <BTreeMap<String, ValueType> as Codec>::Data,
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    HostCommand {
        operation: <HostOperation as Codec>::Data,
        inputs: <BTreeMap<String, ValueType> as Codec>::Data,
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    HostTask {
        operation: <HostOperation as Codec>::Data,
        inputs: <BTreeMap<String, ValueType> as Codec>::Data,
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    EmitEvent {
        event: <EventId as Codec>::Data,
        inputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    WaitEvent {
        event: <EventId as Codec>::Data,
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    Yield,
    CallFunction {
        export: <ExportId as Codec>::Data,
        purity: <def::FunctionPurity as Codec>::Data,
        inputs: <BTreeMap<String, ValueType> as Codec>::Data,
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    CallTask {
        export: <ExportId as Codec>::Data,
        inputs: <BTreeMap<String, ValueType> as Codec>::Data,
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    PublicCall {
        import: <def::ImportId as Codec>::Data,
        inputs: <BTreeMap<String, ValueType> as Codec>::Data,
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    GetPublicProperty {
        import: <def::ImportId as Codec>::Data,
        port: <def::PortId as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    SubscribePublicSignal {
        import: <def::ImportId as Codec>::Data,
        event: <EventId as Codec>::Data,
    },
    Return {
        outputs: <BTreeMap<String, ValueType> as Codec>::Data,
    },
    Conditional,
    Loop,
    Event {
        name: <String as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    AsyncWait {
        key: <String as Codec>::Data,
        ty: <ValueType as Codec>::Data,
    },
    ConsoleLog {
        prefix: <Option<String> as Codec>::Data,
    },
    PrintString,
    FormatText {
        arguments: <usize as Codec>::Data,
    },
    Append,
    Timeline { curve: <String as Codec>::Data },
    MathExpression { expression: <String as Codec>::Data },
    SubGraph {
        graph: <Arc<Graph> as Codec>::Data,
        entry: <String as Codec>::Data,
        output_pin: <String as Codec>::Data,
        output_ty: <ValueType as Codec>::Data,
        input_map: <HashMap<String, String> as Codec>::Data,
    },
    Output {
        name: <String as Codec>::Data,
        expected: <ValueType as Codec>::Data,
    },
}
impl Codec for NodeKind {
    type Data = NodeKindData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::GetLocal { variable, ty } => NodeKindData::GetLocal {
                variable: variable.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::SetLocal { variable, ty } => NodeKindData::SetLocal {
                variable: variable.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::ArrayMake { ty, element, count } => NodeKindData::ArrayMake {
                ty: ty.encode(c)?,
                element: element.encode(c)?,
                count: count.encode(c)?,
            },
            Self::ArrayGet { ty, element } => NodeKindData::ArrayGet {
                ty: ty.encode(c)?,
                element: element.encode(c)?,
            },
            Self::ArraySet { ty, element } => NodeKindData::ArraySet {
                ty: ty.encode(c)?,
                element: element.encode(c)?,
            },
            Self::StructMake { ty, fields } => NodeKindData::StructMake {
                ty: ty.encode(c)?,
                fields: fields.encode(c)?,
            },
            Self::StructGet {
                ty,
                field,
                field_type,
            } => NodeKindData::StructGet {
                ty: ty.encode(c)?,
                field: field.encode(c)?,
                field_type: field_type.encode(c)?,
            },
            Self::StructSet {
                ty,
                field,
                field_type,
            } => NodeKindData::StructSet {
                ty: ty.encode(c)?,
                field: field.encode(c)?,
                field_type: field_type.encode(c)?,
            },
            Self::EnumConst { ty, variant } => NodeKindData::EnumConst {
                ty: ty.encode(c)?,
                variant: variant.encode(c)?,
            },
            Self::EnumIs { ty, variant } => NodeKindData::EnumIs {
                ty: ty.encode(c)?,
                variant: variant.encode(c)?,
            },
            Self::ForEach { ty, body } => NodeKindData::ForEach {
                ty: ty.encode(c)?,
                body: body.encode(c)?,
            },
            Self::BeginPlay => NodeKindData::BeginPlay,
            Self::Branch => NodeKindData::Branch,
            Self::FlowControl(flow) => match flow {
                FlowControl::SwitchOnInt {
                    start_index,
                    has_default,
                    cases,
                } => NodeKindData::SwitchOnInt {
                    start_index: *start_index,
                    has_default: *has_default,
                    cases: cases.encode(c)?,
                },
                FlowControl::SwitchOnString {
                    has_default,
                    case_sensitive,
                    cases,
                } => NodeKindData::SwitchOnString {
                    has_default: *has_default,
                    case_sensitive: *case_sensitive,
                    cases: cases.encode(c)?,
                },
                FlowControl::Sequence { outputs } => NodeKindData::Sequence {
                    outputs: outputs.encode(c)?,
                },
                FlowControl::MultiGate { outputs } => NodeKindData::MultiGate {
                    outputs: outputs.encode(c)?,
                },
                FlowControl::DoN => NodeKindData::DoN,
                FlowControl::DoOnce => NodeKindData::DoOnce,
                FlowControl::FlipFlop => NodeKindData::FlipFlop,
                FlowControl::ForLoop => NodeKindData::ForLoop,
                FlowControl::ForLoopWithBreak => NodeKindData::ForLoopWithBreak,
                FlowControl::Gate => NodeKindData::Gate,
                FlowControl::WhileLoop => NodeKindData::WhileLoop,
            },
            Self::Delay => NodeKindData::Delay,
            Self::Input { name, ty } => NodeKindData::Input {
                name: name.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::Const { value } => NodeKindData::Const {
                value: value.encode(c)?,
            },
            Self::Add => NodeKindData::Add,
            Self::Mul => NodeKindData::Mul,
            Self::Subtract => NodeKindData::Subtract,
            Self::Divide => NodeKindData::Divide,
            Self::Equal => NodeKindData::Equal,
            Self::Compare { mode } => NodeKindData::Compare {
                mode: mode.encode(c)?,
            },
            Self::Less => NodeKindData::Less,
            Self::Not => NodeKindData::Not,
            Self::And => NodeKindData::And,
            Self::Or => NodeKindData::Or,
            Self::NearlyEqual => NodeKindData::NearlyEqual,
            Self::Clamp => NodeKindData::Clamp,
            Self::Select => NodeKindData::Select,
            Self::SelectInt => NodeKindData::SelectInt,
            Self::Cast { ty } => NodeKindData::Cast { ty: ty.encode(c)? },
            Self::GetVariable { variable, ty } => NodeKindData::GetVariable {
                variable: variable.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::SetVariable { variable, ty } => NodeKindData::SetVariable {
                variable: variable.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::SelfValue => NodeKindData::SelfValue,
            Self::OwnerValue => NodeKindData::OwnerValue,
            Self::GetBinding { binding, ty } => NodeKindData::GetBinding {
                binding: binding.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::LibraryFunction { call } => NodeKindData::LibraryFunction {
                call: call.encode(c)?,
            },
            Self::LibraryTask { call } => NodeKindData::LibraryTask {
                call: call.encode(c)?,
            },
            Self::HostQuery {
                operation,
                inputs,
                outputs,
            } => NodeKindData::HostQuery {
                operation: operation.encode(c)?,
                inputs: inputs.encode(c)?,
                outputs: outputs.encode(c)?,
            },
            Self::HostCommand {
                operation,
                inputs,
                outputs,
            } => NodeKindData::HostCommand {
                operation: operation.encode(c)?,
                inputs: inputs.encode(c)?,
                outputs: outputs.encode(c)?,
            },
            Self::HostTask {
                operation,
                inputs,
                outputs,
            } => NodeKindData::HostTask {
                operation: operation.encode(c)?,
                inputs: inputs.encode(c)?,
                outputs: outputs.encode(c)?,
            },
            Self::EmitEvent { event, inputs } => NodeKindData::EmitEvent {
                event: event.encode(c)?,
                inputs: inputs.encode(c)?,
            },
            Self::WaitEvent { event, outputs } => NodeKindData::WaitEvent {
                event: event.encode(c)?,
                outputs: outputs.encode(c)?,
            },
            Self::Yield => NodeKindData::Yield,
            Self::CallFunction {
                export,
                purity,
                inputs,
                outputs,
            } => NodeKindData::CallFunction {
                export: export.encode(c)?,
                purity: purity.encode(c)?,
                inputs: inputs.encode(c)?,
                outputs: outputs.encode(c)?,
            },
            Self::CallTask {
                export,
                inputs,
                outputs,
            } => NodeKindData::CallTask {
                export: export.encode(c)?,
                inputs: inputs.encode(c)?,
                outputs: outputs.encode(c)?,
            },
            Self::PublicCall {
                import,
                inputs,
                outputs,
            } => NodeKindData::PublicCall {
                import: import.encode(c)?,
                inputs: inputs.encode(c)?,
                outputs: outputs.encode(c)?,
            },
            Self::GetPublicProperty { import, port, ty } => NodeKindData::GetPublicProperty {
                import: import.encode(c)?,
                port: port.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::SubscribePublicSignal { import, event } => NodeKindData::SubscribePublicSignal {
                import: import.encode(c)?,
                event: event.encode(c)?,
            },
            Self::Return { outputs } => NodeKindData::Return {
                outputs: outputs.encode(c)?,
            },
            Self::Conditional => NodeKindData::Conditional,
            Self::Loop => NodeKindData::Loop,
            Self::Event { name, ty } => NodeKindData::Event {
                name: name.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::AsyncWait { key, ty } => NodeKindData::AsyncWait {
                key: key.encode(c)?,
                ty: ty.encode(c)?,
            },
            Self::ConsoleLog { prefix } => NodeKindData::ConsoleLog {
                prefix: prefix.encode(c)?,
            },
            Self::PrintString => NodeKindData::PrintString,
            Self::FormatText { arguments } => NodeKindData::FormatText {
                arguments: arguments.encode(c)?,
            },
            Self::Append => NodeKindData::Append,
            Self::Timeline(curve) => NodeKindData::Timeline {
                curve: curve.encode().encode(c)?,
            },
            Self::MathExpression(expr) => NodeKindData::MathExpression {
                expression: expr.source().to_owned().encode(c)?,
            },
            Self::SubGraph {
                graph,
                entry,
                output_pin,
                output_ty,
                input_map,
            } => NodeKindData::SubGraph {
                graph: graph.encode(c)?,
                entry: entry.encode(c)?,
                output_pin: output_pin.encode(c)?,
                output_ty: output_ty.encode(c)?,
                input_map: input_map.encode(c)?,
            },
            Self::Output { name, expected } => NodeKindData::Output {
                name: name.encode(c)?,
                expected: expected.encode(c)?,
            },
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            NodeKindData::GetLocal { variable, ty } => Self::GetLocal {
                variable: <def::LocalVariableId>::decode(variable, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::SetLocal { variable, ty } => Self::SetLocal {
                variable: <def::LocalVariableId>::decode(variable, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::ArrayMake { ty, element, count } => Self::ArrayMake {
                ty: <bp::TypeKey>::decode(ty, c)?,
                element: <ValueType>::decode(element, c)?,
                count: <u32>::decode(count, c)?,
            },
            NodeKindData::ArrayGet { ty, element } => Self::ArrayGet {
                ty: <bp::TypeKey>::decode(ty, c)?,
                element: <ValueType>::decode(element, c)?,
            },
            NodeKindData::ArraySet { ty, element } => Self::ArraySet {
                ty: <bp::TypeKey>::decode(ty, c)?,
                element: <ValueType>::decode(element, c)?,
            },
            NodeKindData::StructMake { ty, fields } => Self::StructMake {
                ty: <bp::TypeKey>::decode(ty, c)?,
                fields: <BTreeMap<def::FieldId, ValueType>>::decode(fields, c)?,
            },
            NodeKindData::StructGet {
                ty,
                field,
                field_type,
            } => Self::StructGet {
                ty: <bp::TypeKey>::decode(ty, c)?,
                field: <def::FieldId>::decode(field, c)?,
                field_type: <ValueType>::decode(field_type, c)?,
            },
            NodeKindData::StructSet {
                ty,
                field,
                field_type,
            } => Self::StructSet {
                ty: <bp::TypeKey>::decode(ty, c)?,
                field: <def::FieldId>::decode(field, c)?,
                field_type: <ValueType>::decode(field_type, c)?,
            },
            NodeKindData::EnumConst { ty, variant } => Self::EnumConst {
                ty: <bp::TypeKey>::decode(ty, c)?,
                variant: <def::VariantId>::decode(variant, c)?,
            },
            NodeKindData::EnumIs { ty, variant } => Self::EnumIs {
                ty: <bp::TypeKey>::decode(ty, c)?,
                variant: <def::VariantId>::decode(variant, c)?,
            },
            NodeKindData::ForEach { ty, body } => Self::ForEach {
                ty: <bp::TypeKey>::decode(ty, c)?,
                body: <bp::EntryKey>::decode(body, c)?,
            },
            NodeKindData::BeginPlay => Self::BeginPlay,
            NodeKindData::Branch => Self::Branch,
            NodeKindData::SwitchOnInt {
                start_index,
                has_default,
                cases,
            } => Self::FlowControl(FlowControl::SwitchOnInt {
                start_index,
                has_default,
                cases: Vec::<String>::decode(cases, c)?,
            }),
            NodeKindData::SwitchOnString {
                has_default,
                case_sensitive,
                cases,
            } => Self::FlowControl(FlowControl::SwitchOnString {
                has_default,
                case_sensitive,
                cases: Vec::<(String, String)>::decode(cases, c)?,
            }),
            NodeKindData::Sequence { outputs } => Self::FlowControl(FlowControl::Sequence {
                outputs: Vec::<String>::decode(outputs, c)?,
            }),
            NodeKindData::MultiGate { outputs } => Self::FlowControl(FlowControl::MultiGate {
                outputs: Vec::<String>::decode(outputs, c)?,
            }),
            NodeKindData::DoN => Self::FlowControl(FlowControl::DoN),
            NodeKindData::DoOnce => Self::FlowControl(FlowControl::DoOnce),
            NodeKindData::FlipFlop => Self::FlowControl(FlowControl::FlipFlop),
            NodeKindData::ForLoop => Self::FlowControl(FlowControl::ForLoop),
            NodeKindData::ForLoopWithBreak => Self::FlowControl(FlowControl::ForLoopWithBreak),
            NodeKindData::Gate => Self::FlowControl(FlowControl::Gate),
            NodeKindData::WhileLoop => Self::FlowControl(FlowControl::WhileLoop),
            NodeKindData::Delay => Self::Delay,
            NodeKindData::Input { name, ty } => Self::Input {
                name: <String>::decode(name, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::Const { value } => Self::Const {
                value: <Value>::decode(value, c)?,
            },
            NodeKindData::Add => Self::Add,
            NodeKindData::Mul => Self::Mul,
            NodeKindData::Subtract => Self::Subtract,
            NodeKindData::Divide => Self::Divide,
            NodeKindData::Equal => Self::Equal,
            NodeKindData::Compare { mode } => Self::Compare {
                mode: <def::CompareMode>::decode(mode, c)?,
            },
            NodeKindData::Less => Self::Less,
            NodeKindData::Not => Self::Not,
            NodeKindData::And => Self::And,
            NodeKindData::Or => Self::Or,
            NodeKindData::NearlyEqual => Self::NearlyEqual,
            NodeKindData::Clamp => Self::Clamp,
            NodeKindData::Select => Self::Select,
            NodeKindData::SelectInt => Self::SelectInt,
            NodeKindData::Cast { ty } => Self::Cast {
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::GetVariable { variable, ty } => Self::GetVariable {
                variable: <VariableId>::decode(variable, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::SetVariable { variable, ty } => Self::SetVariable {
                variable: <VariableId>::decode(variable, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::SelfValue => Self::SelfValue,
            NodeKindData::OwnerValue => Self::OwnerValue,
            NodeKindData::GetBinding { binding, ty } => Self::GetBinding {
                binding: <BindingId>::decode(binding, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::LibraryFunction { call } => Self::LibraryFunction {
                call: <Arc<bp::CompiledLibraryCall>>::decode(call, c)?,
            },
            NodeKindData::LibraryTask { call } => Self::LibraryTask {
                call: <Arc<bp::CompiledLibraryCall>>::decode(call, c)?,
            },
            NodeKindData::HostQuery {
                operation,
                inputs,
                outputs,
            } => Self::HostQuery {
                operation: <HostOperation>::decode(operation, c)?,
                inputs: <BTreeMap<String, ValueType>>::decode(inputs, c)?,
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::HostCommand {
                operation,
                inputs,
                outputs,
            } => Self::HostCommand {
                operation: <HostOperation>::decode(operation, c)?,
                inputs: <BTreeMap<String, ValueType>>::decode(inputs, c)?,
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::HostTask {
                operation,
                inputs,
                outputs,
            } => Self::HostTask {
                operation: <HostOperation>::decode(operation, c)?,
                inputs: <BTreeMap<String, ValueType>>::decode(inputs, c)?,
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::EmitEvent { event, inputs } => Self::EmitEvent {
                event: <EventId>::decode(event, c)?,
                inputs: <BTreeMap<String, ValueType>>::decode(inputs, c)?,
            },
            NodeKindData::WaitEvent { event, outputs } => Self::WaitEvent {
                event: <EventId>::decode(event, c)?,
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::Yield => Self::Yield,
            NodeKindData::CallFunction {
                export,
                purity,
                inputs,
                outputs,
            } => Self::CallFunction {
                export: <ExportId>::decode(export, c)?,
                purity: <def::FunctionPurity>::decode(purity, c)?,
                inputs: <BTreeMap<String, ValueType>>::decode(inputs, c)?,
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::CallTask {
                export,
                inputs,
                outputs,
            } => Self::CallTask {
                export: <ExportId>::decode(export, c)?,
                inputs: <BTreeMap<String, ValueType>>::decode(inputs, c)?,
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::PublicCall {
                import,
                inputs,
                outputs,
            } => Self::PublicCall {
                import: <def::ImportId>::decode(import, c)?,
                inputs: <BTreeMap<String, ValueType>>::decode(inputs, c)?,
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::GetPublicProperty { import, port, ty } => Self::GetPublicProperty {
                import: <def::ImportId>::decode(import, c)?,
                port: <def::PortId>::decode(port, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::SubscribePublicSignal { import, event } => Self::SubscribePublicSignal {
                import: <def::ImportId>::decode(import, c)?,
                event: <EventId>::decode(event, c)?,
            },
            NodeKindData::Return { outputs } => Self::Return {
                outputs: <BTreeMap<String, ValueType>>::decode(outputs, c)?,
            },
            NodeKindData::Conditional => Self::Conditional,
            NodeKindData::Loop => Self::Loop,
            NodeKindData::Event { name, ty } => Self::Event {
                name: <String>::decode(name, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::AsyncWait { key, ty } => Self::AsyncWait {
                key: <String>::decode(key, c)?,
                ty: <ValueType>::decode(ty, c)?,
            },
            NodeKindData::ConsoleLog { prefix } => Self::ConsoleLog {
                prefix: <Option<String>>::decode(prefix, c)?,
            },
            NodeKindData::PrintString => Self::PrintString,
            NodeKindData::FormatText { arguments } => Self::FormatText {
                arguments: <usize>::decode(arguments, c)?,
            },
            NodeKindData::Append => Self::Append,
            NodeKindData::Timeline { curve } => Self::Timeline(Arc::new(
                def::TimelineDefinition::parse(&String::decode(curve, c)?)?,
            )),
            NodeKindData::MathExpression { expression } => Self::MathExpression(Arc::new(
                def::MathExpression::parse(&String::decode(expression, c)?)?,
            )),
            NodeKindData::SubGraph {
                graph,
                entry,
                output_pin,
                output_ty,
                input_map,
            } => Self::SubGraph {
                graph: <Arc<Graph>>::decode(graph, c)?,
                entry: <String>::decode(entry, c)?,
                output_pin: <String>::decode(output_pin, c)?,
                output_ty: <ValueType>::decode(output_ty, c)?,
                input_map: <HashMap<String, String>>::decode(input_map, c)?,
            },
            NodeKindData::Output { name, expected } => Self::Output {
                name: <String>::decode(name, c)?,
                expected: <ValueType>::decode(expected, c)?,
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum CompiledBindingRequirementData {
    Local {
        object_kind: <ObjectKind as Codec>::Data,
    },
    Resource {
        resource_kind: <ResourceKind as Codec>::Data,
    },
}
impl Codec for CompiledBindingRequirement {
    type Data = CompiledBindingRequirementData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Local { object_kind } => CompiledBindingRequirementData::Local {
                object_kind: object_kind.encode(c)?,
            },
            Self::Resource { resource_kind } => CompiledBindingRequirementData::Resource {
                resource_kind: resource_kind.encode(c)?,
            },
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            CompiledBindingRequirementData::Local { object_kind } => Self::Local {
                object_kind: <ObjectKind>::decode(object_kind, c)?,
            },
            CompiledBindingRequirementData::Resource { resource_kind } => Self::Resource {
                resource_kind: <ResourceKind>::decode(resource_kind, c)?,
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum ResolvedBindingData {
    Resource(<FrozenResourceRef as Codec>::Data),
    Local(<OwnerLocalSource as Codec>::Data),
}
impl Codec for ResolvedBinding {
    type Data = ResolvedBindingData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Resource(f0) => ResolvedBindingData::Resource(f0.encode(c)?),
            Self::Local(f0) => ResolvedBindingData::Local(f0.encode(c)?),
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            ResolvedBindingData::Resource(f0) => {
                Self::Resource(<FrozenResourceRef>::decode(f0, c)?)
            }
            ResolvedBindingData::Local(f0) => Self::Local(<OwnerLocalSource>::decode(f0, c)?),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum DebugSourceKindData {
    Authored,
    GeneratedDefault,
    ImportedProjection,
    ParameterBinding,
}
impl Codec for DebugSourceKind {
    type Data = DebugSourceKindData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(match self {
            Self::Authored => DebugSourceKindData::Authored,
            Self::GeneratedDefault => DebugSourceKindData::GeneratedDefault,
            Self::ImportedProjection => DebugSourceKindData::ImportedProjection,
            Self::ParameterBinding => DebugSourceKindData::ParameterBinding,
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(match data {
            DebugSourceKindData::Authored => Self::Authored,
            DebugSourceKindData::GeneratedDefault => Self::GeneratedDefault,
            DebugSourceKindData::ImportedProjection => Self::ImportedProjection,
            DebugSourceKindData::ParameterBinding => Self::ParameterBinding,
        })
    }
}
