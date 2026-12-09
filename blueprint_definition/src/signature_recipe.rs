//! 签名的借用描述。描述构造不分配；实际 Pin 生成只在调用者已支付准备费用后执行。
use crate::*;
use std::borrow::Cow;
use std::sync::Arc;

/// 同一Recipe中的非生成key Pin借用；默认来源无需先emit PinDefinition Vec。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct BorrowedPinDefinition<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub data_type: PinType,
    pub direction: PinDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<PortId>,
}
/// 原记录的借用视图；覆盖一个已验证字段不需要复制 NodeData。
#[derive(Clone, Copy)]
pub struct SignatureNodeView<'a> {
    pub id: NodeId,
    pub template: NodeTemplate,
    pub property: &'a NodeProperty,
    pub format_text_arguments: usize,
}
impl<'a> From<&'a NodeData> for SignatureNodeView<'a> {
    fn from(node: &'a NodeData) -> Self {
        let NodeData {
            id,
            template,
            title: _,
            enabled: _,
            property,
            format_text_arguments,
            pins: _,
            dynamic_pins: _,
        } = node;
        Self {
            id: *id,
            template: *template,
            property,
            format_text_arguments: *format_text_arguments,
        }
    }
}

/// 只读 Host 签名，不要求为每次字段请求复制整个 Host 目录。
#[derive(Clone, Copy)]
pub struct HostSignatureRef<'a> {
    pub operation: HostOperation,
    pub version: u32,
    pub inputs: &'a [PinDefinition],
    pub outputs: &'a [PinDefinition],
}
pub trait HostSignatureSource {
    fn signature(&self, operation: HostOperation, version: u32) -> Option<HostSignatureRef<'_>>;
}
impl HostSignatureSource for [HostSignature] {
    fn signature(&self, operation: HostOperation, version: u32) -> Option<HostSignatureRef<'_>> {
        self.iter()
            .find(|s| s.operation == operation && s.version == version)
            .map(|s| HostSignatureRef {
                operation,
                version,
                inputs: &s.inputs,
                outputs: &s.outputs,
            })
    }
}

