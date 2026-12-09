//! 实际NodeProperty与默认节点共享的借用来源。默认数据只在这里声明，
//! owning NodeData/属性字符串与Pin ID格式化均在调用者原预算回调之后产生。
use crate::*;
use serde::{
    Serialize, Serializer,
    ser::{SerializeSeq, SerializeStruct},
};
use std::{collections::BTreeMap, fmt, mem::size_of};

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PrintStringPropertyRef<'a> {
    pub text: &'a str,
    pub print_to_screen: bool,
    pub print_to_log: bool,
    pub color: PrintStringColor,
    pub duration: f64,
    pub key: &'a str,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct CollectionPropertyRef {
    pub ty: Option<PinType>,
    pub field: Option<FieldId>,
    pub variant: Option<VariantId>,
    pub body: Option<ExportId>,
    pub count: u32,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct HostCallPropertyRef {
    pub operation: Option<HostOperation>,
    pub version: u32,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct PublicInterfacePropertyRef {
    pub import: Option<ImportId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<EventId>,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct LibraryCallPropertyRef<'a> {
    pub import: Option<LibraryImportId>,
    pub function_id: &'a str,
    #[serde(skip_serializing_if = "LibraryErrorMode::is_propagate")]
    pub error_mode: LibraryErrorMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_target: Option<LibraryContextTarget>,
    #[serde(serialize_with = "crate::function_library::author_value_codec::map::serialize")]
    pub input_overrides: &'a BTreeMap<PortId, AuthorValue>,
    #[serde(serialize_with = "crate::function_library::author_value_codec::map::serialize")]
    pub parameter_overrides: &'a BTreeMap<FieldId, AuthorValue>,
}
/// 一个property视图，同时用于当前记录与默认来源；没有Default专用节点名单。
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum NodePropertyRef<'a> {
    Float(f64),
    Integer(i64),
    Text(&'a str),
    Boolean(bool),
    Color([f32; 4]),
    Vector([f64; 3]),
    Object(&'a str),
    Duration(f64),
    PrintString(PrintStringPropertyRef<'a>),
    Variable(Option<VariableId>),
    Local(Option<LocalVariableId>),
    Collection(CollectionPropertyRef),
    Event(Option<EventId>),
    Parameter(Option<PortId>),
    Binding(Option<BindingId>),
    Export(Option<ExportId>),
    Type(PinType),
    Comparison(CompareMode),
    HostCall(HostCallPropertyRef),
    LibraryCall(LibraryCallPropertyRef<'a>),
    PublicInterface(PublicInterfacePropertyRef),
    None,
    FlowOutputs(FlowOutputLayoutRef<'a>),
}
impl NodeProperty {
    /// 不clone String/map/作者值；不求值、不格式化引用，也不创建候选属性。
    pub fn borrowed_source(&self) -> NodePropertyRef<'_> {
        match self {
            Self::Float(v) => NodePropertyRef::Float(*v),
            Self::Integer(v) => NodePropertyRef::Integer(*v),
            Self::Text(v) => NodePropertyRef::Text(v),
            Self::Boolean(v) => NodePropertyRef::Boolean(*v),
            Self::Color(v) => NodePropertyRef::Color(*v),
            Self::Vector(v) => NodePropertyRef::Vector(*v),
            Self::Object(v) => NodePropertyRef::Object(v),
            Self::Duration(v) => NodePropertyRef::Duration(*v),
            Self::PrintString(v) => NodePropertyRef::PrintString(PrintStringPropertyRef {
                text: &v.text,
                print_to_screen: v.print_to_screen,
                print_to_log: v.print_to_log,
                color: v.color,
                duration: v.duration,
                key: &v.key,
            }),
            Self::Variable(v) => NodePropertyRef::Variable(*v),
            Self::Local(v) => NodePropertyRef::Local(*v),
            Self::Collection(v) => NodePropertyRef::Collection(CollectionPropertyRef {
                ty: v.ty,
                field: v.field,
                variant: v.variant,
                body: v.body,
                count: v.count,
            }),
            Self::Event(v) => NodePropertyRef::Event(*v),
            Self::Parameter(v) => NodePropertyRef::Parameter(*v),
            Self::Binding(v) => NodePropertyRef::Binding(*v),
            Self::Export(v) => NodePropertyRef::Export(*v),
            Self::Type(v) => NodePropertyRef::Type(*v),
            Self::Comparison(v) => NodePropertyRef::Comparison(*v),
            Self::HostCall(v) => NodePropertyRef::HostCall(HostCallPropertyRef {
                operation: v.operation,
                version: v.version,
            }),
            Self::LibraryCall(v) => NodePropertyRef::LibraryCall(LibraryCallPropertyRef {
                import: v.import,
                function_id: &v.function_id,
                error_mode: v.error_mode,
                context_target: v.context_target,
                input_overrides: &v.input_overrides,
                parameter_overrides: &v.parameter_overrides,
            }),
            Self::PublicInterface(v) => {
                NodePropertyRef::PublicInterface(PublicInterfacePropertyRef {
                    import: v.import,
                    event: v.event,
                })
            }
            Self::FlowOutputs(layout) => NodePropertyRef::FlowOutputs(layout.borrowed()),
            Self::None => NodePropertyRef::None,
        }
    }
}
impl NodePropertyRef<'_> {
    /// Utility owning conversion；正式默认节点只能在try_materialize的原预算内调用。
    pub fn to_owned(self) -> NodeProperty {
        match self {
            Self::Float(v) => NodeProperty::Float(v),
            Self::Integer(v) => NodeProperty::Integer(v),
            Self::Text(v) => NodeProperty::Text(v.to_owned()),
            Self::Boolean(v) => NodeProperty::Boolean(v),
            Self::Color(v) => NodeProperty::Color(v),
            Self::Vector(v) => NodeProperty::Vector(v),
            Self::Object(v) => NodeProperty::Object(v.to_owned()),
            Self::Duration(v) => NodeProperty::Duration(v),
            Self::PrintString(v) => NodeProperty::PrintString(PrintStringProperty {
                text: v.text.to_owned(),
                print_to_screen: v.print_to_screen,
                print_to_log: v.print_to_log,
                color: v.color,
                duration: v.duration,
                key: v.key.to_owned(),
            }),
            Self::Variable(v) => NodeProperty::Variable(v),
            Self::Local(v) => NodeProperty::Local(v),
            Self::Collection(v) => NodeProperty::Collection(CollectionProperty {
                ty: v.ty,
                field: v.field,
                variant: v.variant,
                body: v.body,
                count: v.count,
            }),
            Self::Event(v) => NodeProperty::Event(v),
            Self::Parameter(v) => NodeProperty::Parameter(v),
            Self::Binding(v) => NodeProperty::Binding(v),
            Self::Export(v) => NodeProperty::Export(v),
            Self::Type(v) => NodeProperty::Type(v),
            Self::Comparison(v) => NodeProperty::Comparison(v),
            Self::HostCall(v) => NodeProperty::HostCall(HostCallProperty {
                operation: v.operation,
                version: v.version,
            }),
            Self::LibraryCall(v) => NodeProperty::LibraryCall(LibraryCallProperty {
                import: v.import,
                function_id: v.function_id.to_owned(),
                error_mode: v.error_mode,
                context_target: v.context_target,
                input_overrides: v.input_overrides.clone(),
                parameter_overrides: v.parameter_overrides.clone(),
            }),
            Self::PublicInterface(v) => NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: v.import,
                event: v.event,
            }),
            Self::FlowOutputs(layout) => NodeProperty::FlowOutputs(layout.to_owned()),
            Self::None => NodeProperty::None,
        }
    }
}
static EMPTY_INPUTS: BTreeMap<PortId, AuthorValue> = BTreeMap::new();
static EMPTY_PARAMETERS: BTreeMap<FieldId, AuthorValue> = BTreeMap::new();
pub fn default_print_string_source() -> PrintStringPropertyRef<'static> {
    PrintStringPropertyRef {
        text: "Hello Cell",
        print_to_screen: true,
        print_to_log: true,
        color: PrintStringColor::Cyan,
        duration: 2.,
        key: "",
    }
}
pub fn default_host_call_source() -> HostCallPropertyRef {
    HostCallPropertyRef {
        operation: None,
        version: 1,
    }
}
impl PrintStringPropertyRef<'_> {
    pub fn to_owned(self) -> PrintStringProperty {
        PrintStringProperty {
            text: self.text.to_owned(),
            print_to_screen: self.print_to_screen,
            print_to_log: self.print_to_log,
            color: self.color,
            duration: self.duration,
            key: self.key.to_owned(),
        }
    }
}
impl HostCallPropertyRef {
    pub fn to_owned(self) -> HostCallProperty {
        HostCallProperty {
            operation: self.operation,
            version: self.version,
        }
    }
}
/// 唯一领域默认switch。预算与RowSource只能消费下面的借用描述，不复制此表。
pub fn default_property_source(template: NodeTemplate) -> NodePropertyRef<'static> {
    match template {
        template if template.has_editable_flow_outputs() => {
            NodePropertyRef::FlowOutputs(FlowOutputLayoutRef::for_template(template))
        }
        NodeTemplate::Boolean | NodeTemplate::Branch => NodePropertyRef::Boolean(true),
        NodeTemplate::Integer => NodePropertyRef::Integer(1),
        NodeTemplate::Float => NodePropertyRef::Float(1.0),
        NodeTemplate::String | NodeTemplate::Text => NodePropertyRef::Text("Hello Cell"),
        NodeTemplate::Name => NodePropertyRef::Text("None"),
        NodeTemplate::Color => NodePropertyRef::Color([1.; 4]),
        NodeTemplate::Vector => NodePropertyRef::Vector([0.; 3]),
        NodeTemplate::Object => NodePropertyRef::Object("None"),
        NodeTemplate::PrintString => NodePropertyRef::PrintString(default_print_string_source()),
        NodeTemplate::FormatText => NodePropertyRef::Text("Value: {0}"),
        NodeTemplate::Timeline => NodePropertyRef::Text(crate::DEFAULT_TIMELINE),
        NodeTemplate::MathExpression => NodePropertyRef::Text(crate::DEFAULT_MATH_EXPRESSION),
        NodeTemplate::Delay => NodePropertyRef::Duration(0.2),
        NodeTemplate::GetVariable | NodeTemplate::SetVariable => NodePropertyRef::Variable(None),
        NodeTemplate::GetLocal | NodeTemplate::SetLocal => NodePropertyRef::Local(None),
        NodeTemplate::ArrayMake
        | NodeTemplate::ArrayGet
        | NodeTemplate::ArraySet
        | NodeTemplate::StructMake
        | NodeTemplate::StructGet
        | NodeTemplate::StructSet
        | NodeTemplate::EnumConst
        | NodeTemplate::EnumIs
        | NodeTemplate::ForEach => NodePropertyRef::Collection(CollectionPropertyRef {
            ty: None,
            field: None,
            variant: None,
            body: None,
            count: 0,
        }),
        NodeTemplate::EventParameter => NodePropertyRef::Parameter(None),
        NodeTemplate::GetBinding => NodePropertyRef::Binding(None),
        NodeTemplate::EmitEvent | NodeTemplate::WaitEvent => NodePropertyRef::Event(None),
        NodeTemplate::FunctionEntry
        | NodeTemplate::CallFunction
        | NodeTemplate::CallTask
        | NodeTemplate::Return => NodePropertyRef::Export(None),
        NodeTemplate::PublicCall
        | NodeTemplate::GetPublicProperty
        | NodeTemplate::SetPublicProperty
        | NodeTemplate::SubscribePublicSignal => {
            NodePropertyRef::PublicInterface(PublicInterfacePropertyRef {
                import: None,
                event: None,
            })
        }
        NodeTemplate::Convert => NodePropertyRef::Type(PinType::String),
        NodeTemplate::Compare => NodePropertyRef::Comparison(CompareMode::Equal),
        NodeTemplate::HostQuery | NodeTemplate::HostCommand | NodeTemplate::HostTask => {
            NodePropertyRef::HostCall(default_host_call_source())
        }
        NodeTemplate::LibraryCall => NodePropertyRef::LibraryCall(LibraryCallPropertyRef {
            import: None,
            function_id: "",
            error_mode: LibraryErrorMode::Propagate,
            context_target: None,
            input_overrides: &EMPTY_INPUTS,
            parameter_overrides: &EMPTY_PARAMETERS,
        }),
        _ => NodePropertyRef::None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DefaultNodePreparationCost {
    pub work_units: u64,
    pub staged_bytes: u64,
    pub resident_bytes: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DefaultNodeMetrics {
    pub native_bytes: u64,
    pub compact_bytes: u64,
    pub work_units: u64,
    pub temporary_bytes: u64,
    pub pins: u64,
    pub dynamic_pins: u64,
    pub id_input_bytes: u64,
}
#[derive(Debug)]
pub enum DefaultNodeBuildError<E> {
    Reservation(E),
    Definition(DefinitionError),
}
/// 不含任何owning作者字段；Pin布局也只是同一SignatureRecipe的固定栈描述。
pub struct DefaultNodeSource {
    id: NodeId,
    template: NodeTemplate,
    title: &'static str,
    enabled: bool,
    property: NodePropertyRef<'static>,
    format_text_arguments: usize,
    pins: SignatureRecipe<'static>,
    dynamic: bool,
}
impl NodeData {
    pub fn default_source(id: NodeId, template: NodeTemplate) -> DefaultNodeSource {
        let property = default_property_source(template);
        let (pins, dynamic) = if let NodePropertyRef::Type(ty) = property {
            (
                crate::signature::conversion_signature_recipe(ty)
                    .expect("default conversion signature"),
                true,
            )
        } else {
            (
                crate::signature::declared_pin_layout_recipe(template, 1, id)
                    .expect("declared default pin layout"),
                template.has_editable_flow_outputs()
                    || matches!(template, NodeTemplate::MathExpression | NodeTemplate::Timeline),
            )
        };
        DefaultNodeSource {
            id,
            template,
            title: template.title(),
            enabled: true,
            property,
            format_text_arguments: 1,
            pins,
            dynamic,
        }
    }
}
impl DefaultNodeSource {
    pub fn id(&self) -> NodeId {
        self.id
    }
    pub fn template(&self) -> NodeTemplate {
        self.template
    }
    pub fn title(&self) -> &str {
        self.title
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn property(&self) -> NodePropertyRef<'_> {
        self.property
    }
    pub fn format_text_arguments(&self) -> usize {
        self.format_text_arguments
    }
    pub fn pins(&self) -> &SignatureRecipe<'static> {
        &self.pins
    }
    pub fn has_dynamic_inventory(&self) -> bool {
        self.dynamic
    }
    pub fn pin_count(&self) -> Result<usize, DefinitionError> {
        self.pins.static_pin_count()
    }
    pub fn visit_pins(
        &self,
        visit: impl FnMut(crate::BorrowedPinDefinition<'_>),
    ) -> Result<(), DefinitionError> {
        self.pins.visit_borrowed_pins(visit)
    }
}
pub struct MeasuredDefaultNode<'a> {
    source: &'a DefaultNodeSource,
    metrics: DefaultNodeMetrics,
}
impl MeasuredDefaultNode<'_> {
    pub fn metrics(&self) -> DefaultNodeMetrics {
        self.metrics
    }
}
fn plus(a: u64, b: u64) -> Result<u64, DefinitionError> {
    a.checked_add(b).ok_or(DefinitionError::Budget)
}
fn times(a: u64, b: u64) -> Result<u64, DefinitionError> {
    a.checked_mul(b).ok_or(DefinitionError::Budget)
}
fn text_heap(value: &str) -> Result<u64, DefinitionError> {
    plus(times(value.len() as u64, 2)?, 32)
}
fn default_property_heap(value: NodePropertyRef<'_>) -> Result<u64, DefinitionError> {
    match value {
        NodePropertyRef::Text(v) | NodePropertyRef::Object(v) => text_heap(v),
        NodePropertyRef::PrintString(v) => plus(text_heap(v.text)?, text_heap(v.key)?),
        NodePropertyRef::FlowOutputs(v) => times(
            v.outputs.len() as u64,
            (size_of::<FlowOutput>() + 32) as u64,
        ),
        NodePropertyRef::LibraryCall(v) => {
            if !v.input_overrides.is_empty() || !v.parameter_overrides.is_empty() {
                return Err(DefinitionError::InvalidDeclaration(
                    "default library call must use its declared empty overrides".into(),
                ));
            }
            text_heap(v.function_id)
        }
        _ => Ok(0),
    }
}
/// 先预付metadata，再预付derive格式化scratch/序列化遍历，才计算compact上界。
/// 不创建NodeData、Pin Vec、Editor或JSON树；Error保留原reservation类型。
pub fn measure_default_node<'a, E>(
    source: &'a DefaultNodeSource,
    mut reserve: impl FnMut(DefaultNodePreparationCost) -> Result<(), E>,
) -> Result<MeasuredDefaultNode<'a>, DefaultNodeBuildError<E>> {
    reserve(DefaultNodePreparationCost {
        work_units: (size_of::<DefaultNodeSource>() * 4) as u64,
        ..Default::default()
    })
    .map_err(DefaultNodeBuildError::Reservation)?;
    let pins = source
        .pin_count()
        .map_err(DefaultNodeBuildError::Definition)?;
    reserve(DefaultNodePreparationCost {
        work_units: (pins as u64)
            .checked_mul(size_of::<PinDefinition>() as u64)
            .ok_or(DefaultNodeBuildError::Definition(DefinitionError::Budget))?,
        ..Default::default()
    })
    .map_err(DefaultNodeBuildError::Reservation)?;
    let mut id_bytes = 0u64;
    let mut dynamic_text = 0u64;
    let mut failure = None;
    source
        .visit_pins(|pin| {
            if failure.is_some() {
                return;
            }
            match plus(id_bytes, 4 + pin.id.len() as u64) {
                Ok(next) => id_bytes = next,
                Err(error) => {
                    failure = Some(error);
                    return;
                }
            }
            if source.dynamic {
                match text_heap(pin.id)
                    .and_then(|id| plus(id, text_heap(pin.label)?))
                    .and_then(|bytes| plus(dynamic_text, bytes))
                {
                    Ok(next) => dynamic_text = next,
                    Err(error) => failure = Some(error),
                }
            }
        })
        .map_err(DefaultNodeBuildError::Definition)?;
    if let Some(error) = failure {
        return Err(DefaultNodeBuildError::Definition(error));
    }
    let mut native = plus(
        size_of::<NodeData>() as u64 + 32,
        plus(
            text_heap(source.title)?,
            default_property_heap(source.property)?,
        )?,
    )
    .map_err(DefaultNodeBuildError::Definition)?;
    if pins > 0 {
        native = plus(
            native,
            plus(times(pins as u64, size_of::<BlueprintPinId>() as u64)?, 256)?,
        )
        .map_err(DefaultNodeBuildError::Definition)?;
    }
    if source.dynamic {
        native = plus(
            native,
            plus(
                times(pins as u64, size_of::<PinDefinition>() as u64)?,
                plus(dynamic_text, 256)?,
            )?,
        )
        .map_err(DefaultNodeBuildError::Definition)?;
    }
    let work = plus(
        times(native, 8)?,
        plus(times(id_bytes, 80)?, (pins as u64) * 512)?,
    )
    .map_err(DefaultNodeBuildError::Definition)?;
    reserve(DefaultNodePreparationCost {
        work_units: work,
        staged_bytes: id_bytes,
        resident_bytes: 0,
    })
    .map_err(DefaultNodeBuildError::Reservation)?;
    let mut compact = Compact(0);
    DefaultCodec(source)
        .serialize(&mut compact)
        .map_err(|_| DefaultNodeBuildError::Definition(DefinitionError::Budget))?;
    let metrics = DefaultNodeMetrics {
        native_bytes: native,
        compact_bytes: compact.0,
        work_units: plus(work, times(compact.0, 4)?).map_err(DefaultNodeBuildError::Definition)?,
        temporary_bytes: id_bytes,
        pins: pins as u64,
        dynamic_pins: if source.dynamic { pins as u64 } else { 0 },
        id_input_bytes: id_bytes,
    };
    Ok(MeasuredDefaultNode { source, metrics })
}
pub fn try_materialize_default_node<E>(
    measured: MeasuredDefaultNode<'_>,
    mut reserve: impl FnMut(DefaultNodePreparationCost) -> Result<(), E>,
) -> Result<NodeData, DefaultNodeBuildError<E>> {
    let m = measured.metrics;
    reserve(DefaultNodePreparationCost {
        work_units: m.work_units,
        staged_bytes: plus(m.native_bytes, m.temporary_bytes)
            .map_err(DefaultNodeBuildError::Definition)?,
        resident_bytes: m.native_bytes,
    })
    .map_err(DefaultNodeBuildError::Reservation)?;
    emit_default_node(measured.source).map_err(DefaultNodeBuildError::Definition)
}
fn emit_default_node(source: &DefaultNodeSource) -> Result<NodeData, DefinitionError> {
    let mut pins = Vec::with_capacity(source.pin_count()?);
    source.visit_pins(|pin| pins.push(derive_pin(source.id, pin.id)))?;
    let dynamic_pins = if source.dynamic {
        source.pins.emit()?
    } else {
        Vec::new()
    };
    Ok(NodeData {
        id: source.id,
        template: source.template,
        title: source.title.to_owned(),
        enabled: source.enabled,
        property: source.property.to_owned(),
        format_text_arguments: source.format_text_arguments,
        pins,
        dynamic_pins,
    })
}
/// 原new的明确utility入口；正式producer使用measure/try_materialize。
pub(crate) fn materialize_default_node_utility(source: &DefaultNodeSource) -> NodeData {
    emit_default_node(source).expect("declared default node")
}
/// 一次额外codec遍历的借用view。它不授权作者写入，也不复用已消耗的scratch信用。
pub struct PreparedDefaultNodeCodec<'a>(DefaultCodec<'a>);
impl Serialize for PreparedDefaultNodeCodec<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}
impl MeasuredDefaultNode<'_> {
    pub fn prepare_codec_view<E>(
        &self,
        mut reserve: impl FnMut(DefaultNodePreparationCost) -> Result<(), E>,
    ) -> Result<PreparedDefaultNodeCodec<'_>, E> {
        reserve(DefaultNodePreparationCost {
            work_units: self.metrics.work_units,
            staged_bytes: self.metrics.temporary_bytes,
            resident_bytes: 0,
        })?;
        Ok(PreparedDefaultNodeCodec(DefaultCodec(self.source)))
    }
}