/// 数字统计绑定源 slice 的身份及其不可变生命周期，由已付费的打开/重建过程建立。
#[derive(Clone, Copy)]
pub enum SignatureSlice<'a> {
    Pins(&'a [PinDefinition]),
    Ports(&'a [PortDeclaration]),
    Callable(&'a [function_library::CallablePortSpec]),
    Fields(&'a [StructFieldDeclaration]),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SignatureSliceKey {
    pub kind: u8,
    pub address: usize,
    pub len: usize,
}
impl SignatureSlice<'_> {
    /// 只可在同一不可变来源 lease 内使用；不得跨替换/冷开持久化这个 key。
    pub fn key(self) -> SignatureSliceKey {
        match self {
            Self::Pins(v) => SignatureSliceKey {
                kind: 0,
                address: v.as_ptr() as usize,
                len: v.len(),
            },
            Self::Ports(v) => SignatureSliceKey {
                kind: 1,
                address: v.as_ptr() as usize,
                len: v.len(),
            },
            Self::Callable(v) => SignatureSliceKey {
                kind: 2,
                address: v.as_ptr() as usize,
                len: v.len(),
            },
            Self::Fields(v) => SignatureSliceKey {
                kind: 3,
                address: v.as_ptr() as usize,
                len: v.len(),
            },
        }
    }
    pub fn len(self) -> usize {
        self.key().len
    }
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
    /// 扫描真实来源；仅用于已支付相应访问费用的 metrics 工厂，预检用缓存 lookup。
    fn measure_shape(self) -> Result<SignatureShape, DefinitionError> {
        let mut shape = SignatureShape::default();
        match self {
            Self::Pins(v) => {
                for p in v {
                    shape.add_pin(p.direction, p.id.len(), p.label.len())?;
                }
            }
            Self::Ports(v) => {
                for p in v {
                    shape.add_pin(PinDirection::Input, display_len(p.id), p.name.len())?;
                }
            }
            Self::Callable(v) => {
                for p in v {
                    shape.add_pin(PinDirection::Input, generated_port_text_len(), p.name.len())?;
                    shape.generated_work = shape
                        .generated_work
                        .checked_add(p.key.len() as u64)
                        .ok_or(DefinitionError::Budget)?;
                }
            }
            Self::Fields(v) => {
                for p in v {
                    let n = display_len(p.id);
                    shape.add_pin(PinDirection::Input, n, n)?;
                }
            }
        }
        Ok(shape)
    }
}
/// 数字证明保留实际不可变来源的 lease，阻止旧 source 被释放后地址复用。
/// 实现通常是 Arc<当前定义/目录> 与声明定位信息，不复制作品正文。
pub trait SignatureSliceOwner: Send + Sync {
    /// 由已核验的 index/role 作 O(1) 定位，不在此扫描目录或重新解析来源。
    /// owner 不得反向持有自身的 metrics；新 lease/header 也属于调用者准备费用。
    fn source(&self) -> SignatureSlice<'_>;
}
/// 只能从真实来源的已付费扫描产生；私有字段不允许调用者自报计数。
#[derive(Clone)]
pub struct SignatureSliceMeasure {
    owner: Arc<dyn SignatureSliceOwner>,
    key: SignatureSliceKey,
    shape: SignatureShape,
    // 仅会被范围查询的真实 Pin 声明建立 prefix；source lookup/header 不放入 per-port 数字。
    prefixes: Option<Arc<Vec<SignatureShape>>>,
}
impl std::fmt::Debug for SignatureSliceMeasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignatureSliceMeasure")
            .field("key", &self.key)
            .field("shape", &self.shape)
            .finish()
    }
}
impl SignatureSliceMeasure {
    /// 此构造会扫描 source；调用者必须先支付真实 source 访问与 lease 分配费用。
    pub fn from_owner(owner: Arc<dyn SignatureSliceOwner>) -> Result<Self, DefinitionError> {
        let source = owner.source();
        let key = source.key();
        let shape = source.measure_shape()?;
        Ok(Self {
            owner,
            key,
            shape,
            prefixes: None,
        })
    }
    /// 每个 prefix 槽只含可相加的端口统计。调用者必须在本工厂前预付全部 Vec/Arc 布局。
    pub fn from_owner_with_prefixes(
        owner: Arc<dyn SignatureSliceOwner>,
    ) -> Result<Self, DefinitionError> {
        let source = owner.source();
        let key = source.key();
        let SignatureSlice::Pins(values) = source else {
            return Err(DefinitionError::InvalidDeclaration(
                "range prefixes require a declared Pin slice".into(),
            ));
        };
        let length = values.len().checked_add(1).ok_or(DefinitionError::Budget)?;
        Self::prefix_native_upper(values.len())?;
        let mut prefixes = Vec::with_capacity(length);
        prefixes.push(SignatureShape::default());
        let mut shape = SignatureShape::default();
        for pin in values {
            shape.add_pin(pin.direction, pin.id.len(), pin.label.len())?;
            prefixes.push(shape);
        }
        Ok(Self {
            owner,
            key,
            shape,
            prefixes: Some(Arc::new(prefixes)),
        })
    }
    pub fn prefix_native_upper(pins: usize) -> Result<u64, DefinitionError> {
        let slots = pins
            .checked_add(1)
            .and_then(|n| n.checked_mul(std::mem::size_of::<SignatureShape>()))
            .ok_or(DefinitionError::Budget)?;
        if slots > isize::MAX as usize {
            return Err(DefinitionError::Budget);
        }
        (slots as u64)
            .checked_add(
                (std::mem::size_of::<Vec<SignatureShape>>() + 2 * std::mem::size_of::<usize>())
                    as u64,
            )
            .ok_or(DefinitionError::Budget)
    }
    pub fn owned_prefix_native(&self) -> u64 {
        self.prefixes.as_ref().map_or(0, |v| {
            (v.capacity() * std::mem::size_of::<SignatureShape>()
                + std::mem::size_of::<Vec<SignatureShape>>()
                + 2 * std::mem::size_of::<usize>()) as u64
        })
    }
    /// 实际 owner lease 下的范围包含关系；地址只定位同一真实 slice，不替代来源验证。
    pub fn covers(&self, source: SignatureSlice<'_>) -> bool {
        let key = source.key();
        if self.owner.source().key() != self.key {
            return false;
        }
        if key == self.key {
            return true;
        }
        if self.prefixes.is_none() || key.kind != 0 || self.key.kind != 0 {
            return false;
        }
        let stride = std::mem::size_of::<PinDefinition>();
        let Some(end) = self
            .key
            .len
            .checked_mul(stride)
            .and_then(|n| self.key.address.checked_add(n))
        else {
            return false;
        };
        let Some(requested_end) = key
            .len
            .checked_mul(stride)
            .and_then(|n| key.address.checked_add(n))
        else {
            return false;
        };
        key.address >= self.key.address
            && requested_end <= end
            && (key.address - self.key.address) % stride == 0
    }
    pub fn key(&self) -> SignatureSliceKey {
        self.key
    }
    pub fn measured_shape(&self) -> SignatureShape {
        self.shape
    }
    fn for_source(&self, source: SignatureSlice<'_>) -> Result<SignatureShape, DefinitionError> {
        if !self.covers(source) {
            return Err(DefinitionError::InvalidDeclaration(
                "signature metrics belong to a different source".into(),
            ));
        }
        let key = source.key();
        if key == self.key {
            return Ok(self.shape);
        }
        let start = (key.address - self.key.address) / std::mem::size_of::<PinDefinition>();
        let end = start.checked_add(key.len).ok_or(DefinitionError::Budget)?;
        let prefixes = self.prefixes.as_ref().ok_or(DefinitionError::Budget)?;
        prefixes
            .get(end)
            .copied()
            .ok_or(DefinitionError::Budget)?
            .difference(*prefixes.get(start).ok_or(DefinitionError::Budget)?)
    }
}
pub trait SignatureSliceMetrics {
    /// 返回同一真实 source 的预聚合统计；缺失必须明确拒绝，不能猜目录或节点上界。
    fn shape(&self, source: SignatureSlice<'_>) -> Result<SignatureSliceMeasure, DefinitionError>;
}
impl<F> SignatureSliceMetrics for F
where
    F: Fn(SignatureSlice<'_>) -> Result<SignatureSliceMeasure, DefinitionError>,
{
    fn shape(&self, source: SignatureSlice<'_>) -> Result<SignatureSliceMeasure, DefinitionError> {
        self(source)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SignatureShape {
    pub pins: u64,
    pub inputs: u64,
    pub outputs: u64,
    pub id_bytes: u64,
    pub label_bytes: u64,
    pub generated_work: u64,
}
impl SignatureShape {
    fn add(&mut self, rhs: Self) -> Result<(), DefinitionError> {
        macro_rules! add { ($($f:ident),*) => { $(self.$f = self.$f.checked_add(rhs.$f).ok_or(DefinitionError::Budget)?;)* }; }
        add!(pins, inputs, outputs, id_bytes, label_bytes, generated_work);
        Ok(())
    }
    fn difference(self, before: Self) -> Result<Self, DefinitionError> {
        let mut result = Self::default();
        macro_rules! sub {($($f:ident),*)=>{$(result.$f=self.$f.checked_sub(before.$f).ok_or(DefinitionError::Budget)?;)*};}
        sub!(pins, inputs, outputs, id_bytes, label_bytes, generated_work);
        Ok(result)
    }
    fn add_pin(
        &mut self,
        direction: PinDirection,
        id: usize,
        label: usize,
    ) -> Result<(), DefinitionError> {
        self.add(Self {
            pins: 1,
            inputs: u64::from(direction == PinDirection::Input),
            outputs: u64::from(direction == PinDirection::Output),
            id_bytes: id as u64,
            label_bytes: label as u64,
            generated_work: 1,
        })
    }
    fn direction(mut self, direction: PinDirection) -> Self {
        self.inputs = if direction == PinDirection::Input {
            self.pins
        } else {
            0
        };
        self.outputs = self.pins - self.inputs;
        self
    }
}
fn fixed_flow_pins(
    template: NodeTemplate,
    has_default: bool,
) -> impl Iterator<Item = &'static PinDefinition> {
    template.pins().iter().filter(move |pin| {
        pin.direction == PinDirection::Input || (has_default && pin.id == "default")
    })
}

/// 计算执行输出签名的费用上界，不遍历或复制作者分支标签。
pub fn flow_output_shape(
    template: NodeTemplate,
    count: usize,
    has_default: bool,
) -> Result<SignatureShape, DefinitionError> {
    if count > MAX_FLOW_OUTPUTS {
        return Err(DefinitionError::Budget);
    }
    if !template.has_editable_flow_outputs()
        || (!template.is_flow_switch() && (has_default || count == 0))
    {
        return Err(DefinitionError::InvalidDeclaration(
            "invalid editable flow output layout".into(),
        ));
    }
    // case_ 加 u32 十进制数字最多 15 字节；i64 带符号十进制标签最多 20 字节。
    let label_bound = if template == NodeTemplate::SwitchOnString {
        MAX_FLOW_CASE_BYTES as u64
    } else {
        20
    };
    let count = count as u64;
    let mut shape = SignatureShape {
        pins: count,
        inputs: 0,
        outputs: count,
        id_bytes: count * 15,
        label_bytes: count * label_bound,
        generated_work: count,
    };
    for pin in fixed_flow_pins(template, has_default) {
        shape.add_pin(pin.direction, pin.id.len(), pin.label.len())?;
    }
    Ok(shape)
}

fn generated_port_text_len() -> usize {
    // UUID 格式长度由现 ID Display 实现给出；不派生/分配任何业务端口 ID。
    display_len(PortId::from_raw(
        cell_id::CellId::from_bytes([1; 16]).expect("non-nil ID"),
    ))
}
fn display_len(value: impl std::fmt::Display) -> usize {
    struct Count(usize);
    impl std::fmt::Write for Count {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0 += s.len();
            Ok(())
        }
    }
    let mut count = Count(0);
    std::fmt::write(&mut count, format_args!("{value}")).expect("counting formatter");
    count.0
}
#[derive(Clone, Copy)]
pub(crate) enum SignatureText<'a> {
    Text(&'a str),
    Port(PortId),
    Field(FieldId),
}
impl<'a> From<&'a str> for SignatureText<'a> {
    fn from(v: &'a str) -> Self {
        Self::Text(v)
    }
}
impl From<PortId> for SignatureText<'_> {
    fn from(v: PortId) -> Self {
        Self::Port(v)
    }
}
impl From<FieldId> for SignatureText<'_> {
    fn from(v: FieldId) -> Self {
        Self::Field(v)
    }
}
impl SignatureText<'_> {
    fn len(self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Port(v) => display_len(v),
            Self::Field(v) => display_len(v),
        }
    }
    fn emit(self) -> String {
        match self {
            Self::Text(s) => s.to_owned(),
            Self::Port(v) => v.to_string(),
            Self::Field(v) => v.to_string(),
        }
    }
}
#[derive(Clone, Copy)]
pub(crate) struct SignaturePin<'a> {
    id: SignatureText<'a>,
    label: SignatureText<'a>,
    ty: PinType,
    direction: PinDirection,
    port: Option<PortId>,
}
pub(crate) fn recipe_pin<'a>(
    id: impl Into<SignatureText<'a>>,
    label: impl Into<SignatureText<'a>>,
    ty: PinType,
    direction: PinDirection,
    port: Option<PortId>,
) -> SignaturePin<'a> {
    SignaturePin {
        id: id.into(),
        label: label.into(),
        ty,
        direction,
        port,
    }
}
pub(crate) fn recipe_exec() -> SignaturePin<'static> {
    recipe_pin("exec", "执行", PinType::Flow, PinDirection::Input, None)
}
pub(crate) fn recipe_then(key: &'static str) -> SignaturePin<'static> {
    recipe_pin(key, "继续", PinType::Flow, PinDirection::Output, None)
}
#[derive(Clone, Copy)]
pub(crate) enum SignatureFragment<'a> {
    Pin(SignaturePin<'a>),
    Pins(&'a [PinDefinition]),
    Ports {
        values: &'a [PortDeclaration],
        direction: PinDirection,
        event_value_label: bool,
    },
    Callable {
        values: &'a [function_library::CallablePortSpec],
        import: &'a LibraryImport,
        callable: &'a function_library::CallableSpec,
        direction: PinDirection,
    },
    Fields {
        values: &'a [StructFieldDeclaration],
        parent: PinType,
    },
    Repeat {
        prefix: &'static str,
        count: u32,
        ty: PinType,
        direction: PinDirection,
    },
    LibraryErrors,
    FlowOutputs {
        template: NodeTemplate,
        layout: &'a FlowOutputLayout,
    },
    MathExpression {
        source: &'a str,
    },
    Timeline {
        source: &'a str,
    },
}
impl<'a> From<SignaturePin<'a>> for SignatureFragment<'a> {
    fn from(v: SignaturePin<'a>) -> Self {
        Self::Pin(v)
    }
}
/// concat / conditional 以固定描述槽位表达；槽数约束描述程序，不限制数据 slice 的端口数。
pub struct SignatureRecipe<'a> {
    fragments: [Option<SignatureFragment<'a>>; 12],
    len: usize,
    imported: Option<ImportId>,
    interface_validation: Option<&'a PublicInterfaceSignature>,
    library_validation: Option<&'a LibraryCallProperty>,
    receiver_validation: Option<(&'a [PortDeclaration], &'a [PortDeclaration], ImportId)>,
}
impl<'a> SignatureRecipe<'a> {
    pub(crate) fn new() -> Self {
        Self {
            fragments: [None; 12],
            len: 0,
            imported: None,
            interface_validation: None,
            library_validation: None,
            receiver_validation: None,
        }
    }
    pub(crate) fn push(&mut self, fragment: impl Into<SignatureFragment<'a>>) {
        self.fragments[self.len] = Some(fragment.into());
        self.len += 1;
    }
    pub(crate) fn extend(&mut self, fragment: SignatureFragment<'a>) {
        self.push(fragment);
    }
    pub(crate) fn validate_interface(&mut self, signature: &'a PublicInterfaceSignature) {
        self.interface_validation = Some(signature);
    }
    pub(crate) fn validate_library(&mut self, property: &'a LibraryCallProperty) {
        self.library_validation = Some(property);
    }
    pub(crate) fn validate_receiver(
        &mut self,
        event: &'a [PortDeclaration],
        signature: &'a [PortDeclaration],
        import: ImportId,
    ) {
        self.receiver_validation = Some((event, signature, import));
    }
    pub(crate) fn import_types(&mut self, import: ImportId) {
        self.imported = Some(import);
    }
    pub fn static_pin_count(&self) -> Result<usize, DefinitionError> {
        let mut count = 0usize;
        for fragment in self.fragments[..self.len].iter().flatten() {
            let n = match fragment {
                SignatureFragment::Pin(_) => 1,
                SignatureFragment::Pins(pins) => pins.len(),
                _ => {
                    return Err(DefinitionError::InvalidDeclaration(
                        "signature contains a generated declaration source".into(),
                    ));
                }
            };
            count = count.checked_add(n).ok_or(DefinitionError::Budget)?;
        }
        Ok(count)
    }
    pub fn visit_borrowed_pins<'s>(
        &'s self,
        mut visit: impl FnMut(BorrowedPinDefinition<'s>),
    ) -> Result<(), DefinitionError> {
        for fragment in self.fragments[..self.len].iter().flatten() {
            match *fragment {
                SignatureFragment::Pin(pin) => {
                    let (SignatureText::Text(id), SignatureText::Text(label)) = (pin.id, pin.label)
                    else {
                        return Err(DefinitionError::InvalidDeclaration(
                            "pin key requires generated identity".into(),
                        ));
                    };
                    visit(BorrowedPinDefinition {
                        id,
                        label,
                        data_type: pin.ty,
                        direction: pin.direction,
                        port: pin.port,
                    });
                }
                SignatureFragment::Pins(pins) => {
                    for pin in pins {
                        visit(BorrowedPinDefinition {
                            id: pin.id.as_ref(),
                            label: pin.label.as_ref(),
                            data_type: pin.data_type,
                            direction: pin.direction,
                            port: pin.port,
                        });
                    }
                }
                _ => {
                    return Err(DefinitionError::InvalidDeclaration(
                        "signature contains a generated declaration source".into(),
                    ));
                }
            }
        }
        Ok(())
    }
    pub fn visit_sources(&self, mut visitor: impl FnMut(SignatureSlice<'a>)) {
        for fragment in self.fragments[..self.len].iter().flatten() {
            match *fragment {
                SignatureFragment::Pins(v) => visitor(SignatureSlice::Pins(v)),
                SignatureFragment::Ports { values, .. } => visitor(SignatureSlice::Ports(values)),
                SignatureFragment::Callable { values, .. } => {
                    visitor(SignatureSlice::Callable(values))
                }
                SignatureFragment::Fields { values, .. } => visitor(SignatureSlice::Fields(values)),
                _ => {}
            }
        }
    }
    pub fn shape_upper(
        &self,
        metrics: &impl SignatureSliceMetrics,
    ) -> Result<SignatureShape, DefinitionError> {
        let mut shape = SignatureShape::default();
        for fragment in self.fragments[..self.len].iter().flatten() {
            use SignatureFragment::*;
            match *fragment {
                Pin(p) => shape.add_pin(p.direction, p.id.len(), p.label.len())?,
                Pins(v) => shape.add(
                    metrics
                        .shape(SignatureSlice::Pins(v))?
                        .for_source(SignatureSlice::Pins(v))?,
                )?,
                Ports {
                    values, direction, ..
                } => {
                    shape.add(
                        metrics
                            .shape(SignatureSlice::Ports(values))?
                            .for_source(SignatureSlice::Ports(values))?
                            .direction(direction),
                    )?;
                }
                Callable {
                    values,
                    direction,
                    callable,
                    ..
                } => {
                    let mut s = metrics
                        .shape(SignatureSlice::Callable(values))?
                        .for_source(SignatureSlice::Callable(values))?
                        .direction(direction);
                    s.generated_work = s
                        .generated_work
                        .checked_add(
                            (callable.id.len() as u64)
                                .checked_mul(s.pins)
                                .ok_or(DefinitionError::Budget)?,
                        )
                        .ok_or(DefinitionError::Budget)?;
                    shape.add(s)?;
                }
                Fields { values, .. } => shape.add(
                    metrics
                        .shape(SignatureSlice::Fields(values))?
                        .for_source(SignatureSlice::Fields(values))?
                        .direction(PinDirection::Input),
                )?,
                Repeat {
                    prefix,
                    count,
                    direction,
                    ..
                } => {
                    // 十进制长度按位数区间求和，不遍历重复端口。
                    let mut digits = 0u64;
                    let mut lower = 0u64;
                    let mut next = 10u64;
                    let mut width = 1u64;
                    while lower < u64::from(count) {
                        let upper = next.min(u64::from(count));
                        digits += (upper - lower) * width;
                        lower = upper;
                        next = next.saturating_mul(10);
                        width += 1;
                    }
                    let bytes = (prefix.len() as u64)
                        .checked_mul(u64::from(count))
                        .and_then(|v| v.checked_add(digits))
                        .ok_or(DefinitionError::Budget)?;
                    shape.add(SignatureShape {
                        pins: u64::from(count),
                        inputs: if direction == PinDirection::Input {
                            u64::from(count)
                        } else {
                            0
                        },
                        outputs: if direction == PinDirection::Output {
                            u64::from(count)
                        } else {
                            0
                        },
                        id_bytes: bytes,
                        label_bytes: bytes,
                        generated_work: u64::from(count),
                    })?;
                }
                FlowOutputs { template, layout } => {
                    shape.add(flow_output_shape(
                        template,
                        layout.outputs.len(),
                        layout.has_default,
                    )?)?;
                }
                MathExpression { source } => {
                    shape.add(math_expression_shape_upper(source)?)?;
                }
                Timeline { source } => {
                    shape.add(timeline_shape_upper(source)?)?;
                }
                LibraryErrors => {
                    shape.add_pin(PinDirection::Output, 6, "业务失败".len())?;
                    for label in ["错误代码", "错误消息", "错误字段"] {
                        shape.add_pin(
                            PinDirection::Output,
                            generated_port_text_len(),
                            label.len(),
                        )?;
                    }
                }
            }
        }
        Ok(shape)
    }
    /// 只在准备费用锁定后调用；所有 ID/类型/标签与 owning wrapper 共用这个内核。
    pub fn emit(&self) -> Result<Vec<PinDefinition>, DefinitionError> {
        if let Some(signature) = self.interface_validation {
            signature.validate()?;
        }
        if let Some(property) = self.library_validation {
            property.validate_local()?;
        }
        if let Some((event, signature, import)) = self.receiver_validation {
            if event.len() != signature.len()
                || event.iter().zip(signature).any(|(a, b)| {
                    a.name != b.name || a.data_type != imported_type(b.data_type, import)
                })
            {
                return Err(DefinitionError::InvalidDeclaration(
                    "node symbol is missing or belongs to another definition".into(),
                ));
            }
        }
        let mut result = Vec::new();
        let mut push = |p: SignaturePin<'_>| {
            result.push(PinDefinition {
                id: Cow::Owned(p.id.emit()),
                label: Cow::Owned(p.label.emit()),
                data_type: p.ty,
                direction: p.direction,
                port: p.port,
            });
        };
        for fragment in self.fragments[..self.len].iter().flatten() {
            use SignatureFragment::*;
            match *fragment {
                Pin(p) => push(p),
                Pins(values) => {
                    for p in values {
                        push(recipe_pin(
                            p.id.as_ref(),
                            p.label.as_ref(),
                            p.data_type,
                            p.direction,
                            p.port,
                        ));
                    }
                }
                Ports {
                    values,
                    direction,
                    event_value_label,
                } => {
                    for p in values {
                        push(recipe_pin(
                            p.id,
                            if event_value_label && p.name == "value" {
                                "Value"
                            } else {
                                &p.name
                            },
                            p.data_type,
                            direction,
                            Some(p.id),
                        ));
                    }
                }
                Callable {
                    values,
                    import,
                    callable,
                    direction,
                } => {
                    for p in values {
                        let role = if direction == PinDirection::Input {
                            function_library::CallablePortRole::Input
                        } else {
                            function_library::CallablePortRole::Output
                        };
                        let id = function_library::derive_port_id(
                            import.library.namespace,
                            &callable.id,
                            role,
                            &p.key,
                        )
                        .map_err(|e| DefinitionError::InvalidDeclaration(e.to_string()))?;
                        push(recipe_pin(
                            id,
                            p.name.as_str(),
                            library_field_pin_type(import.id, p.value_type),
                            direction,
                            Some(id),
                        ));
                    }
                }
                Fields { values, parent } => {
                    for p in values {
                        push(recipe_pin(
                            p.id,
                            p.id,
                            crate::qualify_child(p.data_type, parent),
                            PinDirection::Input,
                            None,
                        ));
                    }
                }
                Repeat {
                    prefix,
                    count,
                    ty,
                    direction,
                } => {
                    for i in 0..count {
                        let id = format!("{prefix}{i}");
                        push(recipe_pin(id.as_str(), id.as_str(), ty, direction, None));
                    }
                }
                FlowOutputs { template, layout } => {
                    layout.validate(template)?;
                    for pin in fixed_flow_pins(template, layout.has_default) {
                        push(recipe_pin(
                            pin.id.as_ref(),
                            pin.label.as_ref(),
                            pin.data_type,
                            pin.direction,
                            None,
                        ));
                    }
                    for (ordinal, output) in layout.outputs.iter().enumerate() {
                        let id = output.role(template);
                        let label = layout
                            .pin_label(template, ordinal)
                            .ok_or(DefinitionError::InvalidValue)?;
                        push(recipe_pin(
                            id.as_str(),
                            label.as_str(),
                            PinType::Flow,
                            PinDirection::Output,
                            None,
                        ));
                    }
                }
                MathExpression { source } => {
                    let parsed = crate::MathExpression::parse(source)
                        .map_err(DefinitionError::InvalidDeclaration)?;
                    for input in parsed.inputs() {
                        push(recipe_pin(
                            input.name.as_str(),
                            input.name.as_str(),
                            input.data_type.pin_type(),
                            PinDirection::Input,
                            None,
                        ));
                    }
                    push(recipe_pin(
                        MATH_EXPRESSION_OUTPUT_PIN_ID,
                        MATH_EXPRESSION_OUTPUT_PIN_LABEL,
                        parsed.output_type().pin_type(),
                        PinDirection::Output,
                        None,
                    ));
                }
                Timeline { source } => {
                    let parsed = crate::TimelineDefinition::parse(source)
                        .map_err(DefinitionError::InvalidDeclaration)?;
                    for pin in crate::TIMELINE_FIXED_INPUT_PINS.iter().chain(&crate::TIMELINE_FIXED_OUTPUT_PINS) {
                        push(recipe_pin(
                            pin.id.as_ref(),
                            pin.label.as_ref(),
                            pin.data_type,
                            pin.direction,
                            None,
                        ));
                    }
                    for track in &parsed.tracks {
                        push(recipe_pin(
                            track.id.as_str(),
                            track.name.as_str(),
                            track.kind.pin_type(),
                            PinDirection::Output,
                            None,
                        ));
                    }
                }
                LibraryErrors => {
                    push(recipe_pin(
                        "failed",
                        "业务失败",
                        PinType::Flow,
                        PinDirection::Output,
                        None,
                    ));
                    for (key, label) in [
                        ("code", "错误代码"),
                        ("message", "错误消息"),
                        ("field", "错误字段"),
                    ] {
                        let id = library_error_port_id(key)?;
                        push(recipe_pin(
                            id,
                            label,
                            PinType::String,
                            PinDirection::Output,
                            Some(id),
                        ));
                    }
                }
            }
        }
        // 冲突是领域语义校验，保留在实际生成中，不能在预检中先派生/分配所有 callable ID。
        if result
            .iter()
            .any(|p| p.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN)
            && result
                .iter()
                .filter(|p| p.id.as_ref() == LIBRARY_PUBLIC_TARGET_PIN)
                .count()
                > 1
        {
            return Err(DefinitionError::InvalidDeclaration(
                "reserved public library receiver role collides with a callable pin".into(),
            ));
        }
        if self.fragments[..self.len]
            .iter()
            .flatten()
            .any(|f| matches!(f, SignatureFragment::LibraryErrors))
        {
            for key in ["code", "message", "field"] {
                let id = library_error_port_id(key)?;
                if result.iter().filter(|p| p.port == Some(id)).count() > 1 {
                    return Err(DefinitionError::InvalidDeclaration(
                        "reserved library error output identity collides with a callable data port"
                            .into(),
                    ));
                }
            }
        }
        if let Some(import) = self.imported {
            for pin in &mut result {
                pin.data_type = imported_type(pin.data_type, import);
            }
        }
        Ok(result)
    }
}
pub(crate) fn imported_type(ty: PinType, import: ImportId) -> PinType {
    match ty {
        PinType::NamedType(type_id) | PinType::ImportedType { type_id, .. } => {
            PinType::ImportedType { import, type_id }
        }
        PinType::LibraryType {
            import: library,
            type_id,
        }
        | PinType::ImportedLibraryType {
            library, type_id, ..
        } => PinType::ImportedLibraryType {
            import,
            library,
            type_id,
        },
        _ => ty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

    struct StaticSource(SignatureSlice<'static>);
    impl SignatureSliceOwner for StaticSource {
        fn source(&self) -> SignatureSlice<'_> {
            self.0
        }
    }
    fn measure(source: SignatureSlice<'static>) -> SignatureSliceMeasure {
        SignatureSliceMeasure::from_owner(Arc::new(StaticSource(source))).unwrap()
    }
    fn shape(recipe: &SignatureRecipe<'_>) -> SignatureShape {
        // Sources in these cases are the real immutable template declarations.
        let mut measured = BTreeMap::new();
        for template in NodeTemplate::ALL {
            let pins = template.pins();
            for end in 0..=pins.len() {
                for start in 0..=end {
                    let source = SignatureSlice::Pins(&pins[start..end]);
                    measured.insert(source.key(), measure(source));
                }
            }
        }
        recipe
            .shape_upper(&|source: SignatureSlice<'_>| {
                measured
                    .get(&source.key())
                    .cloned()
                    .ok_or(DefinitionError::Budget)
            })
            .unwrap()
    }
    fn assert_same_shape(recipe: &SignatureRecipe<'_>) {
        let expected = recipe.emit().unwrap();
        let actual = shape(recipe);
        assert_eq!(actual.pins, expected.len() as u64);
        assert_eq!(
            actual.inputs,
            expected
                .iter()
                .filter(|p| p.direction == PinDirection::Input)
                .count() as u64
        );
        assert_eq!(
            actual.outputs,
            expected
                .iter()
                .filter(|p| p.direction == PinDirection::Output)
                .count() as u64
        );
        assert_eq!(
            actual.id_bytes,
            expected.iter().map(|p| p.id.len() as u64).sum::<u64>()
        );
        assert_eq!(
            actual.label_bytes,
            expected.iter().map(|p| p.label.len() as u64).sum::<u64>()
        );
    }
    struct OwnedPins(Vec<PinDefinition>);
    impl SignatureSliceOwner for OwnedPins {
        fn source(&self) -> SignatureSlice<'_> {
            SignatureSlice::Pins(&self.0)
        }
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn measured_source_holds_only_actual_data_lease_and_releases_it() {
        let owner = Arc::new(OwnedPins(vec![PinDefinition::new(
            "v",
            "原始来源",
            PinType::Number,
            PinDirection::Input,
        )]));
        let weak = Arc::downgrade(&owner);
        let proof = SignatureSliceMeasure::from_owner(owner.clone()).unwrap();
        drop(owner);
        assert!(weak.upgrade().is_some());
        let copy = proof.clone();
        drop(proof);
        assert!(weak.upgrade().is_some());
        drop(copy);
        assert!(weak.upgrade().is_none());
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn repeated_keys_share_decimal_widths_with_emission() {
        for count in [0, 1, 9, 10, 11, 99, 100, 256] {
            let mut recipe = SignatureRecipe::new();
            recipe.extend(SignatureFragment::Repeat {
                prefix: "项目",
                count,
                ty: PinType::Number,
                direction: PinDirection::Input,
            });
            assert_same_shape(&recipe);
        }
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn slice_proof_rejects_different_same_length_source() {
        static A: [PinDefinition; 1] = [PinDefinition::new(
            "a",
            "短",
            PinType::Number,
            PinDirection::Input,
        )];
        static B: [PinDefinition; 1] = [PinDefinition::new(
            "longer",
            "另一个声明",
            PinType::Number,
            PinDirection::Input,
        )];
        let proof = measure(SignatureSlice::Pins(&A));
        let mut recipe = SignatureRecipe::new();
        recipe.extend(SignatureFragment::Pins(&B));
        assert!(
            recipe
                .shape_upper(&|_: SignatureSlice<'_>| Ok(proof.clone()))
                .is_err()
        );
        let actual = measure(SignatureSlice::Pins(&B));
        assert_eq!(
            recipe
                .shape_upper(&|_: SignatureSlice<'_>| Ok(actual.clone()))
                .unwrap()
                .label_bytes,
            B[0].label.len() as u64
        );
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn all_static_layouts_and_bounded_format_use_actual_port_slices() {
        let id = cell_id::CellId::from_bytes([1; 16]).unwrap();
        let definition = BlueprintDefinition::new(DefinitionId::from_raw(id));
        let graph = GraphId::from_raw(id);
        let host: &[HostSignature] = &[];
        for template in NodeTemplate::ALL
            .iter()
            .copied()
            .filter(|t| !t.has_dynamic_signature())
        {
            let node = NodeData::new(NodeId::from_raw(id), template);
            let range = if template == NodeTemplate::FormatText {
                1..=8
            } else {
                1..=1
            };
            for arguments in range {
                let mut view = SignatureNodeView::from(&node);
                view.format_text_arguments = arguments;
                let recipe = node_pin_layout_recipe(&definition, graph, view, host).unwrap();
                assert_same_shape(&recipe);
                let pins = recipe.emit().unwrap();
                for (index, pin) in pins.iter().enumerate() {
                    assert_eq!(pin, node_pin(template, arguments, index).unwrap());
                }
                // The historic dynamic-only API continues returning an empty inventory here.
                assert!(
                    node_signature(&definition, graph, &node, host)
                        .unwrap()
                        .is_empty()
                );
            }
        }
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn library_error_fragment_matches_actual_identity_and_label_text() {
        let mut recipe = SignatureRecipe::new();
        recipe.extend(SignatureFragment::LibraryErrors);
        assert_same_shape(&recipe);
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn prefixed_source_answers_all_ranges_with_linear_retained_stats() {
        let owner = Arc::new(OwnedPins(vec![
            PinDefinition::new("a", "中文", PinType::Number, PinDirection::Input),
            PinDefinition::new("b-longer", "Output", PinType::String, PinDirection::Output),
            PinDefinition::new("c", "Last", PinType::Boolean, PinDirection::Input),
        ]));
        let proof = SignatureSliceMeasure::from_owner_with_prefixes(owner.clone()).unwrap();
        assert!(
            proof.owned_prefix_native()
                <= SignatureSliceMeasure::prefix_native_upper(owner.0.len()).unwrap()
        );
        for end in 0..=owner.0.len() {
            for start in 0..=end {
                let source = SignatureSlice::Pins(&owner.0[start..end]);
                assert!(proof.covers(source));
                let mut recipe = SignatureRecipe::new();
                recipe.extend(SignatureFragment::Pins(&owner.0[start..end]));
                let shape = recipe
                    .shape_upper(&|_: SignatureSlice<'_>| Ok(proof.clone()))
                    .unwrap();
                let actual = recipe.emit().unwrap();
                assert_eq!(shape.pins, actual.len() as u64);
                assert_eq!(
                    shape.generated_work, shape.pins,
                    "source/header work must not enter additive per-port stats"
                );
                assert_eq!(
                    shape.id_bytes,
                    actual.iter().map(|p| p.id.len() as u64).sum::<u64>()
                );
                assert_eq!(
                    shape.label_bytes,
                    actual.iter().map(|p| p.label.len() as u64).sum::<u64>()
                );
            }
        }
        let other = OwnedPins(owner.0.clone());
        assert!(!proof.covers(SignatureSlice::Pins(&other.0)));
    }
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    fn prefix_size_overflow_and_negative_range_stats_reject() {
        assert!(SignatureSliceMeasure::prefix_native_upper(usize::MAX).is_err());
        assert!(
            SignatureShape::default()
                .difference(SignatureShape {
                    pins: 1,
                    ..Default::default()
                })
                .is_err()
        );
        assert!(
            std::mem::size_of::<SignatureSliceMeasure>()
                >= std::mem::size_of::<SignatureShape>() + std::mem::size_of::<SignatureSliceKey>()
        );
    }
}