fn derive_pin(node: NodeId, key: &str) -> BlueprintPinId {
    let mut input = String::with_capacity(4 + key.len());
    input.push_str("pin/");
    input.push_str(key);
    cell_id::NamespacedIdGenerator::new(*node.as_raw()).derive(input)
}
/// 只在measure已预付scratch后调用；没有公开的unprepared Serialize入口。
struct DefaultCodec<'a>(&'a DefaultNodeSource);
struct PinIdentities<'a>(&'a DefaultNodeSource);
impl Serialize for PinIdentities<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let count = self.0.pin_count().map_err(serde::ser::Error::custom)?;
        let mut seq = serializer.serialize_seq(Some(count))?;
        let mut result = Ok(());
        self.0
            .visit_pins(|pin| {
                if result.is_ok() {
                    result = seq.serialize_element(&derive_pin(self.0.id, pin.id));
                }
            })
            .map_err(serde::ser::Error::custom)?;
        result?;
        seq.end()
    }
}
struct DynamicPins<'a>(&'a DefaultNodeSource);
impl Serialize for DynamicPins<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let count = self.0.pin_count().map_err(serde::ser::Error::custom)?;
        let mut seq = serializer.serialize_seq(Some(count))?;
        let mut result = Ok(());
        self.0
            .visit_pins(|pin| {
                if result.is_ok() {
                    result = seq.serialize_element(&pin);
                }
            })
            .map_err(serde::ser::Error::custom)?;
        result?;
        seq.end()
    }
}
impl Serialize for DefaultCodec<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let source = self.0;
        let mut value =
            serializer.serialize_struct("NodeData", if source.dynamic { 8 } else { 7 })?;
        value.serialize_field("id", &source.id)?;
        value.serialize_field("template", &source.template)?;
        value.serialize_field("title", source.title)?;
        value.serialize_field("enabled", &source.enabled)?;
        value.serialize_field("property", &source.property)?;
        value.serialize_field("format_text_arguments", &source.format_text_arguments)?;
        value.serialize_field("pins", &PinIdentities(source))?;
        if source.dynamic {
            value.serialize_field("dynamic_pins", &DynamicPins(source))?;
        }
        value.end()
    }
}

impl<E> From<DefinitionError> for DefaultNodeBuildError<E> {
    fn from(error: DefinitionError) -> Self {
        Self::Definition(error)
    }
}
#[derive(Debug)]
struct SizeError;
impl fmt::Display for SizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("default source size overflow")
    }
}
impl std::error::Error for SizeError {}
impl serde::ser::Error for SizeError {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self
    }
}
struct Compact(u64);
impl Compact {
    fn add(&mut self, n: u64) -> Result<(), SizeError> {
        self.0 = self.0.checked_add(n).ok_or(SizeError)?;
        Ok(())
    }
    fn escaped(&mut self, value: &str) -> Result<(), SizeError> {
        for byte in value.bytes() {
            self.add(match byte {
                b'"' | b'\\' | 8 | 9 | 10 | 12 | 13 => 2,
                0..=31 => 6,
                _ => 1,
            })?;
        }
        Ok(())
    }
    fn string(&mut self, value: &str) -> Result<(), SizeError> {
        self.add(2)?;
        self.escaped(value)
    }
    fn unsigned(&mut self, mut value: u128) -> Result<(), SizeError> {
        let mut n = 1;
        while value >= 10 {
            n += 1;
            value /= 10;
        }
        self.add(n)
    }
}
struct Parts<'a> {
    counter: &'a mut Compact,
    count: usize,
    close: u64,
}
impl Parts<'_> {
    fn next(&mut self) -> Result<(), SizeError> {
        if self.count > 0 {
            self.counter.add(1)?;
        }
        self.count += 1;
        Ok(())
    }
    fn element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizeError> {
        self.next()?;
        value.serialize(&mut *self.counter)
    }
    fn field<T: ?Sized + Serialize>(&mut self, key: &str, value: &T) -> Result<(), SizeError> {
        self.next()?;
        self.counter.string(key)?;
        self.counter.add(1)?;
        value.serialize(&mut *self.counter)
    }
    fn end(self) -> Result<(), SizeError> {
        self.counter.add(self.close)
    }
}
impl<'a> Serializer for &'a mut Compact {
    type Ok = ();
    type Error = SizeError;
    type SerializeSeq = Parts<'a>;
    type SerializeTuple = Parts<'a>;
    type SerializeTupleStruct = Parts<'a>;
    type SerializeTupleVariant = Parts<'a>;
    type SerializeMap = Parts<'a>;
    type SerializeStruct = Parts<'a>;
    type SerializeStructVariant = Parts<'a>;
    fn serialize_bool(self, v: bool) -> Result<(), SizeError> {
        self.add(if v { 4 } else { 5 })
    }
    fn serialize_i8(self, v: i8) -> Result<(), SizeError> {
        self.serialize_i128(v as i128)
    }
    fn serialize_i16(self, v: i16) -> Result<(), SizeError> {
        self.serialize_i128(v as i128)
    }
    fn serialize_i32(self, v: i32) -> Result<(), SizeError> {
        self.serialize_i128(v as i128)
    }
    fn serialize_i64(self, v: i64) -> Result<(), SizeError> {
        self.serialize_i128(v as i128)
    }
    fn serialize_i128(self, v: i128) -> Result<(), SizeError> {
        if v < 0 {
            self.add(1)?;
        }
        self.unsigned(v.unsigned_abs())
    }
    fn serialize_u8(self, v: u8) -> Result<(), SizeError> {
        self.unsigned(v as u128)
    }
    fn serialize_u16(self, v: u16) -> Result<(), SizeError> {
        self.unsigned(v as u128)
    }
    fn serialize_u32(self, v: u32) -> Result<(), SizeError> {
        self.unsigned(v as u128)
    }
    fn serialize_u64(self, v: u64) -> Result<(), SizeError> {
        self.unsigned(v as u128)
    }
    fn serialize_u128(self, v: u128) -> Result<(), SizeError> {
        self.unsigned(v)
    }
    // 固定现serde_json有限浮点codec的24B上界；不是业务默认数字的格式白名单。
    fn serialize_f32(self, v: f32) -> Result<(), SizeError> {
        if !v.is_finite() {
            return Err(SizeError);
        }
        self.add(24)
    }
    fn serialize_f64(self, v: f64) -> Result<(), SizeError> {
        if !v.is_finite() {
            return Err(SizeError);
        }
        self.add(24)
    }
    fn serialize_char(self, v: char) -> Result<(), SizeError> {
        let mut buf = [0u8; 4];
        self.string(v.encode_utf8(&mut buf))
    }
    fn serialize_str(self, v: &str) -> Result<(), SizeError> {
        self.string(v)
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<(), SizeError> {
        let mut seq = self.serialize_seq(Some(v.len()))?;
        for byte in v {
            serde::ser::SerializeSeq::serialize_element(&mut seq, byte)?;
        }
        serde::ser::SerializeSeq::end(seq)
    }
    fn serialize_none(self) -> Result<(), SizeError> {
        self.add(4)
    }
    fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> Result<(), SizeError> {
        v.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), SizeError> {
        self.add(4)
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), SizeError> {
        self.add(4)
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        v: &'static str,
    ) -> Result<(), SizeError> {
        self.string(v)
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        v: &T,
    ) -> Result<(), SizeError> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        v: &T,
    ) -> Result<(), SizeError> {
        self.add(1)?;
        self.string(variant)?;
        self.add(1)?;
        v.serialize(&mut *self)?;
        self.add(1)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Parts<'a>, SizeError> {
        self.add(1)?;
        Ok(Parts {
            counter: self,
            count: 0,
            close: 1,
        })
    }
    fn serialize_tuple(self, n: usize) -> Result<Parts<'a>, SizeError> {
        self.serialize_seq(Some(n))
    }
    fn serialize_tuple_struct(self, _: &'static str, n: usize) -> Result<Parts<'a>, SizeError> {
        self.serialize_seq(Some(n))
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        n: usize,
    ) -> Result<Parts<'a>, SizeError> {
        self.add(1)?;
        self.string(variant)?;
        self.add(2)?;
        let _ = n;
        Ok(Parts {
            counter: self,
            count: 0,
            close: 2,
        })
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Parts<'a>, SizeError> {
        self.add(1)?;
        Ok(Parts {
            counter: self,
            count: 0,
            close: 1,
        })
    }
    fn serialize_struct(self, _: &'static str, n: usize) -> Result<Parts<'a>, SizeError> {
        self.serialize_map(Some(n))
    }
    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        n: usize,
    ) -> Result<Parts<'a>, SizeError> {
        self.add(1)?;
        self.string(variant)?;
        self.add(2)?;
        let _ = n;
        Ok(Parts {
            counter: self,
            count: 0,
            close: 2,
        })
    }
    fn collect_str<T: ?Sized + fmt::Display>(self, value: &T) -> Result<(), SizeError> {
        struct Counter<'a>(&'a mut Compact);
        impl fmt::Write for Counter<'_> {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                self.0.escaped(s).map_err(|_| fmt::Error)
            }
        }
        self.add(2)?;
        fmt::write(&mut Counter(self), format_args!("{value}")).map_err(|_| SizeError)
    }
}
macro_rules! sequence {($($trait:ident),*)=>{$(impl serde::ser::$trait for Parts<'_>{type Ok=();type Error=SizeError;fn serialize_element<T:?Sized+Serialize>(&mut self,value:&T)->Result<(),SizeError>{self.element(value)}fn end(self)->Result<(),SizeError>{Parts::end(self)}})*};}
sequence!(SerializeSeq, SerializeTuple);
impl serde::ser::SerializeTupleStruct for Parts<'_> {
    type Ok = ();
    type Error = SizeError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizeError> {
        self.element(value)
    }
    fn end(self) -> Result<(), SizeError> {
        Parts::end(self)
    }
}
impl serde::ser::SerializeTupleVariant for Parts<'_> {
    type Ok = ();
    type Error = SizeError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizeError> {
        self.element(value)
    }
    fn end(self) -> Result<(), SizeError> {
        Parts::end(self)
    }
}
impl serde::ser::SerializeMap for Parts<'_> {
    type Ok = ();
    type Error = SizeError;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizeError> {
        self.next()?;
        value.serialize(&mut *self.counter)?;
        self.counter.add(1)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), SizeError> {
        value.serialize(&mut *self.counter)
    }
    fn end(self) -> Result<(), SizeError> {
        Parts::end(self)
    }
}
impl serde::ser::SerializeStruct for Parts<'_> {
    type Ok = ();
    type Error = SizeError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), SizeError> {
        self.field(key, value)
    }
    fn end(self) -> Result<(), SizeError> {
        Parts::end(self)
    }
}
impl serde::ser::SerializeStructVariant for Parts<'_> {
    type Ok = ();
    type Error = SizeError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), SizeError> {
        self.field(key, value)
    }
    fn end(self) -> Result<(), SizeError> {
        Parts::end(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
    fn id() -> NodeId {
        NodeId::from_raw(cell_id::CellId::from_bytes([3; 16]).unwrap())
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn every_default_matches_existing_utility_node_and_derived_pin_order() {
        for template in NodeTemplate::ALL {
            let old = NodeData::new(id(), template);
            let source = NodeData::default_source(id(), template);
            let measured = measure_default_node(&source, |_| Ok::<_, ()>(())).unwrap();
            let metrics = measured.metrics();
            let actual = try_materialize_default_node(measured, |_| Ok::<_, ()>(())).unwrap();
            assert_eq!(actual, old, "{template:?}");
            assert_eq!(actual.pins, old.pins, "{template:?}");
            assert!(
                serde_json::to_vec(&actual).unwrap().len() as u64 <= metrics.compact_bytes,
                "{template:?}"
            );
            assert_eq!(metrics.pins, actual.pin_count() as u64);
            actual.validate().unwrap();
        }
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn actual_and_default_property_views_share_exact_current_codec() {
        for template in NodeTemplate::ALL {
            let property = NodeProperty::for_template(template);
            let borrowed = property.borrowed_source();
            assert_eq!(
                serde_json::to_vec(&property).unwrap(),
                serde_json::to_vec(&borrowed).unwrap(),
                "actual {template:?}"
            );
            let default = default_property_source(template);
            assert_eq!(
                serde_json::to_vec(&property).unwrap(),
                serde_json::to_vec(&default).unwrap(),
                "default {template:?}"
            );
            assert_eq!(default.to_owned(), property);
        }
        let pin = PortId::from_raw(*id().as_raw());
        let property = NodeProperty::LibraryCall(LibraryCallProperty {
            import: None,
            function_id: "".into(),
            input_overrides: BTreeMap::from([(pin, AuthorValue::Integer(i64::MIN))]),
            ..Default::default()
        });
        assert_eq!(
            serde_json::to_vec(&property).unwrap(),
            serde_json::to_vec(&property.borrowed_source()).unwrap()
        );
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn original_reservation_error_stops_metadata_and_first_owning_emit() {
        let source = NodeData::default_source(id(), NodeTemplate::PrintString);
        let result = measure_default_node(&source, |_| Err(71u8));
        assert!(matches!(
            result,
            Err(DefaultNodeBuildError::Reservation(71))
        ));
        let measured = measure_default_node(&source, |_| Ok::<_, u8>(())).unwrap();
        let result = try_materialize_default_node(measured, |_| Err(72u8));
        assert!(matches!(
            result,
            Err(DefaultNodeBuildError::Reservation(72))
        ));
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn compact_counter_overflow_and_float_upper_fail_closed() {
        let mut counter = Compact(u64::MAX);
        assert!(serde::Serialize::serialize("x", &mut counter).is_err());
        let mut counter = Compact(0);
        assert!(serde::Serialize::serialize(&f64::INFINITY, &mut counter).is_err());
        assert_eq!(plus(u64::MAX, 1), Err(DefinitionError::Budget));
        assert_eq!(times(u64::MAX, 2), Err(DefinitionError::Budget));
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn utility_cutover_keeps_independent_pin_key_contract_and_codec_view_is_paid() {
        let namespace = cell_id::NamespacedIdGenerator::new(*id().as_raw());
        for template in NodeTemplate::ALL {
            let node = NodeData::new(id(), template);
            let keys: Vec<&str> = if template == NodeTemplate::Convert {
                vec!["value", "out"]
            } else {
                (0..node.pin_count())
                    .map(|index| node_pin(template, 1, index).unwrap().id.as_ref())
                    .collect()
            };
            let expected: Vec<BlueprintPinId> = keys
                .into_iter()
                .map(|key| namespace.derive(format!("pin/{key}")))
                .collect();
            assert_eq!(node.pins, expected, "{template:?}");
        }
        let source = NodeData::default_source(id(), NodeTemplate::PrintString);
        let measured = measure_default_node(&source, |_| Ok::<_, u16>(())).unwrap();
        assert!(matches!(
            measured.prepare_codec_view(|_| Err(93u16)),
            Err(93)
        ));
        let view = measured.prepare_codec_view(|_| Ok::<_, u16>(())).unwrap();
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::to_value(NodeData::new(id(), NodeTemplate::PrintString)).unwrap()
        );
    }
}
