//! One borrowed node-row definition for cold measurement and owning projection.
//! References are typed recipes until reservation succeeds. Opaque author JSON
//! is streamed into counters; no NodeData clone, JSON tree, or snapshot is used
//! to discover the cost of the owning row.
use crate::action_schema_source::{
    self as actions, ActionSchemaSource, SchemaBuildError, SchemaContainerLayout,
    SchemaPreparationCost,
};
use crate::node_row_schema_plan::{
    CanonicalRowGrammar, RecordRowSchemaPlan, RowExpression, RowPlanCosts, RowVariable,
};
use crate::{
    BlueprintDefinition, BlueprintNode, BlueprintNodeDefinition, GraphTarget, NodeData, NodeId,
    NodeIntent, NodeProperty, NodeTemplate, PinType,
};
use blueprint_definition::{
    BindingId, BlueprintPinId, DefinitionId, EventId, ExportId, GraphId, ImportId, LocalVariableId,
    NodePropertyRef, VariableId,
};
use cell_id::{CellId, TypedCellId};
use cell_semantics::{
    SemanticActionDescriptor, SemanticName, SemanticNode, SemanticOrigin, SemanticPath,
    SemanticProperty, SemanticRef, SemanticRelation, SemanticState, SemanticValue,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fmt::{self, Write as _},
    io::Write,
    mem::size_of,
};

#[derive(Clone, Copy)]
pub(crate) struct NodeRecordView<'a> {
    pub id: NodeId,
    pub template: NodeTemplate,
    pub title: &'a str,
    pub enabled: bool,
    pub property: NodePropertyRef<'a>,
    author_property: Option<&'a NodeProperty>,
    pub format_text_arguments: usize,
}
impl<'a> NodeRecordView<'a> {
    pub(crate) fn from_author(node: &'a NodeData) -> Self {
        Self {
            id: node.id,
            template: node.template,
            title: &node.title,
            enabled: node.enabled,
            property: node.property.borrowed_source(),
            author_property: Some(&node.property),
            format_text_arguments: node.format_text_arguments,
        }
    }
    pub(crate) fn from_property_source(
        id: NodeId,
        template: NodeTemplate,
        title: &'a str,
        enabled: bool,
        property: NodePropertyRef<'a>,
        format_text_arguments: usize,
    ) -> Self {
        Self {
            id,
            template,
            title,
            enabled,
            property,
            format_text_arguments,
            author_property: None,
        }
    }
    pub(crate) fn from_visual(node: &'a BlueprintNode) -> Self {
        Self {
            id: node.id,
            template: node.template,
            title: &node.title,
            enabled: node.enabled,
            property: node.property.borrowed_source(),
            author_property: Some(&node.property),
            format_text_arguments: node.format_text_arguments,
        }
    }
}
#[derive(Clone, Copy, Default)]
pub(crate) struct RowOverrides<'a> {
    pub title: Option<&'a str>,
    pub enabled: Option<bool>,
}
/// Trusted immutable lookup bridge, identical to the signature recipe bridge.
/// The owner verifies matches_base before supplying it and derives both numbers
/// from that actual cached source. No caller-supplied eligibility flag exists.
#[derive(Clone, Copy)]
pub(crate) struct RowSignatureLookup<'a> {
    pub lookup: &'a dyn blueprint_definition::SignatureLookup,
    pub source_work: u64,
    pub source_temporary: u64,
}
pub(crate) struct NodeRowSource<'a> {
    pub document: CellId,
    pub graph: GraphTarget,
    pub node: NodeRecordView<'a>,
    pub geometry: [f32; 4],
    pub selected: bool,
    pub registry: &'a BlueprintNodeDefinition,
    /// Some selects the normalized author projection, shared by full/local rows.
    pub definition: Option<&'a BlueprintDefinition>,
    pub signature_lookup: Option<RowSignatureLookup<'a>>,
    pub actions: &'a ActionSchemaSource<'a>,
    pub overrides: RowOverrides<'a>,
    /// A trusted, already measured bound for this exact author record. It pays
    /// opaque-property traversal before any serde serializer is invoked.
    pub record_compact_upper: u64,
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NodeRowMetrics {
    pub native_bytes: u64,
    pub compact_bytes: u64,
    pub body_native_bytes: u64,
    pub body_compact_bytes: u64,
    pub geometry_compact_bytes: u64,
    pub label_compact_bytes: u64,
    pub title_value_compact_bytes: u64,
    pub enabled_value_compact_bytes: u64,
    pub state_enabled_compact_bytes: u64,
    pub work_units: u64,
    pub temporary_bytes: u64,
    pub eligibility_work_units: u64,
    pub eligibility_temporary_bytes: u64,
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RowBuildError<E> {
    Reservation(E),
    Source(&'static str),
    MissingAffordance { operation: &'static str },
}
pub(crate) struct MeasuredNodeRow<'s, 'a> {
    source: &'s NodeRowSource<'a>,
    metrics: NodeRowMetrics,
    prepared: Option<&'s PreparedRowSchema<'a>>,
}
impl MeasuredNodeRow<'_, '_> {
    pub(crate) fn metrics(&self) -> NodeRowMetrics {
        self.metrics
    }
}
fn add(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_add(b).ok_or("node row metric overflow")
}
fn mul(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_mul(b).ok_or("node row metric overflow")
}
fn name(value: &str) -> Result<SemanticName, &'static str> {
    SemanticName::new(value).map_err(|_| "invalid node row semantic name")
}

#[derive(Clone, Copy)]
enum SymbolId {
    Variable(VariableId),
    Binding(BindingId),
    Event(EventId),
    Export(ExportId),
    Import(ImportId),
}
impl fmt::Display for SymbolId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Variable(v) => write!(f, "{v}"),
            Self::Binding(v) => write!(f, "{v}"),
            Self::Event(v) => write!(f, "{v}"),
            Self::Export(v) => write!(f, "{v}"),
            Self::Import(v) => write!(f, "{v}"),
        }
    }
}
#[derive(Clone, Copy)]
enum RefTarget {
    Graph(GraphTarget),
    Node(GraphTarget, NodeId),
    Pin(GraphTarget, NodeId, BlueprintPinId),
    Definition(DefinitionId),
    Owner,
    Member(DefinitionId, &'static str, SymbolId),
    Local(DefinitionId, GraphId, LocalVariableId),
    Schema(ReferenceSchema),
}
#[derive(Clone, Copy)]
pub(crate) struct RefSource {
    document: CellId,
    target: RefTarget,
}
#[derive(Clone, Copy)]
struct ReferenceSchema {
    kind: &'static str,
    parts: &'static [ReferencePart],
}
#[derive(Clone, Copy)]
enum ReferencePart {
    Text(&'static str),
    Id(&'static str),
}
const GRAPH_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
];
const NODE_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
    ReferencePart::Text("/nodes/"),
    ReferencePart::Id(NodeId::PREFIX),
];
const PIN_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
    ReferencePart::Text("/nodes/"),
    ReferencePart::Id(NodeId::PREFIX),
    ReferencePart::Text("/pin/"),
    ReferencePart::Id(BlueprintPinId::PREFIX),
];
const DEFINITION_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
];
const LOCAL_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
    ReferencePart::Text("/locals/"),
    ReferencePart::Id(LocalVariableId::PREFIX),
];
fn member_schema(group: &'static str) -> ReferenceSchema {
    match group {
        "variables" => ReferenceSchema {
            kind: "blueprint.variable",
            parts: &[
                ReferencePart::Text("behavior/"),
                ReferencePart::Id(DefinitionId::PREFIX),
                ReferencePart::Text("/variables/"),
                ReferencePart::Id(VariableId::PREFIX),
            ],
        },
        "events" => ReferenceSchema {
            kind: "blueprint.event",
            parts: &[
                ReferencePart::Text("behavior/"),
                ReferencePart::Id(DefinitionId::PREFIX),
                ReferencePart::Text("/events/"),
                ReferencePart::Id(EventId::PREFIX),
            ],
        },
        "bindings" => ReferenceSchema {
            kind: "blueprint.binding",
            parts: &[
                ReferencePart::Text("behavior/"),
                ReferencePart::Id(DefinitionId::PREFIX),
                ReferencePart::Text("/bindings/"),
                ReferencePart::Id(BindingId::PREFIX),
            ],
        },
        "interfaces" => ReferenceSchema {
            kind: "blueprint.interface",
            parts: &[
                ReferencePart::Text("behavior/"),
                ReferencePart::Id(DefinitionId::PREFIX),
                ReferencePart::Text("/interfaces/"),
                ReferencePart::Id(ExportId::PREFIX),
            ],
        },
        "imports" => ReferenceSchema {
            kind: "blueprint.import",
            parts: &[
                ReferencePart::Text("behavior/"),
                ReferencePart::Id(DefinitionId::PREFIX),
                ReferencePart::Text("/imports/"),
                ReferencePart::Id(ImportId::PREFIX),
            ],
        },
        _ => unreachable!("declared row symbol group"),
    }
}
pub(crate) struct RefPath(RefTarget);
impl fmt::Display for RefPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            RefTarget::Graph(GraphTarget::Definition { definition, graph }) => {
                write!(f, "behavior/{definition}/graphs/{graph}")
            }
            RefTarget::Node(GraphTarget::Definition { definition, graph }, node) => {
                write!(f, "behavior/{definition}/graphs/{graph}/nodes/{node}")
            }
            RefTarget::Pin(GraphTarget::Definition { definition, graph }, node, pin) => write!(
                f,
                "behavior/{definition}/graphs/{graph}/nodes/{node}/pin/{pin}"
            ),
            RefTarget::Definition(id) => write!(f, "behavior/{id}"),
            RefTarget::Owner => f.write_str("behavior"),
            RefTarget::Schema(schema) => {
                // This is a schema-width formatter, not an author reference.
                // emit() rejects it. Typed UUID display is always 36 ASCII bytes.
                for part in schema.parts {
                    match part {
                        ReferencePart::Text(text) => f.write_str(text)?,
                        ReferencePart::Id(prefix) => {
                            write!(f, "{prefix}:00000000-0000-0000-0000-000000000000")?
                        }
                    }
                }
                Ok(())
            }
            RefTarget::Member(definition, group, id) => {
                write!(f, "behavior/{definition}/{group}/{id}")
            }
            RefTarget::Local(definition, graph, id) => {
                write!(f, "behavior/{definition}/graphs/{graph}/locals/{id}")
            }
        }
    }
}
impl RefSource {
    pub(crate) fn node(document: CellId, graph: GraphTarget, node: NodeId) -> Self {
        Self {
            document,
            target: RefTarget::Node(graph, node),
        }
    }
    pub(crate) fn pin(
        document: CellId,
        graph: GraphTarget,
        node: NodeId,
        pin: BlueprintPinId,
    ) -> Self {
        Self {
            document,
            target: RefTarget::Pin(graph, node, pin),
        }
    }
    pub(crate) fn path(self) -> RefPath {
        RefPath(self.target)
    }
    pub(crate) fn path_len(self) -> Result<u64, &'static str> {
        path_len(self.target)
    }
    pub(crate) fn kind(self) -> &'static str {
        match self.target {
            RefTarget::Graph(_) => "blueprint.graph",
            RefTarget::Node(..) => "blueprint.node",
            RefTarget::Pin(..) => "blueprint.pin",
            RefTarget::Definition(_) => "blueprint.definition",
            RefTarget::Owner => "behavior.owner",
            RefTarget::Member(_, group, _) => match group {
                "variables" => "blueprint.variable",
                "bindings" => "blueprint.binding",
                "events" => "blueprint.event",
                "interfaces" => "blueprint.interface",
                "imports" => "blueprint.import",
                _ => unreachable!("row member kind"),
            },
            RefTarget::Local(..) => "blueprint.local",
            RefTarget::Schema(schema) => schema.kind,
        }
    }
    fn schema(self) -> Self {
        let schema = match self.target {
            RefTarget::Graph(_) => ReferenceSchema {
                kind: self.kind(),
                parts: GRAPH_PARTS,
            },
            RefTarget::Node(..) => ReferenceSchema {
                kind: self.kind(),
                parts: NODE_PARTS,
            },
            RefTarget::Pin(..) => ReferenceSchema {
                kind: self.kind(),
                parts: PIN_PARTS,
            },
            RefTarget::Definition(_) => ReferenceSchema {
                kind: self.kind(),
                parts: DEFINITION_PARTS,
            },
            RefTarget::Owner => ReferenceSchema {
                kind: self.kind(),
                parts: &[ReferencePart::Text("behavior")],
            },
            RefTarget::Member(_, group, _) => member_schema(group),
            RefTarget::Local(..) => ReferenceSchema {
                kind: self.kind(),
                parts: LOCAL_PARTS,
            },
            RefTarget::Schema(schema) => schema,
        };
        Self {
            document: self.document,
            target: RefTarget::Schema(schema),
        }
    }
    pub(crate) fn emit(self) -> Result<SemanticRef, &'static str> {
        if matches!(self.target, RefTarget::Schema(_)) {
            return Err("schema-only row reference cannot become an author reference");
        }
        Ok(SemanticRef::document_path(
            name(self.kind())?,
            self.document,
            SemanticPath::new(RefPath(self.target).to_string())
                .map_err(|_| "invalid typed node row path")?,
        ))
    }
}
/// Typed-ref metrics use the exact RefSource formatter/serde representation;
/// they never serialize an owning SemanticPath (whose serde conversion clones).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ReferenceProjection {
    pub native_bytes: u64,
    pub compact_bytes: u64,
    pub work_units: u64,
    pub temporary_bytes: u64,
    pub path_bytes: u64,
}
fn measure_reference<E>(
    reference: RefSource,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<ReferenceProjection, RowBuildError<E>> {
    let mut metadata = Some(0u64);
    let mut temporary = 0;
    let mut sink = |cost: SchemaPreparationCost| {
        // Overflow is impossible for one fixed typed reference, but keep the
        // addition checked rather than using a payload-supplied width.
        metadata = metadata.and_then(|total| total.checked_add(cost.work_units));
        temporary = temporary.max(cost.staged_bytes);
        reserve(cost)
    };
    let mut meter = Meter {
        layout: &crate::schema_environment::layout,
        reserve: &mut sink,
        record_upper: 0,
        shape_only: false,
        schema_walk: false,
        effects: SchemaEffects::default(),
        planned_work: 0,
        planned_stage: 0,
    };
    let result = meter.reference(reference)?;
    let path_bytes = path_len(reference.target).map_err(RowBuildError::Source)?;
    Ok(ReferenceProjection {
        native_bytes: result.native,
        compact_bytes: result.compact,
        work_units: add(
            metadata.ok_or(RowBuildError::Source("typed reference work overflow"))?,
            add(
                result.work,
                mul(result.native, 4).map_err(RowBuildError::Source)?,
            )
            .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?,
        temporary_bytes: temporary.max(result.temporary),
        path_bytes,
    })
}
pub(crate) fn measure_node_reference<E>(
    document: CellId,
    graph: GraphTarget,
    node: NodeId,
    reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<ReferenceProjection, RowBuildError<E>> {
    measure_reference(
        RefSource {
            document,
            target: RefTarget::Node(graph, node),
        },
        reserve,
    )
}
pub(crate) fn measure_pin_reference<E>(
    document: CellId,
    graph: GraphTarget,
    node: NodeId,
    pin: BlueprintPinId,
    reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<ReferenceProjection, RowBuildError<E>> {
    measure_reference(
        RefSource {
            document,
            target: RefTarget::Pin(graph, node, pin),
        },
        reserve,
    )
}

#[derive(Clone, Copy)]
enum ValueSource<'a> {
    Null,
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(&'a str),
    TitleText(&'a str),
    PropertyText(&'a str),
    List(&'a [ValueSource<'a>]),
    Object(&'a [(&'static str, ValueSource<'a>)]),
    Reference(RefSource),
    NodeValue(NodePropertyRef<'a>),
    OpaqueJson(NodePropertyRef<'a>),
}
trait PropertyVisitor {
    type Error;
    fn eligibility_slot(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn property(
        &mut self,
        key: &'static str,
        value: ValueSource<'_>,
        mutable: bool,
    ) -> Result<(), Self::Error>;
}
fn comparison(mode: blueprint_definition::CompareMode) -> &'static str {
    use blueprint_definition::CompareMode::*;
    match mode {
        Equal => "equal",
        NotEqual => "not_equal",
        Less => "less",
        LessEqual => "less_equal",
        Greater => "greater",
        GreaterEqual => "greater_equal",
    }
}
fn intent(intent: NodeIntent) -> &'static str {
    match intent {
        NodeIntent::Trigger => "blueprint.intent.trigger",
        NodeIntent::Decide => "blueprint.intent.decide",
        NodeIntent::Provide => "blueprint.intent.provide",
        NodeIntent::Transform => "blueprint.intent.transform",
        NodeIntent::Wait => "blueprint.intent.wait",
        NodeIntent::Communicate => "blueprint.intent.communicate",
    }
}
fn with_node_value<T>(
    property: NodePropertyRef<'_>,
    visit: impl FnOnce(ValueSource<'_>) -> T,
) -> T {
    use ValueSource as V;
    match property {
        NodePropertyRef::Float(v) | NodePropertyRef::Duration(v) => visit(V::Number(v)),
        NodePropertyRef::Integer(v) => visit(V::Integer(v)),
        NodePropertyRef::Boolean(v) => visit(V::Bool(v)),
        NodePropertyRef::Text(v) | NodePropertyRef::Object(v) => visit(V::PropertyText(v)),
        NodePropertyRef::Color(v) => visit(V::List(&v.map(|v| V::Number(f64::from(v))))),
        NodePropertyRef::Vector(v) => visit(V::List(&v.map(V::Number))),
        NodePropertyRef::PrintString(p) => visit(V::Object(&[
            ("blueprint.text", V::PropertyText(&p.text)),
            ("blueprint.print_to_screen", V::Bool(p.print_to_screen)),
            ("blueprint.print_to_log", V::Bool(p.print_to_log)),
            ("blueprint.key", V::PropertyText(&p.key)),
            (
                "blueprint.text_color",
                V::PropertyText(match p.color {
                    crate::PrintStringColor::Cyan => "cyan",
                    crate::PrintStringColor::Yellow => "yellow",
                    crate::PrintStringColor::Red => "red",
                    crate::PrintStringColor::White => "white",
                }),
            ),
            ("blueprint.duration", V::Number(p.duration)),
        ])),
        NodePropertyRef::None => visit(V::Null),
        NodePropertyRef::LibraryCall(_)
        | NodePropertyRef::Collection(_)
        | NodePropertyRef::Local(_)
        | NodePropertyRef::Variable(_)
        | NodePropertyRef::Event(_)
        | NodePropertyRef::Parameter(_)
        | NodePropertyRef::Binding(_)
        | NodePropertyRef::Export(_)
        | NodePropertyRef::Type(_)
        | NodePropertyRef::Comparison(_)
        | NodePropertyRef::HostCall(_)
        | NodePropertyRef::PublicInterface(_) => visit(V::OpaqueJson(property)),
    }
}
impl NodeRowSource<'_> {
    fn title(&self) -> &str {
        self.overrides.title.unwrap_or(self.node.title)
    }
    fn enabled(&self) -> bool {
        self.overrides.enabled.unwrap_or(self.node.enabled)
    }
    fn reference(&self, target: RefTarget) -> RefSource {
        RefSource {
            document: self.document,
            target,
        }
    }
    fn eligible(&self) -> bool {
        match (self.definition, self.node.property) {
            (Some(definition), NodePropertyRef::LibraryCall(call))
                if self.node.template == NodeTemplate::LibraryCall =>
            {
                if call.import.is_none() || call.function_id.is_empty() {
                    return false;
                }
                if let Some(lookup) = self.signature_lookup {
                    let Some(NodeProperty::LibraryCall(author)) = self.node.author_property else {
                        return false;
                    };
                    return lookup.lookup.library_callable(author).is_ok_and(
                        |(_, spec, reference)| {
                            crate::library_error_authoring::capture_business_eligible(
                                spec, reference,
                            )
                        },
                    );
                }
                definition
                    .library_imports
                    .iter()
                    .find(|import| Some(import.id) == call.import)
                    .and_then(|import| {
                        let spec = import
                            .library
                            .functions
                            .iter()
                            .find(|function| function.id == call.function_id)?;
                        let reference = import
                            .callables
                            .iter()
                            .find(|reference| reference.identity.function_id == call.function_id)?;
                        Some(crate::library_error_authoring::capture_business_eligible(
                            spec, reference,
                        ))
                    })
                    .unwrap_or(false)
            }
            (None, _) => true,
            _ => false,
        }
    }
    fn action_names(&self) -> impl Iterator<Item = &'static str> {
        self.action_names_mode(false)
    }
    fn action_names_mode(&self, schema_walk: bool) -> impl Iterator<Item = &'static str> {
        [
            Some(ROW_ACTION_ROLES[0]),
            Some(ROW_ACTION_ROLES[1]),
            Some(ROW_ACTION_ROLES[2]),
            Some(ROW_ACTION_ROLES[3]),
            Some(ROW_ACTION_ROLES[4]),
            (self.node.template == NodeTemplate::LibraryCall).then_some(ROW_ACTION_ROLES[5]),
            (self.node.template == NodeTemplate::LibraryCall && (schema_walk || self.eligible()))
                .then_some(ROW_ACTION_ROLES[6]),
        ]
        .into_iter()
        .flatten()
    }
    fn visit_properties<V: PropertyVisitor>(&self, sink: &mut V) -> Result<(), V::Error> {
        self.visit_properties_mode(sink, false)
    }
    fn visit_properties_mode<V: PropertyVisitor>(
        &self,
        sink: &mut V,
        schema_walk: bool,
    ) -> Result<(), V::Error> {
        use ValueSource as S;
        let node = self.node;
        let make_ref = |target| {
            let reference = self.reference(target);
            if schema_walk {
                reference.schema()
            } else {
                reference
            }
        };
        let GraphTarget::Definition { definition, graph } = self.graph;
        for (key, value, mutable) in [
            ("blueprint.title", S::TitleText(self.title()), true),
            (
                "blueprint.position_x",
                S::Number(f64::from(self.geometry[0])),
                true,
            ),
            (
                "blueprint.position_y",
                S::Number(f64::from(self.geometry[1])),
                true,
            ),
            (
                "blueprint.width",
                S::Number(f64::from(self.geometry[2])),
                false,
            ),
            (
                "blueprint.height",
                S::Number(f64::from(self.geometry[3])),
                false,
            ),
            ("blueprint.enabled", S::Bool(self.enabled()), true),
            (
                "blueprint.intent",
                S::Text(intent(self.registry.intent)),
                false,
            ),
            (
                "blueprint.category",
                S::Text(self.registry.category.label()),
                false,
            ),
        ] {
            sink.property(key, value, mutable)?;
        }
        if node.template == NodeTemplate::FormatText {
            sink.property(
                "blueprint.arguments",
                S::Integer(node.format_text_arguments as i64),
                true,
            )?;
        }
        if matches!(node.property, NodePropertyRef::PrintString(_)) {
            with_node_value(node.property, |value| {
                let S::Object(fields) = value else {
                    unreachable!("PrintString fields")
                };
                for (key, value) in fields {
                    sink.property(key, *value, true)?;
                }
                Ok(())
            })?;
        }
        sink.property(
            "blueprint.value",
            S::NodeValue(node.property),
            !matches!(node.property, NodePropertyRef::None)
                && !node.template.requires_definition_context(),
        )?;
        sink.property(
            "blueprint.requires_definition_context",
            S::Bool(node.template.requires_definition_context()),
            false,
        )?;
        let kind = match node.property {
            NodePropertyRef::Local(_) => Some("blueprint.local"),
            NodePropertyRef::Variable(_) => Some("blueprint.variable"),
            NodePropertyRef::Binding(_) => Some("blueprint.binding"),
            NodePropertyRef::Event(_) => Some("blueprint.event"),
            NodePropertyRef::Export(_) => Some("blueprint.interface"),
            NodePropertyRef::Parameter(_) => Some("blueprint.interface_port"),
            NodePropertyRef::PublicInterface(_) => Some("blueprint.import"),
            _ => None,
        };
        if let Some(kind) = kind {
            let base = [
                (
                    "blueprint.declaration_scope",
                    S::Reference(make_ref(RefTarget::Definition(definition))),
                ),
                ("blueprint.allowed_kinds", S::List(&[S::Text(kind)])),
                ("blueprint.allow_clear", S::Bool(true)),
            ];
            let entry = matches!(
                node.template,
                NodeTemplate::EventParameter | NodeTemplate::Return
            );
            let callable = matches!(
                node.template,
                NodeTemplate::CallFunction | NodeTemplate::CallTask
            );
            if entry {
                sink.property(
                    "blueprint.symbol_schema",
                    S::Object(&[
                        base[0],
                        base[1],
                        base[2],
                        (
                            "blueprint.entry_graph",
                            S::Reference(make_ref(RefTarget::Graph(self.graph))),
                        ),
                    ]),
                    false,
                )?;
            } else if callable {
                let kinds: &[ValueSource<'_>] = if node.template == NodeTemplate::CallTask {
                    &[S::Text("task")]
                } else {
                    &[S::Text("function"), S::Text("command")]
                };
                sink.property(
                    "blueprint.symbol_schema",
                    S::Object(&[
                        base[0],
                        base[1],
                        base[2],
                        ("blueprint.interface_kinds", S::List(kinds)),
                    ]),
                    false,
                )?;
            } else {
                sink.property("blueprint.symbol_schema", S::Object(&base), false)?;
            }
        }
        let optional_member = |id: Option<SymbolId>, group: &'static str| {
            if schema_walk {
                Some(RefSource {
                    document: self.document,
                    target: RefTarget::Schema(member_schema(group)),
                })
            } else {
                id.map(|id| make_ref(RefTarget::Member(definition, group, id)))
            }
        };
        let symbol = match node.property {
            NodePropertyRef::PublicInterface(p) => {
                optional_member(p.import.map(SymbolId::Import), "imports")
            }
            NodePropertyRef::Local(id) => {
                if schema_walk {
                    Some(RefSource {
                        document: self.document,
                        target: RefTarget::Schema(ReferenceSchema {
                            kind: "blueprint.local",
                            parts: LOCAL_PARTS,
                        }),
                    })
                } else {
                    id.map(|id| make_ref(RefTarget::Local(definition, graph, id)))
                }
            }
            NodePropertyRef::Variable(id) => {
                optional_member(id.map(SymbolId::Variable), "variables")
            }
            NodePropertyRef::Event(id) => optional_member(id.map(SymbolId::Event), "events"),
            NodePropertyRef::Binding(id) => optional_member(id.map(SymbolId::Binding), "bindings"),
            NodePropertyRef::Export(id) => optional_member(id.map(SymbolId::Export), "interfaces"),
            _ => None,
        };
        if let Some(symbol) = symbol {
            sink.property("blueprint.symbol", S::Reference(symbol), true)?;
        }
        if let NodePropertyRef::PublicInterface(p) = node.property {
            let receiver = || {
                if schema_walk {
                    S::Reference(RefSource {
                        document: self.document,
                        target: RefTarget::Schema(member_schema("events")),
                    })
                } else {
                    p.event
                        .map(|id| {
                            S::Reference(make_ref(RefTarget::Member(
                                definition,
                                "events",
                                SymbolId::Event(id),
                            )))
                        })
                        .unwrap_or(S::Null)
                }
            };
            let signature_from = || {
                if schema_walk {
                    S::Reference(RefSource {
                        document: self.document,
                        target: RefTarget::Schema(member_schema("imports")),
                    })
                } else {
                    p.import
                        .map(|id| {
                            S::Reference(make_ref(RefTarget::Member(
                                definition,
                                "imports",
                                SymbolId::Import(id),
                            )))
                        })
                        .unwrap_or(S::Null)
                }
            };

            let kinds: &[ValueSource<'_>] = match node.template {
                NodeTemplate::PublicCall => &[S::Text("command"), S::Text("function")],
                NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => {
                    &[S::Text("property")]
                }
                NodeTemplate::SubscribePublicSignal => &[S::Text("event")],
                _ => &[],
            };
            sink.property("blueprint.public_interface_kinds", S::List(kinds), false)?;
            if node.template == NodeTemplate::SubscribePublicSignal {
                sink.property("blueprint.receiver_event", receiver(), true)?;
                sink.property(
                    "blueprint.receiver_event_schema",
                    S::Object(&[
                        (
                            "blueprint.declaration_scope",
                            S::Reference(make_ref(RefTarget::Definition(definition))),
                        ),
                        ("blueprint.required_kind", S::Text("blueprint.event")),
                        ("blueprint.signature_from", signature_from()),
                        ("blueprint.allow_clear", S::Bool(true)),
                        (
                            "blueprint.signature_rule",
                            S::Text("exact input names/types/arity; receiver PortIds remain local"),
                        ),
                    ]),
                    false,
                )?;
            }
        }
        if matches!(node.property, NodePropertyRef::HostCall(_)) {
            sink.property(
                "blueprint.host_signature_schema",
                S::Object(&[
                    (
                        "blueprint.catalog_owner",
                        S::Reference(make_ref(RefTarget::Owner)),
                    ),
                    (
                        "blueprint.catalog_property",
                        S::Text("behavior.host_operations"),
                    ),
                    (
                        "blueprint.host_kind",
                        S::Text(match node.template {
                            NodeTemplate::HostQuery => "query",
                            NodeTemplate::HostCommand => "command",
                            _ => "task",
                        }),
                    ),
                ]),
                false,
            )?;
        }
        if let NodePropertyRef::Type(ty) = node.property {
            let types = [
                PinType::Boolean,
                PinType::Integer,
                PinType::Number,
                PinType::String,
                PinType::Text,
                PinType::Name,
                PinType::Color,
                PinType::Vector,
                PinType::Object,
                PinType::Any,
            ]
            .map(|ty| S::Text(crate::behavior::data_type_name(ty)));
            sink.property("blueprint.conversion_choices", S::List(&types), false)?;
            sink.property(
                "blueprint.conversion_type",
                S::PropertyText(crate::behavior::data_type_name(ty)),
                true,
            )?;
        }
        if let NodePropertyRef::Comparison(mode) = node.property {
            sink.property(
                "blueprint.comparison_choices",
                S::List(&[
                    S::Text("equal"),
                    S::Text("not_equal"),
                    S::Text("less"),
                    S::Text("less_equal"),
                    S::Text("greater"),
                    S::Text("greater_equal"),
                ]),
                false,
            )?;
            sink.property(
                "blueprint.comparison",
                S::PropertyText(comparison(mode)),
                true,
            )?;
        }
        if let NodePropertyRef::HostCall(call) = node.property
            && (call.operation.is_some() || schema_walk)
        {
            sink.property(
                "blueprint.host_signature",
                S::Object(&[
                    (
                        "blueprint.host_operation",
                        S::PropertyText(call.operation.map(|op| op.identifier()).unwrap_or("")),
                    ),
                    ("blueprint.host_version", S::Integer(call.version as i64)),
                ]),
                true,
            )?;
        }
        if let NodePropertyRef::LibraryCall(call) = node.property {
            sink.eligibility_slot()?;
            sink.property(
                "blueprint.library_error_mode",
                S::PropertyText(crate::library_error_authoring::error_mode_name(
                    call.error_mode,
                )),
                !schema_walk && self.eligible(),
            )?;
        }
        Ok(())
    }
}

struct Count(u64);
impl Write for Count {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| std::io::Error::other("node row count overflow"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn json_count(value: &(impl Serialize + ?Sized)) -> Result<u64, &'static str> {
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value).map_err(|_| "node row JSON counting failed")?;
    Ok(count.0)
}
struct DisplaySource<T>(T);
impl<T: fmt::Display> Serialize for DisplaySource<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}
impl Serialize for RefPath {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
#[derive(Serialize)]
struct IdentitySource {
    identity: &'static str,
    document: CellId,
    path: DisplaySource<RefPath>,
}
impl Serialize for RefSource {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut row = serializer.serialize_struct("SemanticRef", 2)?;
        row.serialize_field("kind", self.kind())?;
        row.serialize_field(
            "identity",
            &IdentitySource {
                identity: "document_path",
                document: self.document,
                path: DisplaySource(RefPath(self.target)),
            },
        )?;
        row.end()
    }
}
#[derive(Serialize)]
struct RelationSource {
    kind: &'static str,
    source: RefSource,
    target: RefSource,
    label: Option<&'static str>,
}
#[derive(Serialize)]
struct OriginSource {
    source_kind: &'static str,
    document: Option<CellId>,
    path: Option<DisplaySource<RefPath>>,
    span: Option<cell_semantics::SemanticSourceSpan>,
}
fn path_len(target: RefTarget) -> Result<u64, &'static str> {
    struct FormatCount(u64);
    impl fmt::Write for FormatCount {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0 = self.0.checked_add(text.len() as u64).ok_or(fmt::Error)?;
            Ok(())
        }
    }
    let mut count = FormatCount(0);
    write!(&mut count, "{}", RefPath(target)).map_err(|_| "node row path count failed")?;
    Ok(count.0)
}
fn string_native(len: u64) -> Result<u64, &'static str> {
    add(mul(len, 2)?, 32)
}
fn value_envelope(kind: &str, bytes: u64) -> Result<u64, &'static str> {
    // Adjacent-tag serde representation of SemanticValue.
    add(
        add("{\"kind\":\"\",\"value\":}".len() as u64, kind.len() as u64)?,
        bytes,
    )
}
fn property_envelope(value: u64, mutable: bool) -> Result<u64, &'static str> {
    add(
        "{\"value\":,\"mutable\":,\"sensitive\":false}".len() as u64,
        add(value, json_count(&mutable)?)?,
    )
}
#[derive(Clone, Copy, Default)]
struct ValueMetrics {
    native: u64,
    compact: u64,
    work: u64,
    temporary: u64,
}
#[derive(Clone, Copy, Default)]
struct SchemaEffects {
    native: RowExpression,
    compact: RowExpression,
    measurement_work: RowExpression,
    property_work: RowExpression,
    eligibility_lookups: u64,
}
impl SchemaEffects {
    fn text(&mut self, variable: RowVariable, property: bool) -> Result<(), &'static str> {
        self.native = self
            .native
            .checked_add(RowExpression::variable(variable, 2))?;
        self.compact = self
            .compact
            .checked_add(RowExpression::variable(variable, 6))?;
        self.measurement_work = self
            .measurement_work
            .checked_add(RowExpression::variable(variable, 8))?;
        if property {
            self.property_work = self
                .property_work
                .checked_add(RowExpression::variable(variable, 1))?;
        }
        Ok(())
    }
    fn opaque(&mut self) -> Result<(), &'static str> {
        self.native = self
            .native
            .checked_add(RowExpression::variable(RowVariable::PropertyCanonical, 2))?;
        self.compact = self
            .compact
            .checked_add(RowExpression::variable(RowVariable::PropertyCanonical, 2))?;
        self.measurement_work = self
            .measurement_work
            .checked_add(RowExpression::variable(RowVariable::RecordCanonical, 16))?;
        self.property_work = self
            .property_work
            .checked_add(RowExpression::variable(RowVariable::PropertyCanonical, 16))?;
        Ok(())
    }
}
struct Meter<'a, L, F> {
    layout: &'a L,
    reserve: &'a mut F,
    record_upper: u64,
    shape_only: bool,
    schema_walk: bool,
    effects: SchemaEffects,
    planned_work: u64,
    planned_stage: u64,
}
impl<L: SchemaContainerLayout, E, F: FnMut(SchemaPreparationCost) -> Result<(), E>>
    Meter<'_, L, F>
{
    fn pay(&mut self, work_units: u64, staged_bytes: u64) -> Result<(), RowBuildError<E>> {
        (self.reserve)(SchemaPreparationCost {
            work_units,
            staged_bytes,
            resident_bytes: 0,
        })
        .map_err(RowBuildError::Reservation)
    }
    fn text(&mut self, text: &str) -> Result<ValueMetrics, RowBuildError<E>> {
        let work = mul(text.len() as u64, 8).map_err(RowBuildError::Source)?;
        if self.shape_only {
            self.pay(size_of::<&str>() as u64, 0)?;
            self.planned_work = add(self.planned_work, work).map_err(RowBuildError::Source)?;
            self.planned_stage = add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
        } else {
            self.pay(work, 72)?;
        }
        Ok(ValueMetrics {
            native: string_native(text.len() as u64).map_err(RowBuildError::Source)?,
            compact: if self.shape_only {
                add(mul(text.len() as u64, 6).map_err(RowBuildError::Source)?, 2)
                    .map_err(RowBuildError::Source)?
            } else {
                json_count(text).map_err(RowBuildError::Source)?
            },
            work: text.len() as u64,
            temporary: 72,
        })
    }
    fn record_text(
        &mut self,
        text: &str,
        variable: RowVariable,
        property: bool,
    ) -> Result<ValueMetrics, RowBuildError<E>> {
        if !self.schema_walk {
            return self.text(text);
        }
        self.pay(size_of::<&str>() as u64, 0)?;
        self.effects
            .text(variable, property)
            .map_err(RowBuildError::Source)?;
        self.planned_stage = add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
        Ok(ValueMetrics {
            native: 32,
            compact: 2,
            work: 0,
            temporary: 72,
        })
    }
    fn reference(&mut self, reference: RefSource) -> Result<ValueMetrics, RowBuildError<E>> {
        // Typed IDs are inline fixed-width values; formatting streams directly
        // to a counter. The actual path width then determines owning allocation.
        self.pay((size_of::<RefSource>() * 16) as u64, 0)?;
        let path = path_len(reference.target).map_err(RowBuildError::Source)?;
        let kind = self.text(reference.kind())?;
        Ok(ValueMetrics {
            native: add(
                size_of::<SemanticRef>() as u64 + 64,
                add(
                    kind.native,
                    string_native(path).map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?,
            )
            .map_err(RowBuildError::Source)?,
            compact: json_count(&reference).map_err(RowBuildError::Source)?,
            work: add(kind.work, path).map_err(RowBuildError::Source)?,
            temporary: kind.temporary,
        })
    }
    fn value(&mut self, value: ValueSource<'_>) -> Result<ValueMetrics, RowBuildError<E>> {
        self.pay(size_of::<ValueSource<'_>>() as u64, 0)?;
        let mut result = ValueMetrics {
            native: size_of::<SemanticValue>() as u64,
            ..Default::default()
        };
        match value {
            ValueSource::Null => result.compact = "{\"kind\":\"null\"}".len() as u64,
            ValueSource::Bool(v) => {
                result.compact = value_envelope(
                    "bool",
                    if self.schema_walk {
                        5
                    } else {
                        json_count(&v).map_err(RowBuildError::Source)?
                    },
                )
                .map_err(RowBuildError::Source)?
            }
            ValueSource::Integer(v) => {
                result.compact = value_envelope(
                    "integer",
                    if self.schema_walk {
                        20
                    } else {
                        json_count(&v).map_err(RowBuildError::Source)?
                    },
                )
                .map_err(RowBuildError::Source)?
            }
            ValueSource::Number(v) => {
                result.compact = value_envelope(
                    "number",
                    if self.schema_walk {
                        24
                    } else {
                        json_count(&v).map_err(RowBuildError::Source)?
                    },
                )
                .map_err(RowBuildError::Source)?
            }
            ValueSource::Text(text) => {
                let text = self.text(text)?;
                result.native = add(result.native, text.native).map_err(RowBuildError::Source)?;
                result.compact =
                    value_envelope("text", text.compact).map_err(RowBuildError::Source)?;
                result.work = text.work;
                result.temporary = text.temporary;
            }
            ValueSource::TitleText(text) | ValueSource::PropertyText(text) => {
                let variable = if matches!(value, ValueSource::TitleText(_)) {
                    RowVariable::TitleUtf8
                } else {
                    RowVariable::PropertyUtf8
                };
                let text = self.record_text(text, variable, true)?;
                result.native = add(result.native, text.native).map_err(RowBuildError::Source)?;
                result.compact =
                    value_envelope("text", text.compact).map_err(RowBuildError::Source)?;
                result.work = text.work;
                result.temporary = text.temporary;
            }
            ValueSource::Reference(reference) => {
                let reference = self.reference(reference)?;
                result.native =
                    add(result.native, reference.native).map_err(RowBuildError::Source)?;
                result.compact = value_envelope("reference", reference.compact)
                    .map_err(RowBuildError::Source)?;
                result.work = reference.work;
                result.temporary = reference.temporary;
            }
            ValueSource::List(values) => {
                result.native = add(
                    result.native,
                    add(
                        mul(values.len() as u64, (4 * size_of::<SemanticValue>()) as u64)
                            .map_err(RowBuildError::Source)?,
                        128,
                    )
                    .map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?;
                let mut compact =
                    add(2, values.len().saturating_sub(1) as u64).map_err(RowBuildError::Source)?;
                for index in 0..values.len() {
                    self.pay(size_of::<ValueSource<'_>>() as u64, 0)?;
                    let child = self.value(values[index])?;
                    result.native =
                        add(result.native, child.native).map_err(RowBuildError::Source)?;
                    compact = add(compact, child.compact).map_err(RowBuildError::Source)?;
                    result.work = add(result.work, child.work).map_err(RowBuildError::Source)?;
                    result.temporary = result.temporary.max(child.temporary);
                }
                result.compact = value_envelope("list", compact).map_err(RowBuildError::Source)?;
            }
            ValueSource::Object(fields) => {
                let mut compact =
                    add(2, fields.len().saturating_sub(1) as u64).map_err(RowBuildError::Source)?;
                let mut max = 0;
                for index in 0..fields.len() {
                    self.pay(size_of::<(&str, ValueSource<'_>)>() as u64, 0)?;
                    let (key, value) = fields[index];
                    max = max.max(key.len());
                    let key = self.text(key)?;
                    let child = self.value(value)?;
                    result.native = add(
                        result.native,
                        add(key.native, child.native).map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    compact = add(
                        compact,
                        add(
                            add(key.compact, 1).map_err(RowBuildError::Source)?,
                            child.compact,
                        )
                        .map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    result.work = add(
                        result.work,
                        add(key.work, child.work).map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    result.temporary = result.temporary.max(child.temporary);
                }
                let map = self
                    .layout
                    .map(
                        fields.len(),
                        size_of::<SemanticName>(),
                        size_of::<SemanticValue>(),
                        max,
                    )
                    .map_err(RowBuildError::Source)?;
                result.native =
                    add(result.native, map.native_bytes).map_err(RowBuildError::Source)?;
                result.work = add(result.work, map.work_units).map_err(RowBuildError::Source)?;
                result.temporary =
                    add(result.temporary, map.temporary_bytes).map_err(RowBuildError::Source)?;
                result.compact =
                    value_envelope("object", compact).map_err(RowBuildError::Source)?;
            }
            ValueSource::NodeValue(property) => {
                return with_node_value(property, |value| self.value(value));
            }
            ValueSource::OpaqueJson(property) => {
                // Twice-escaped output is counted while serde emits its first
                // JSON layer. Nothing is collected into String or Value here.
                if self.schema_walk {
                    self.pay(size_of::<NodePropertyRef<'_>>() as u64, 0)?;
                    self.effects.opaque().map_err(RowBuildError::Source)?;
                    self.planned_stage =
                        add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
                    result.native = add(result.native, 128).map_err(RowBuildError::Source)?;
                    result.compact = value_envelope("text", 2).map_err(RowBuildError::Source)?;
                    result.temporary = 72;
                    return Ok(result);
                }
                let work = mul(self.record_upper, 16).map_err(RowBuildError::Source)?;
                if self.shape_only {
                    self.pay(size_of::<NodeProperty>() as u64, 0)?;
                    self.planned_work =
                        add(self.planned_work, work).map_err(RowBuildError::Source)?;
                    self.planned_stage =
                        add(self.planned_stage, 72).map_err(RowBuildError::Source)?;
                    result.native = add(
                        result.native,
                        string_native(self.record_upper)
                            .map_err(RowBuildError::Source)?
                            .max(128),
                    )
                    .map_err(RowBuildError::Source)?;
                    result.compact = value_envelope(
                        "text",
                        add(mul(self.record_upper, 2).map_err(RowBuildError::Source)?, 2)
                            .map_err(RowBuildError::Source)?,
                    )
                    .map_err(RowBuildError::Source)?;
                    result.work = work;
                    result.temporary = 72;
                    return Ok(result);
                }
                self.pay(work, 72)?;
                struct Escaped {
                    raw: u64,
                    escaped: u64,
                    limit: u64,
                }
                impl Write for Escaped {
                    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                        self.raw = self
                            .raw
                            .checked_add(bytes.len() as u64)
                            .filter(|n| *n <= self.limit)
                            .ok_or_else(|| {
                                std::io::Error::other("opaque property exceeds prepaid record")
                            })?;
                        for byte in bytes {
                            let width = match byte {
                                b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 8 | 12 => 2,
                                0..=31 => 6,
                                _ => 1,
                            };
                            self.escaped = self.escaped.checked_add(width).ok_or_else(|| {
                                std::io::Error::other("opaque property escape overflow")
                            })?;
                        }
                        Ok(bytes.len())
                    }
                    fn flush(&mut self) -> std::io::Result<()> {
                        Ok(())
                    }
                }
                let mut count = Escaped {
                    raw: 0,
                    escaped: 0,
                    limit: self.record_upper,
                };
                serde_json::to_writer(&mut count, &property).map_err(|_| {
                    RowBuildError::Source("opaque node property exceeds actual source bound")
                })?;
                result.native = add(
                    result.native,
                    string_native(count.raw)
                        .map_err(RowBuildError::Source)?
                        .max(128),
                )
                .map_err(RowBuildError::Source)?;
                result.compact = value_envelope(
                    "text",
                    add(count.escaped, 2).map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?;
                result.work = mul(count.raw, 16).map_err(RowBuildError::Source)?;
                result.temporary = 72;
            }
        }
        Ok(result)
    }
}
fn emit_value(value: ValueSource<'_>) -> Result<SemanticValue, &'static str> {
    Ok(match value {
        ValueSource::Null => SemanticValue::Null,
        ValueSource::Bool(v) => SemanticValue::Bool(v),
        ValueSource::Integer(v) => SemanticValue::Integer(v),
        ValueSource::Number(v) => SemanticValue::Number(v),
        ValueSource::Text(v) | ValueSource::TitleText(v) | ValueSource::PropertyText(v) => {
            SemanticValue::Text(v.to_owned())
        }
        ValueSource::Reference(v) => SemanticValue::Reference(Box::new(v.emit()?)),
        ValueSource::List(values) => SemanticValue::List(
            values
                .iter()
                .copied()
                .map(emit_value)
                .collect::<Result<_, _>>()?,
        ),
        ValueSource::Object(fields) => SemanticValue::Object(
            fields
                .iter()
                .map(|(key, value)| Ok((name(key)?, emit_value(*value)?)))
                .collect::<Result<_, &'static str>>()?,
        ),
        ValueSource::NodeValue(property) => return with_node_value(property, emit_value),
        ValueSource::OpaqueJson(property) => SemanticValue::Text(
            serde_json::to_string(&property).map_err(|_| "node property serialization failed")?,
        ),
    })
}
fn geometry_key(key: &str) -> bool {
    matches!(
        key,
        "blueprint.position_x" | "blueprint.position_y" | "blueprint.width" | "blueprint.height"
    )
}

#[derive(Default)]
struct PropertyMetrics {
    count: usize,
    body_count: usize,
    max_key: usize,
    body_max_key: usize,
    entries_compact: u64,
    body_entries_compact: u64,
    values_native: u64,
    body_values_native: u64,
    work: u64,
    temporary: u64,
    title_value: u64,
    enabled_value: u64,
}
struct PropertyMeter<'m, 'a, L, F> {
    meter: &'m mut Meter<'a, L, F>,
    metrics: PropertyMetrics,
}
impl<L: SchemaContainerLayout, E, F: FnMut(SchemaPreparationCost) -> Result<(), E>> PropertyVisitor
    for PropertyMeter<'_, '_, L, F>
{
    type Error = RowBuildError<E>;
    fn eligibility_slot(&mut self) -> Result<(), Self::Error> {
        if self.meter.schema_walk {
            self.meter.effects.eligibility_lookups =
                add(self.meter.effects.eligibility_lookups, 4).map_err(RowBuildError::Source)?;
        }
        Ok(())
    }
    fn property(
        &mut self,
        key: &'static str,
        value: ValueSource<'_>,
        mutable: bool,
    ) -> Result<(), Self::Error> {
        self.meter.pay(size_of::<SemanticProperty>() as u64, 0)?;
        let key_metric = self.meter.text(key)?;
        let value = self.meter.value(value)?;
        let compact = add(
            add(key_metric.compact, 1).map_err(RowBuildError::Source)?,
            property_envelope(
                value.compact,
                if self.meter.schema_walk {
                    false
                } else {
                    mutable
                },
            )
            .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        let native = add(key_metric.native, value.native).map_err(RowBuildError::Source)?;
        self.metrics.count += 1;
        self.metrics.max_key = self.metrics.max_key.max(key.len());
        self.metrics.entries_compact =
            add(self.metrics.entries_compact, compact).map_err(RowBuildError::Source)?;
        self.metrics.values_native =
            add(self.metrics.values_native, native).map_err(RowBuildError::Source)?;
        self.metrics.work = add(
            self.metrics.work,
            add(key_metric.work, value.work).map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        self.metrics.temporary = self.metrics.temporary.max(value.temporary);
        if !geometry_key(key) {
            self.metrics.body_count += 1;
            self.metrics.body_max_key = self.metrics.body_max_key.max(key.len());
            self.metrics.body_entries_compact =
                add(self.metrics.body_entries_compact, compact).map_err(RowBuildError::Source)?;
            self.metrics.body_values_native =
                add(self.metrics.body_values_native, native).map_err(RowBuildError::Source)?;
        }
        if key == "blueprint.title" {
            self.metrics.title_value = value.compact;
        }
        if key == "blueprint.enabled" {
            self.metrics.enabled_value = value.compact;
        }
        Ok(())
    }
}
fn json_object_bytes(entries: u64, count: usize) -> Result<u64, &'static str> {
    add(add(2, count.saturating_sub(1) as u64)?, entries)
}
fn map_schema_error<E>(error: SchemaBuildError<E>) -> RowBuildError<E> {
    match error {
        SchemaBuildError::Reservation(error) => RowBuildError::Reservation(error),
        SchemaBuildError::Source(error) => RowBuildError::Source(error),
    }
}
fn pay_eligibility<
    L: SchemaContainerLayout,
    E,
    F: FnMut(SchemaPreparationCost) -> Result<(), E>,
>(
    source: &NodeRowSource<'_>,
    meter: &mut Meter<'_, L, F>,
) -> Result<u64, RowBuildError<E>> {
    let Some(definition) = source.definition else {
        return Ok(0);
    };
    let NodePropertyRef::LibraryCall(call) = source.node.property else {
        return Ok(0);
    };
    if call.import.is_none() || call.function_id.is_empty() {
        return Ok(0);
    }
    if let Some(lookup) = source.signature_lookup {
        let work = mul(lookup.source_work, 4).map_err(RowBuildError::Source)?;
        let temporary = mul(lookup.source_temporary, 4).map_err(RowBuildError::Source)?;
        meter.pay(work, temporary)?;
        let Some(NodeProperty::LibraryCall(author)) = source.node.author_property else {
            return Err(RowBuildError::Source(
                "selected cached row requires its complete author property source",
            ));
        };
        lookup.lookup.library_callable(author).map_err(|_| {
            RowBuildError::Source(
                "selected node eligibility source is missing from the matched signature cache",
            )
        })?;
        return Ok(work);
    }
    let mut work = 0;
    for import in &definition.library_imports {
        meter.pay(
            (4 * size_of::<blueprint_definition::LibraryImport>()) as u64,
            0,
        )?;
        work = add(
            work,
            (4 * size_of::<blueprint_definition::LibraryImport>()) as u64,
        )
        .map_err(RowBuildError::Source)?;
        if Some(import.id) != call.import {
            continue;
        }
        for function in &import.library.functions {
            meter.pay(
                (4 * size_of::<blueprint_definition::function_library::CallableSpec>()) as u64,
                0,
            )?;
            work = add(
                work,
                (4 * size_of::<blueprint_definition::function_library::CallableSpec>()) as u64,
            )
            .map_err(RowBuildError::Source)?;
            let compare = add(function.id.len() as u64, call.function_id.len() as u64)
                .map_err(RowBuildError::Source)?;
            meter.pay(mul(compare, 4).map_err(RowBuildError::Source)?, 0)?;
            work = add(work, mul(compare, 4).map_err(RowBuildError::Source)?)
                .map_err(RowBuildError::Source)?;
        }
        for reference in &import.callables {
            meter.pay(
                (4 * size_of::<blueprint_definition::function_library::ExactCallableRef>()) as u64,
                0,
            )?;
            work = add(
                work,
                (4 * size_of::<blueprint_definition::function_library::ExactCallableRef>()) as u64,
            )
            .map_err(RowBuildError::Source)?;
            let compare = add(
                reference.identity.function_id.len() as u64,
                call.function_id.len() as u64,
            )
            .map_err(RowBuildError::Source)?;
            meter.pay(mul(compare, 4).map_err(RowBuildError::Source)?, 0)?;
            work = add(work, mul(compare, 4).map_err(RowBuildError::Source)?)
                .map_err(RowBuildError::Source)?;
        }
    }
    Ok(work)
}
/// Measures the exact row definition, including real author-source enrichment.
/// No owning node/reference/schema or property JSON exists during this step.
pub(crate) fn measure_node_row<'s, 'a, E>(
    source: &'s NodeRowSource<'a>,
    layout: &impl SchemaContainerLayout,
    reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<MeasuredNodeRow<'s, 'a>, RowBuildError<E>> {
    measure_node_row_inner(source, layout, reserve, None, false, None, false, None)
}
fn measure_node_row_inner<'s, 'a, E>(
    source: &'s NodeRowSource<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    prepared: Option<&'s PreparedRowSchema<'a>>,
    shape_only: bool,
    planned: Option<&mut (u64, u64)>,
    schema_walk: bool,
    effects: Option<&mut SchemaEffects>,
) -> Result<MeasuredNodeRow<'s, 'a>, RowBuildError<E>> {
    let mut meter = Meter {
        layout,
        reserve: &mut reserve,
        record_upper: source.record_compact_upper,
        shape_only,
        schema_walk,
        effects: SchemaEffects::default(),
        planned_work: 0,
        planned_stage: 0,
    };
    meter.pay(size_of::<NodeRowSource<'_>>() as u64, 0)?;
    if source.registry.template != source.node.template {
        return Err(RowBuildError::Source(
            "row definition does not match author template",
        ));
    }
    let eligibility_work = if schema_walk {
        0
    } else {
        pay_eligibility(source, &mut meter)?
    };
    let eligibility_temporary = if eligibility_work == 0 {
        0
    } else {
        source
            .signature_lookup
            .map_or(Ok(0), |lookup| mul(lookup.source_temporary, 4))
            .map_err(RowBuildError::Source)?
    };
    let mut props = PropertyMeter {
        meter: &mut meter,
        metrics: PropertyMetrics::default(),
    };
    source.visit_properties_mode(&mut props, schema_walk)?;
    let props = props.metrics;
    let map = layout
        .map(
            props.count,
            size_of::<SemanticName>(),
            size_of::<SemanticProperty>(),
            props.max_key,
        )
        .map_err(RowBuildError::Source)?;
    let body_map = layout
        .map(
            props.body_count,
            size_of::<SemanticName>(),
            size_of::<SemanticProperty>(),
            props.body_max_key,
        )
        .map_err(RowBuildError::Source)?;
    let props_compact =
        json_object_bytes(props.entries_compact, props.count).map_err(RowBuildError::Source)?;
    let body_props_compact = json_object_bytes(props.body_entries_compact, props.body_count)
        .map_err(RowBuildError::Source)?;
    let props_native = add(props.values_native, map.native_bytes).map_err(RowBuildError::Source)?;
    let body_props_native =
        add(props.body_values_native, body_map.native_bytes).map_err(RowBuildError::Source)?;
    let reference = source.reference(RefTarget::Node(source.graph, source.node.id));
    let reference = if schema_walk {
        reference.schema()
    } else {
        reference
    };
    let graph = source.reference(RefTarget::Graph(source.graph));
    let graph = if schema_walk { graph.schema() } else { graph };
    let node_ref = meter.reference(reference)?;
    let relation_source = meter.reference(reference)?;
    let graph_ref = meter.reference(graph)?;
    let kind = meter.text(source.registry.kind.as_str())?;
    let label = meter.record_text(source.title(), RowVariable::TitleUtf8, false)?;
    let description = meter.text(&source.registry.description)?;
    let relation_kind = meter.text("semantic.contained_by")?;
    let origin_kind = meter.text("editor.blueprint_node")?;
    meter.pay((size_of::<RefSource>() * 16) as u64, 0)?;
    let origin_path = path_len(reference.target).map_err(RowBuildError::Source)?;
    let mut action_native = 128;
    let mut action_compact = 2;
    let mut action_count = 0u64;
    let mut max_operation_bytes = 0u64;
    let mut action_work = 0;
    let mut action_temporary = 0;
    for operation in source.action_names_mode(schema_walk) {
        // Search the actual schema, paying before reading/comparing candidates.
        if prepared.is_none() {
            for segment in source.actions.segments {
                meter.pay(size_of::<&[actions::OperationSource<'_>]>() as u64, 0)?;
                for candidate in *segment {
                    meter.pay(size_of::<actions::OperationSource<'_>>() as u64, 0)?;
                    meter.pay(
                        mul(
                            add(
                                candidate.action.operation.len() as u64,
                                operation.len() as u64,
                            )
                            .map_err(RowBuildError::Source)?,
                            4,
                        )
                        .map_err(RowBuildError::Source)?,
                        0,
                    )?;
                }
            }
        }
        let action = prepared
            .and_then(|schema| schema.action(operation).map(|item| item.action))
            .or_else(|| {
                if prepared.is_none() {
                    source.actions.action(operation)
                } else {
                    None
                }
            });
        let Some(action) = action else {
            // normalize_graph_node has always filter_mapped raw affordances
            // through the actual Behavior catalog. Author projection preserves
            // that rule after the catalog lookup has been prepaid. Raw getters
            // require every declared raw action and never synthesize a fallback.
            if source.definition.is_some() || schema_walk {
                continue;
            }
            return Err(RowBuildError::MissingAffordance { operation });
        };
        let metrics = if let Some(schema) = prepared {
            meter.pay(size_of::<PreparedRowAction<'_>>() as u64, 0)?;
            schema
                .action(operation)
                .expect("selected prepared action")
                .metrics
        } else {
            actions::measure_action(&action, layout, &mut *meter.reserve)
                .map_err(map_schema_error)?
        };
        max_operation_bytes = max_operation_bytes.max(action.operation.len() as u64);
        action_native = add(
            action_native,
            add(
                metrics.native_bytes,
                (3 * size_of::<SemanticActionDescriptor>()) as u64,
            )
            .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        action_compact = add(action_compact, metrics.json_bytes).map_err(RowBuildError::Source)?;
        action_work = add(action_work, metrics.work_units).map_err(RowBuildError::Source)?;
        action_temporary =
            add(action_temporary, metrics.temporary_bytes).map_err(RowBuildError::Source)?;
        action_count += 1;
    }
    action_compact =
        add(action_compact, action_count.saturating_sub(1)).map_err(RowBuildError::Source)?;
    // Match SemanticSnapshot::canonicalize using actual count/name widths.
    // The owning emitter's unstable sort needs no temporary allocation.
    action_work = add(
        action_work,
        mul(
            mul(action_count, action_count).map_err(RowBuildError::Source)?,
            mul(max_operation_bytes, 2).map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?,
    )
    .map_err(RowBuildError::Source)?;
    let state = SemanticState {
        enabled: if schema_walk { false } else { source.enabled() },
        selected: !schema_walk && source.definition.is_none() && source.selected,
        ..Default::default()
    };
    let relation = RelationSource {
        kind: "semantic.contained_by",
        source: reference,
        target: graph,
        label: None,
    };
    let origin = OriginSource {
        source_kind: "editor.blueprint_node",
        document: Some(source.document),
        path: Some(DisplaySource(RefPath(reference.target))),
        span: None,
    };
    // All inputs to these serializer calls have already been visited/reserved.
    let fields = [
        ("reference", node_ref.compact),
        ("kind", kind.compact),
        ("label", label.compact),
        ("description", description.compact),
        ("state", json_count(&state).map_err(RowBuildError::Source)?),
        ("properties", props_compact),
        (
            "relations",
            add(json_count(&relation).map_err(RowBuildError::Source)?, 2)
                .map_err(RowBuildError::Source)?,
        ),
        ("affordances", action_compact),
        (
            "origin",
            json_count(&origin).map_err(RowBuildError::Source)?,
        ),
    ];
    let mut compact = 2 + (fields.len() - 1) as u64;
    for (key, bytes) in fields {
        compact = add(
            compact,
            add(
                add(json_count(key).map_err(RowBuildError::Source)?, 1)
                    .map_err(RowBuildError::Source)?,
                bytes,
            )
            .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
    }
    let mut native = size_of::<SemanticNode>() as u64;
    for bytes in [
        node_ref.native,
        relation_source.native,
        graph_ref.native,
        kind.native,
        label.native,
        description.native,
        relation_kind.native,
        origin_kind.native,
        string_native(origin_path).map_err(RowBuildError::Source)?,
        props_native,
        action_native,
        (4 * size_of::<SemanticRelation>() + 128) as u64,
    ] {
        native = add(native, bytes).map_err(RowBuildError::Source)?;
    }
    let metrics = NodeRowMetrics {
        native_bytes: native,
        compact_bytes: compact,
        body_native_bytes: add(
            native
                .checked_sub(props_native)
                .ok_or(RowBuildError::Source("row body native underflow"))?,
            body_props_native,
        )
        .map_err(RowBuildError::Source)?,
        body_compact_bytes: add(
            compact
                .checked_sub(props_compact)
                .ok_or(RowBuildError::Source("row body compact underflow"))?,
            body_props_compact,
        )
        .map_err(RowBuildError::Source)?,
        geometry_compact_bytes: props_compact
            .checked_sub(body_props_compact)
            .ok_or(RowBuildError::Source("row geometry width underflow"))?,
        label_compact_bytes: label.compact,
        title_value_compact_bytes: props.title_value,
        enabled_value_compact_bytes: props.enabled_value,
        state_enabled_compact_bytes: json_count(&source.enabled())
            .map_err(RowBuildError::Source)?,
        work_units: add(
            add(
                add(
                    mul(native, 8).map_err(RowBuildError::Source)?,
                    mul(compact, 4).map_err(RowBuildError::Source)?,
                )
                .map_err(RowBuildError::Source)?,
                props.work,
            )
            .map_err(RowBuildError::Source)?,
            add(action_work, eligibility_work).map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?,
        temporary_bytes: add(
            add(
                add(props.temporary, map.temporary_bytes).map_err(RowBuildError::Source)?,
                add(action_temporary, 72).map_err(RowBuildError::Source)?,
            )
            .map_err(RowBuildError::Source)?,
            eligibility_temporary,
        )
        .map_err(RowBuildError::Source)?,
        eligibility_work_units: eligibility_work,
        eligibility_temporary_bytes: eligibility_temporary,
    };
    if let Some(planned) = planned {
        *planned = (meter.planned_work, meter.planned_stage);
    }
    if let Some(effects) = effects {
        *effects = meter.effects;
    }
    Ok(MeasuredNodeRow {
        source,
        metrics,
        prepared,
    })
}
/// Uses the same borrowed property/Ref/action sources that were measured. The
/// callback locks owning work and bytes before the first name, path, or Vec.
pub(crate) fn materialize_node_row<E>(
    measured: MeasuredNodeRow<'_, '_>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<SemanticNode, RowBuildError<E>> {
    let metrics = measured.metrics;
    reserve(SchemaPreparationCost {
        work_units: metrics.work_units,
        staged_bytes: add(metrics.native_bytes, metrics.temporary_bytes)
            .map_err(RowBuildError::Source)?,
        resident_bytes: metrics.native_bytes,
    })
    .map_err(RowBuildError::Reservation)?;
    emit_node_row_prepared(measured.source, measured.prepared).map_err(|error| match error {
        RowEmitError::Source(message) => RowBuildError::Source(message),
        RowEmitError::MissingAffordance(operation) => {
            RowBuildError::MissingAffordance { operation }
        }
    })
}
/// Pure getter compatibility. Formal Project preparation calls measure and
/// materialize with its original budget; this function creates no budget waiver.
pub(crate) fn utility_node_row(source: &NodeRowSource<'_>) -> SemanticNode {
    emit_node_row(source).expect("valid borrowed node row source")
}
#[derive(Debug)]
enum RowEmitError {
    Source(&'static str),
    MissingAffordance(&'static str),
}
impl From<&'static str> for RowEmitError {
    fn from(message: &'static str) -> Self {
        Self::Source(message)
    }
}
fn emit_node_row(source: &NodeRowSource<'_>) -> Result<SemanticNode, RowEmitError> {
    emit_node_row_prepared(source, None)
}
fn emit_node_row_prepared(
    source: &NodeRowSource<'_>,
    prepared: Option<&PreparedRowSchema<'_>>,
) -> Result<SemanticNode, RowEmitError> {
    struct Emit(BTreeMap<SemanticName, SemanticProperty>);
    impl PropertyVisitor for Emit {
        type Error = &'static str;
        fn property(
            &mut self,
            key: &'static str,
            value: ValueSource<'_>,
            mutable: bool,
        ) -> Result<(), Self::Error> {
            self.0.insert(
                name(key)?,
                SemanticProperty {
                    value: emit_value(value)?,
                    mutable,
                    sensitive: false,
                },
            );
            Ok(())
        }
    }
    let mut properties = Emit(BTreeMap::new());
    source.visit_properties(&mut properties)?;
    let reference = source.reference(RefTarget::Node(source.graph, source.node.id));
    let mut affordances = Vec::new();
    for operation in source.action_names() {
        let action = prepared
            .and_then(|schema| schema.action(operation).map(|item| item.action))
            .or_else(|| {
                if prepared.is_none() {
                    source.actions.action(operation)
                } else {
                    None
                }
            });
        let Some(action) = action else {
            if source.definition.is_some() {
                continue;
            }
            return Err(RowEmitError::MissingAffordance(operation));
        };
        affordances.push(action.emit()?);
    }
    // Roles select unique operations. This has the same observable order as
    // the snapshot's stable canonical sort, without a sorting allocation.
    affordances.sort_unstable_by(|left, right| left.operation.cmp(&right.operation));
    Ok(SemanticNode {
        reference: reference.emit()?,
        kind: source.registry.kind.clone(),
        label: source.title().to_owned(),
        description: Some(source.registry.description.clone()),
        state: SemanticState {
            enabled: source.enabled(),
            selected: source.definition.is_none() && source.selected,
            ..Default::default()
        },
        properties: properties.0,
        relations: vec![SemanticRelation {
            kind: name("semantic.contained_by")?,
            source: reference.emit()?,
            target: source.reference(RefTarget::Graph(source.graph)).emit()?,
            label: None,
        }],
        affordances,
        origin: Some(SemanticOrigin {
            source_kind: name("editor.blueprint_node")?,
            document: Some(source.document),
            path: Some(RefPath(reference.target).to_string()),
            span: None,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlueprintNodeRegistry, NodeTemplate};
    use actions::{ActionSchemaFlavor, SchemaMapLayout};

    #[inline(never)]
    fn behavior_source_for_preparation() -> ActionSchemaSource<'static> {
        actions::current_source(ActionSchemaFlavor::Behavior)
    }
    #[inline(never)]
    fn behavior_source_for_measurement() -> ActionSchemaSource<'static> {
        actions::current_source(ActionSchemaFlavor::Behavior)
    }

    #[test]
    fn prepared_current_schema_accepts_independent_source_calls_for_real_row_measurement() {
        let prepared = prepare_row_schema(behavior_source_for_preparation(), &layout, |_| {
            Ok::<_, ()>(())
        })
        .unwrap();
        let registry = BlueprintNodeRegistry::new();
        let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::Float);
        let GraphTarget::Definition {
            definition: definition_id,
            graph: graph_id,
        } = graph();
        let definition: BlueprintDefinition = serde_json::from_value(serde_json::json!({
            "id": definition_id,
            "graphs": [{
                "id": graph_id,
                "name": "schema source measurement",
                "data": { "nodes": [node], "connections": [] }
            }]
        }))
        .unwrap();
        definition.validate(Default::default()).unwrap();
        let node = &definition.graph(graph_id).unwrap().nodes[0];
        for _ in 0..8 {
            let actions = behavior_source_for_measurement();
            let mut source = make_source(
                node,
                registry.definition(node.template),
                &actions,
                [0.; 4],
                json_count(node).unwrap(),
            );
            // Behavior actions describe the normalized author row. Its source
            // is the actual node in this owning definition, not a raw getter.
            source.definition = Some(&definition);
            RowSchemaUpper::measure(&source, &prepared, &layout, |_| Ok::<_, ()>(()))
                .expect("the same immutable current schema must retain its source identity");
        }
    }

    #[test]
    fn prepared_current_schema_still_rejects_changed_identity_groups_and_contents() {
        let actions = behavior_source_for_preparation();
        let prepared = prepare_row_schema(actions, &layout, |_| Ok::<_, ()>(())).unwrap();
        let rejects = |source: &ActionSchemaSource<'_>| {
            assert!(matches!(
                prepared.check(source, &mut |_| Ok::<_, ()>(())),
                Err(RowBuildError::Source("row action schema source changed"))
            ));
        };
        for field in 0..6 {
            let mut changed = actions;
            match field {
                0 => changed.identity.namespace = "different.source",
                1 => changed.identity.generation += 1,
                2 => changed.identity.schema += 1,
                3 => changed.identity.rules += 1,
                4 => changed.flavor = ActionSchemaFlavor::CurrentProject,
                _ => changed.domain = "different.domain",
            }
            rejects(&changed);
        }
        let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
        groups.pop();
        rejects(&ActionSchemaSource {
            segments: &groups,
            ..actions
        });
        let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
        groups.swap(0, 1);
        rejects(&ActionSchemaSource {
            segments: &groups,
            ..actions
        });

        // Even identical data in unrelated storage is not the prepared source.
        // A same-generation replacement must not inherit the old measurements.
        let mut copied = actions.segments[0].to_vec();
        {
            let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
            groups[0] = &copied;
            rejects(&ActionSchemaSource {
                segments: &groups,
                ..actions
            });
        }
        copied[0].action.label = "changed action contents";
        let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
        groups[0] = &copied;
        rejects(&ActionSchemaSource {
            segments: &groups,
            ..actions
        });
    }

    fn id(byte: u8) -> CellId {
        CellId::from_bytes([byte; 16]).unwrap()
    }
    fn layout(
        entries: usize,
        key: usize,
        value: usize,
        max: usize,
    ) -> Result<SchemaMapLayout, &'static str> {
        let nodes = if entries == 0 {
            0
        } else {
            1 + (entries - 1) / 5
        };
        let native = (nodes * (11 * (key + value) + 12 * size_of::<usize>() + 256)) as u64;
        Ok(SchemaMapLayout {
            native_bytes: native,
            work_units: native + (entries * max * 8) as u64,
            temporary_bytes: 128,
        })
    }
    fn graph() -> GraphTarget {
        GraphTarget::Definition {
            definition: DefinitionId::from_raw(id(41)),
            graph: GraphId::from_raw(id(42)),
        }
    }
    fn raw_operations() -> [actions::OperationSource<'static>; 7] {
        [
            "blueprint.node_explain",
            "blueprint.node_move",
            "blueprint.node_clone",
            "blueprint.property_set",
            "blueprint.node_delete",
            "blueprint.library_call_rebind",
            "blueprint.library_error_mode",
        ]
        .map(|operation| actions::OperationSource {
            target_kinds: &[],
            action: actions::raw_action_source(operation).expect("actual raw node action"),
        })
    }
    fn raw_schema<'a>(
        segments: &'a [&'a [actions::OperationSource<'a>]],
    ) -> ActionSchemaSource<'a> {
        ActionSchemaSource {
            flavor: ActionSchemaFlavor::Custom,
            identity: actions::SchemaSourceIdentity {
                namespace: "cell.blueprint.actions.raw-node-row",
                generation: 1,
                schema: cell_semantics::SEMANTIC_SCHEMA_VERSION,
                rules: 1,
            },
            domain: "cell.blueprint",
            segments,
        }
    }
    fn report_first_difference(
        template: NodeTemplate,
        mode: &str,
        left: &SemanticNode,
        right: &SemanticNode,
    ) {
        fn first(
            path: &str,
            left: &serde_json::Value,
            right: &serde_json::Value,
        ) -> Option<(String, String, String)> {
            if left == right {
                return None;
            }
            match (left, right) {
                (serde_json::Value::Object(left), serde_json::Value::Object(right)) => {
                    let null = serde_json::Value::Null;
                    for key in left.keys().chain(right.keys()) {
                        let left = left.get(key).unwrap_or(&null);
                        let right = right.get(key).unwrap_or(&null);
                        if let Some(diff) = first(&format!("{path}/{key}"), left, right) {
                            return Some(diff);
                        }
                    }
                }
                (serde_json::Value::Array(left), serde_json::Value::Array(right))
                    if left.len() == right.len() =>
                {
                    for (index, (left, right)) in left.iter().zip(right).enumerate() {
                        if let Some(diff) = first(&format!("{path}/{index}"), left, right) {
                            return Some(diff);
                        }
                    }
                }
                _ => {}
            }
            Some((path.to_owned(), left.to_string(), right.to_string()))
        }
        if left != right {
            let diff = first(
                "",
                &serde_json::to_value(left).unwrap(),
                &serde_json::to_value(right).unwrap(),
            )
            .unwrap();
            eprintln!(
                "NODE_ROW_FIRST_DIFF template={template:?} mode={mode} path={} left={} right={}",
                diff.0, diff.1, diff.2
            );
        }
    }
    fn current_getter_row(
        node: &NodeData,
        registry: &BlueprintNodeRegistry,
        geometry: [f32; 4],
    ) -> SemanticNode {
        let mut editor = crate::BlueprintEditor::new();
        editor.nodes.push(BlueprintNode {
            id: node.id,
            template: node.template,
            title: node.title.clone(),
            position: math::Vec2::new(geometry[0], geometry[1]),
            size: math::Vec2::new(geometry[2], geometry[3]),
            enabled: node.enabled,
            property: node.property.clone(),
            format_text_arguments: node.format_text_arguments,
            pin_ids: node.pins.clone(),
            dynamic_pins: node.dynamic_pins.clone(),
        });
        editor.selected_node = Some(node.id);
        let adapter =
            crate::BlueprintSemanticAdapter::new_for_graph(id(40), graph(), 0, &editor, registry);
        adapter
            .node_family_snapshot(node.id)
            .expect("current getter family")
            .nodes
            .into_iter()
            .find(|row| row.reference == crate::node_semantic_ref(id(40), graph(), node.id))
            .expect("current raw node row")
    }
    fn make_source<'a>(
        node: &'a NodeData,
        registry: &'a BlueprintNodeDefinition,
        actions: &'a ActionSchemaSource<'a>,
        geometry: [f32; 4],
        record_compact_upper: u64,
    ) -> NodeRowSource<'a> {
        NodeRowSource {
            document: id(40),
            graph: graph(),
            node: NodeRecordView::from_author(node),
            geometry,
            selected: true,
            registry,
            definition: None,
            signature_lookup: None,
            actions,
            overrides: RowOverrides::default(),
            record_compact_upper,
        }
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn all_real_node_rows_count_exact_json_and_dominate_owning_allocations() {
        let registry = BlueprintNodeRegistry::new();
        let raw_operations = raw_operations();
        let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
        let actions = raw_schema(raw_segments);
        for template in NodeTemplate::ALL {
            let mut node = NodeData::new(NodeId::from_raw(id(43)), template);
            node.title = format!("actual \"{}\"\n标题", template.title());
            let record = json_count(&node).unwrap();
            let source = make_source(
                &node,
                registry.definition(template),
                &actions,
                [1.25, -2., 300., 180.],
                record,
            );
            let measured = measure_node_row(&source, &layout, |_| Ok::<_, ()>(())).unwrap();
            let metrics = measured.metrics();
            let ((row, _), peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
                let row = materialize_node_row(measured, |_| Ok::<_, ()>(())).unwrap();
                (row, ())
            });
            assert_eq!(
                metrics.compact_bytes,
                json_count(&row).unwrap(),
                "template={template:?}"
            );
            assert!(
                peak as u64 <= metrics.native_bytes + metrics.temporary_bytes,
                "template={template:?} peak={peak} metrics={metrics:?}"
            );
            assert_eq!(
                row.reference,
                crate::node_semantic_ref(id(40), graph(), node.id)
            );
            assert_eq!(
                row.relations[0].target,
                crate::graph_semantic_ref(id(40), graph())
            );
            assert_eq!(row.label, node.title);
            let oracle = current_getter_row(&node, &registry, source.geometry);
            report_first_difference(template, "raw", &row, &oracle);
            assert_eq!(
                row, oracle,
                "raw current getter mismatch template={template:?}"
            );
            let author_definition: BlueprintDefinition = serde_json::from_value(serde_json::json!({
                "id": match graph() { GraphTarget::Definition { definition, .. } => definition }, "graphs": []
            })).unwrap();
            let author_actions = actions::current_source(ActionSchemaFlavor::Behavior);
            let mut author_source = make_source(
                &node,
                registry.definition(template),
                &author_actions,
                source.geometry,
                record,
            );
            author_source.definition = Some(&author_definition);
            let author_measured =
                measure_node_row(&author_source, &layout, |_| Ok::<_, ()>(())).unwrap();
            let author_metrics = author_measured.metrics();
            let author_row = materialize_node_row(author_measured, |_| Ok::<_, ()>(())).unwrap();
            let mut normalized_oracle = oracle;
            crate::behavior::normalize_author_node_row(
                &author_definition,
                &node,
                &mut normalized_oracle,
            );
            report_first_difference(template, "author", &author_row, &normalized_oracle);
            assert_eq!(
                author_row, normalized_oracle,
                "normalized current getter mismatch template={template:?}"
            );
            assert_eq!(
                author_metrics.compact_bytes,
                json_count(&author_row).unwrap()
            );
            let moved = make_source(
                &node,
                registry.definition(template),
                &actions,
                [-100000., 0.000001, 400.125, 250.],
                record,
            );
            let moved_metrics = measure_node_row(&moved, &layout, |_| Ok::<_, ()>(()))
                .unwrap()
                .metrics();
            assert_eq!(
                metrics.body_compact_bytes, moved_metrics.body_compact_bytes,
                "template={template:?}"
            );
            assert_eq!(
                metrics.body_native_bytes, moved_metrics.body_native_bytes,
                "template={template:?}"
            );
        }
    }
    #[test]
    fn title_override_is_actual_label_and_opaque_overrides_are_preserved() {
        let registry = BlueprintNodeRegistry::new();
        let raw_operations = raw_operations();
        let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
        let actions = raw_schema(raw_segments);
        let mut node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::LibraryCall);
        let NodeProperty::LibraryCall(call) = &mut node.property else {
            unreachable!()
        };
        call.function_id = "unregistered.external.function".into();
        call.parameter_overrides.insert(
            blueprint_definition::FieldId::from_raw(id(45)),
            blueprint_definition::AuthorValue::Text("large \"覆盖\"\nvalue".repeat(1024)),
        );
        let mut source = make_source(
            &node,
            registry.definition(node.template),
            &actions,
            [0., 0., 320., 180.],
            json_count(&node).unwrap(),
        );
        source.overrides = RowOverrides {
            title: Some("new \"actual\" title"),
            enabled: Some(false),
        };
        let measured = measure_node_row(&source, &layout, |_| Ok::<_, ()>(())).unwrap();
        let metrics = measured.metrics();
        let row = materialize_node_row(measured, |_| Ok::<_, ()>(())).unwrap();
        assert_eq!(row.label, "new \"actual\" title");
        assert!(!row.state.enabled);
        let value = &row.properties[&name("blueprint.value").unwrap()].value;
        let SemanticValue::Text(value) = value else {
            panic!("opaque author property")
        };
        assert_eq!(
            serde_json::from_str::<NodeProperty>(value).unwrap(),
            node.property
        );
        assert_eq!(json_count(&row).unwrap(), metrics.compact_bytes);
    }
    #[test]
    fn original_reservation_errors_precede_measurement_and_materialization() {
        let registry = BlueprintNodeRegistry::new();
        let raw_operations = raw_operations();
        let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
        let actions = raw_schema(raw_segments);
        let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::Float);
        let source = make_source(
            &node,
            registry.definition(node.template),
            &actions,
            [0., 0., 200., 120.],
            json_count(&node).unwrap(),
        );
        assert!(matches!(
            measure_node_row(&source, &layout, |_| Err(91u16)),
            Err(RowBuildError::Reservation(91))
        ));
        let measured = measure_node_row(&source, &layout, |_| Ok::<_, u16>(())).unwrap();
        assert!(matches!(
            materialize_node_row(measured, |_| Err(92u16)),
            Err(RowBuildError::Reservation(92))
        ));
        // Raw rows cannot silently consume a normalized catalog that omits
        // their explanatory action. The missing operation stays observable.
        let behavior_actions = actions::current_source(ActionSchemaFlavor::Behavior);
        let mismatched = make_source(
            &node,
            registry.definition(node.template),
            &behavior_actions,
            source.geometry,
            source.record_compact_upper,
        );
        assert!(matches!(
            measure_node_row(&mismatched, &layout, |_| Ok::<_, u16>(())),
            Err(RowBuildError::MissingAffordance {
                operation: "blueprint.node_explain"
            })
        ));
    }
    #[test]
    fn opaque_json_cannot_exceed_the_bound_of_its_exact_author_record() {
        let registry = BlueprintNodeRegistry::new();
        let raw_operations = raw_operations();
        let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
        let actions = raw_schema(raw_segments);
        let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::LibraryCall);
        let source = make_source(
            &node,
            registry.definition(node.template),
            &actions,
            [0., 0., 300., 180.],
            1,
        );
        assert!(matches!(
            measure_node_row(&source, &layout, |_| Ok::<_, ()>(())),
            Err(RowBuildError::Source(_))
        ));
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn typed_reference_metrics_match_actual_node_and_pin_refs_without_heap() {
        let node = NodeId::from_raw(id(43));
        let pin = BlueprintPinId::from_raw(id(44));
        let (node_metrics, peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||
            measure_node_reference(id(40), graph(), node, |_| Ok::<_, ()>(())).unwrap());
        assert_eq!(
            peak, 0,
            "typed node reference measurement must not own a path"
        );
        assert_eq!(
            node_metrics.compact_bytes,
            json_count(&crate::node_semantic_ref(id(40), graph(), node)).unwrap()
        );
        let (pin_metrics, peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||
            measure_pin_reference(id(40), graph(), node, pin, |_| Ok::<_, ()>(())).unwrap());
        assert_eq!(
            peak, 0,
            "typed pin reference measurement must not own a path"
        );
        assert_eq!(
            pin_metrics.compact_bytes,
            json_count(&crate::pin_semantic_ref(id(40), graph(), node, pin)).unwrap()
        );
        assert!(pin_metrics.path_bytes > node_metrics.path_bytes);
        assert!(pin_metrics.native_bytes > node_metrics.native_bytes);
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn prepared_schema_upper_covers_every_exact_measure_callback_and_row() {
        let registry = BlueprintNodeRegistry::new();
        let raw_operations = raw_operations();
        let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
        let actions = raw_schema(raw_segments);
        let prepared = prepare_row_schema(actions, &layout, |_| Ok::<_, ()>(())).unwrap();
        for template in NodeTemplate::ALL {
            let mut node = NodeData::new(NodeId::from_raw(id(43)), template);
            node.title = "a \"real\"\nUnicode 标题".into();
            if let NodeProperty::LibraryCall(call) = &mut node.property {
                call.parameter_overrides.insert(
                    blueprint_definition::FieldId::from_raw(id(45)),
                    blueprint_definition::AuthorValue::Text("opaque \"override\"\n".repeat(4096)),
                );
            }
            let source = make_source(
                &node,
                registry.definition(template),
                &actions,
                [1.25, -2., 300., 180.],
                json_count(&node).unwrap(),
            );
            let (upper, peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||
                RowSchemaUpper::measure(&source, &prepared, &layout, |_| Ok::<_, ()>(())).unwrap());
            assert_eq!(
                peak, 0,
                "schema-only visitor emitted owning/scalar data for {template:?}"
            );
            let mut work = 0;
            let mut stage = 0;
            let measured = measure_node_row_prepared(&source, &prepared, &layout, |cost| {
                work += cost.work_units;
                stage += cost.staged_bytes;
                Ok::<_, ()>(())
            })
            .unwrap();
            let metrics = measured.metrics();
            assert!(
                work <= upper.measure_work_units,
                "template={template:?} work={work} upper={upper:?}"
            );
            assert!(
                stage <= upper.measure_staged_bytes,
                "template={template:?} stage={stage} upper={upper:?}"
            );
            assert!(
                metrics.native_bytes <= upper.native_bytes
                    && metrics.compact_bytes <= upper.compact_bytes,
                "template={template:?} metrics={metrics:?} upper={upper:?}"
            );
            assert!(
                metrics.work_units <= upper.materialize_work_units,
                "template={template:?} metrics={metrics:?} upper={upper:?}"
            );
            let prepared_row = materialize_node_row(measured, |_| Ok::<_, ()>(())).unwrap();
            let plain = materialize_node_row(
                measure_node_row(&source, &layout, |_| Ok::<_, ()>(())).unwrap(),
                |_| Ok::<_, ()>(()),
            )
            .unwrap();
            assert_eq!(
                prepared_row, plain,
                "prepared source changed row {template:?}"
            );
        }
        let mut changed = actions;
        changed.identity.generation += 1;
        let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::Float);
        let source = make_source(
            &node,
            registry.definition(node.template),
            &changed,
            [0.; 4],
            json_count(&node).unwrap(),
        );
        assert!(matches!(
            RowSchemaUpper::measure(&source, &prepared, &layout, |_| Ok::<_, ()>(())),
            Err(RowBuildError::Source("row action schema source changed"))
        ));
    }
    #[test]
    fn cached_signature_bridge_keeps_unselected_nodes_allocation_free_and_rejects_missing_selected_source()
     {
        let registry = BlueprintNodeRegistry::new();
        let actions = actions::current_source(ActionSchemaFlavor::Behavior);
        let prepared = prepare_row_schema(actions, &layout, |_| Ok::<_, ()>(())).unwrap();
        let definition = BlueprintDefinition::new(match graph() {
            GraphTarget::Definition { definition, .. } => definition,
        });
        let mut node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::LibraryCall);
        {
            let mut source = make_source(
                &node,
                registry.definition(node.template),
                &actions,
                [0.; 4],
                json_count(&node).unwrap(),
            );
            source.definition = Some(&definition);
            source.signature_lookup = Some(RowSignatureLookup {
                lookup: &definition,
                source_work: 128,
                source_temporary: 128,
            });
            let measured =
                measure_node_row_prepared(&source, &prepared, &layout, |_| Ok::<_, ()>(()))
                    .unwrap();
            assert_eq!(measured.metrics().eligibility_work_units, 0);
            assert_eq!(measured.metrics().eligibility_temporary_bytes, 0);
        }
        let NodeProperty::LibraryCall(call) = &mut node.property else {
            unreachable!()
        };
        call.import = Some(blueprint_definition::LibraryImportId::from_raw(id(46)));
        call.function_id = "actually_missing_function".into();
        let mut source = make_source(
            &node,
            registry.definition(node.template),
            &actions,
            [0.; 4],
            json_count(&node).unwrap(),
        );
        source.definition = Some(&definition);
        source.signature_lookup = Some(RowSignatureLookup {
            lookup: &definition,
            source_work: 128,
            source_temporary: 128,
        });
        assert!(matches!(
            measure_node_row_prepared(&source, &prepared, &layout, |_| Ok::<_, ()>(())),
            Err(RowBuildError::Source(
                "selected node eligibility source is missing from the matched signature cache"
            ))
        ));
    }
}

// Semantic affordance roles belong to the row definition. Structural budget
// code only sees the actual descriptors/metrics selected for these roles.
const ROW_ACTION_ROLES: [&str; 7] = [
    "blueprint.node_explain",
    "blueprint.node_move",
    "blueprint.node_clone",
    "blueprint.property_set",
    "blueprint.node_delete",
    "blueprint.library_call_rebind",
    "blueprint.library_error_mode",
];
#[derive(Clone, Copy)]
struct PreparedRowAction<'a> {
    action: actions::ActionSource<'a>,
    metrics: actions::ActionSchemaMetrics,
}
/// Owns a copy of the borrowed declaration, never a reference to a stack-local
/// current_source value. Action descriptors and numbers are prepared once per
/// immutable schema; row measurement/emit never rescan the complete catalog.
pub(crate) struct PreparedRowSchema<'a> {
    source: ActionSchemaSource<'a>,
    roles: [Option<PreparedRowAction<'a>>; ROW_ACTION_ROLES.len()],
}
impl<'a> PreparedRowSchema<'a> {
    fn action(&self, operation: &str) -> Option<PreparedRowAction<'a>> {
        ROW_ACTION_ROLES
            .iter()
            .position(|candidate| *candidate == operation)
            .and_then(|index| self.roles[index])
    }
    fn matches(&self, source: &ActionSchemaSource<'_>) -> bool {
        self.source.identity == source.identity
            && self.source.flavor == source.flavor
            && self.source.domain == source.domain
            && self.source.segments.len() == source.segments.len()
            && self
                .source
                .segments
                .iter()
                .zip(source.segments)
                .all(|(left, right)| {
                    left.len() == right.len() && std::ptr::eq(left.as_ptr(), right.as_ptr())
                })
    }
    fn check<E>(
        &self,
        source: &ActionSchemaSource<'_>,
        reserve: &mut impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<(), RowBuildError<E>> {
        reserve(SchemaPreparationCost {
            work_units: size_of::<ActionSchemaSource<'_>>() as u64,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        let bytes = add(
            add(
                self.source.identity.namespace.len() as u64,
                source.identity.namespace.len() as u64,
            )
            .map_err(RowBuildError::Source)?,
            add(self.source.domain.len() as u64, source.domain.len() as u64)
                .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
        reserve(SchemaPreparationCost {
            work_units: add(
                mul(bytes, 2).map_err(RowBuildError::Source)?,
                mul(
                    source.segments.len() as u64,
                    (4 * size_of::<&[actions::OperationSource<'_>]>()) as u64,
                )
                .map_err(RowBuildError::Source)?,
            )
            .map_err(RowBuildError::Source)?,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        if !self.matches(source) {
            return Err(RowBuildError::Source("row action schema source changed"));
        }
        Ok(())
    }
}
pub(crate) fn prepare_row_schema<'a, E>(
    source: ActionSchemaSource<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<PreparedRowSchema<'a>, RowBuildError<E>> {
    reserve(SchemaPreparationCost {
        work_units: size_of::<PreparedRowSchema<'_>>() as u64,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    let mut roles = [None; ROW_ACTION_ROLES.len()];
    for (index, operation) in ROW_ACTION_ROLES.into_iter().enumerate() {
        for segment in source.segments {
            reserve(SchemaPreparationCost {
                work_units: size_of::<&[actions::OperationSource<'_>]>() as u64,
                ..Default::default()
            })
            .map_err(RowBuildError::Reservation)?;
            for candidate in *segment {
                reserve(SchemaPreparationCost {
                    work_units: size_of::<actions::OperationSource<'_>>() as u64,
                    ..Default::default()
                })
                .map_err(RowBuildError::Reservation)?;
                reserve(SchemaPreparationCost {
                    work_units: mul(
                        add(
                            candidate.action.operation.len() as u64,
                            operation.len() as u64,
                        )
                        .map_err(RowBuildError::Source)?,
                        4,
                    )
                    .map_err(RowBuildError::Source)?,
                    ..Default::default()
                })
                .map_err(RowBuildError::Reservation)?;
            }
        }
        if let Some(action) = source.action(operation) {
            let metrics =
                actions::measure_action(&action, layout, &mut reserve).map_err(map_schema_error)?;
            roles[index] = Some(PreparedRowAction { action, metrics });
        }
    }
    Ok(PreparedRowSchema { source, roles })
}
/// Numeric constructor bound produced from the SAME property visitor as emit.
/// Large text is read by length only; opaque author JSON is bounded by the
/// already measured exact record, with no author serializer or owned row.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RowSchemaUpper {
    pub measure_work_units: u64,
    pub measure_staged_bytes: u64,
    pub native_bytes: u64,
    pub compact_bytes: u64,
    pub body_native_bytes: u64,
    pub body_compact_bytes: u64,
    pub materialize_work_units: u64,
    pub materialize_staged_bytes: u64,
}
impl RowSchemaUpper {
    pub(crate) fn measure<E>(
        source: &NodeRowSource<'_>,
        schema: &PreparedRowSchema<'_>,
        layout: &impl SchemaContainerLayout,
        mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<Self, RowBuildError<E>> {
        let mut work = Some(0u64);
        let mut stage = Some(0u64);
        let mut planned = (0, 0);
        let mut sink = |cost: SchemaPreparationCost| {
            // Every addition is bounded by the same checked source sizes used
            // by the row visitor; an overflow is never a lower-cost admission.
            work = work.and_then(|total| total.checked_add(cost.work_units));
            stage = stage.and_then(|total| total.checked_add(cost.staged_bytes));
            reserve(cost)
        };
        schema.check(source.actions, &mut sink)?;
        let measured = measure_node_row_inner(
            source,
            layout,
            &mut sink,
            Some(schema),
            true,
            Some(&mut planned),
            false,
            None,
        )?;
        let metrics = measured.metrics;
        Ok(Self {
            measure_work_units: add(
                work.ok_or(RowBuildError::Source("row construction work overflow"))?,
                planned.0,
            )
            .map_err(RowBuildError::Source)?,
            measure_staged_bytes: add(
                stage.ok_or(RowBuildError::Source("row construction stage overflow"))?,
                planned.1,
            )
            .map_err(RowBuildError::Source)?,
            native_bytes: metrics.native_bytes,
            compact_bytes: metrics.compact_bytes,
            body_native_bytes: metrics.body_native_bytes,
            body_compact_bytes: metrics.body_compact_bytes,
            materialize_work_units: metrics.work_units,
            materialize_staged_bytes: add(metrics.native_bytes, metrics.temporary_bytes)
                .map_err(RowBuildError::Source)?,
        })
    }
    pub(crate) fn measurement(self) -> SchemaPreparationCost {
        SchemaPreparationCost {
            work_units: self.measure_work_units,
            staged_bytes: self.measure_staged_bytes,
            resident_bytes: 0,
        }
    }
}
pub(crate) fn measure_node_row_prepared<'s, 'a, E>(
    source: &'s NodeRowSource<'a>,
    schema: &'s PreparedRowSchema<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<MeasuredNodeRow<'s, 'a>, RowBuildError<E>> {
    schema.check(source.actions, &mut reserve)?;
    measure_node_row_inner(
        source,
        layout,
        reserve,
        Some(schema),
        false,
        None,
        false,
        None,
    )
}

/// Actual Env/default descriptors drive the same schema walk as current rows.
/// `schema_id_seed` is used only by the borrowed default codec's ID-width work;
/// all reference slots in this walk are non-emittable schema references.
pub(crate) struct RegistryRowSchemaSource<'a, L> {
    pub registry: &'a crate::BlueprintNodeRegistry,
    pub schema: &'a PreparedRowSchema<'a>,
    pub layout: &'a L,
    pub schema_id_seed: NodeId,
}
impl<L: SchemaContainerLayout> crate::node_row_schema_plan::RecordRowSchemaSource
    for RegistryRowSchemaSource<'_, L>
{
    fn identity(&self) -> actions::SchemaSourceIdentity<'_> {
        self.schema.source.identity
    }
    fn descriptor_count(&self) -> usize {
        self.registry.definitions().len()
    }
    fn describe<E>(
        &self,
        index: usize,
        reserve: &mut impl FnMut(SchemaPreparationCost) -> Result<(), E>,
    ) -> Result<RecordRowSchemaPlan, RowBuildError<E>> {
        reserve(SchemaPreparationCost {
            work_units: size_of::<BlueprintNodeDefinition>() as u64,
            ..Default::default()
        })
        .map_err(RowBuildError::Reservation)?;
        let definition = self
            .registry
            .definitions()
            .get(index)
            .ok_or(RowBuildError::Source(
                "actual row descriptor index is absent",
            ))?;
        // The default factory is a borrowed protocol source. It creates neither
        // NodeData nor NodeProperty nor an owning pin inventory.
        let default = NodeData::default_source(self.schema_id_seed, definition.template);
        describe_default_row_schema(&default, definition, self.schema, self.layout, reserve)
    }
}
fn map_default_error<E>(error: blueprint_definition::DefaultNodeBuildError<E>) -> RowBuildError<E> {
    match error {
        blueprint_definition::DefaultNodeBuildError::Reservation(error) => {
            RowBuildError::Reservation(error)
        }
        blueprint_definition::DefaultNodeBuildError::Definition(_) => RowBuildError::Source(
            "default node schema source is invalid or exceeds its structural budget",
        ),
    }
}
/// Describes variable source leaves and all source-declared optional slots.
/// No owning default node, semantic row, JSON tree or full snapshot is produced.
pub(crate) fn describe_default_row_schema<E>(
    default: &blueprint_definition::DefaultNodeSource,
    definition: &BlueprintNodeDefinition,
    schema: &PreparedRowSchema<'_>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<RecordRowSchemaPlan, RowBuildError<E>> {
    let measured_default = blueprint_definition::measure_default_node(default, |cost| {
        reserve(SchemaPreparationCost {
            work_units: cost.work_units,
            staged_bytes: cost.staged_bytes,
            resident_bytes: cost.resident_bytes,
        })
    })
    .map_err(map_default_error)?;
    let default_metrics = measured_default.metrics();
    if default.template() != definition.template {
        return Err(RowBuildError::Source(
            "default row and actual descriptor differ",
        ));
    }
    let raw = default.id().into_raw();
    let source = NodeRowSource {
        document: raw,
        graph: GraphTarget::Definition {
            definition: DefinitionId::from_raw(raw),
            graph: GraphId::from_raw(raw),
        },
        node: NodeRecordView::from_property_source(
            default.id(),
            default.template(),
            default.title(),
            default.enabled(),
            default.property(),
            default.format_text_arguments(),
        ),
        geometry: [0.; 4],
        selected: false,
        registry: definition,
        definition: None,
        signature_lookup: None,
        actions: &schema.source,
        overrides: RowOverrides::default(),
        record_compact_upper: 0,
    };
    let mut paid_work = Some(0u64);
    let mut paid_stage = Some(0u64);
    let mut planned = (0, 0);
    let mut effects = SchemaEffects::default();
    let mut sink = |cost: SchemaPreparationCost| {
        paid_work = paid_work.and_then(|n| n.checked_add(cost.work_units));
        paid_stage = paid_stage.and_then(|n| n.checked_add(cost.staged_bytes));
        reserve(cost)
    };
    schema.check(source.actions, &mut sink)?;
    let measured = measure_node_row_inner(
        &source,
        layout,
        &mut sink,
        Some(schema),
        true,
        Some(&mut planned),
        true,
        Some(&mut effects),
    )?;
    let metrics = measured.metrics();
    let fixed_work = add(
        paid_work.ok_or(RowBuildError::Source("row schema work overflow"))?,
        planned.0,
    )
    .map_err(RowBuildError::Source)?;
    let fixed_stage = add(
        paid_stage.ok_or(RowBuildError::Source("row schema stage overflow"))?,
        planned.1,
    )
    .map_err(RowBuildError::Source)?;
    let expression = |constant, variable: RowExpression| {
        RowExpression::constant(constant)
            .checked_add(variable)
            .map_err(RowBuildError::Source)
    };
    let native = expression(metrics.native_bytes, effects.native)?;
    let compact = expression(metrics.compact_bytes, effects.compact)?;
    let body_native = expression(metrics.body_native_bytes, effects.native)?;
    let body_compact = expression(metrics.body_compact_bytes, effects.compact)?;
    let emit_variable = effects
        .native
        .checked_mul(8)
        .and_then(|n| n.checked_add(effects.compact.checked_mul(4)?))
        .and_then(|n| n.checked_add(effects.property_work))
        .map_err(RowBuildError::Source)?;
    let costs = RowPlanCosts {
        eligibility_lookups: effects.eligibility_lookups,
        measurement_work: expression(fixed_work, effects.measurement_work)?,
        measurement_stage: RowExpression::constant(fixed_stage),
        materialize_work: expression(metrics.work_units, emit_variable)?,
        materialize_stage: expression(
            add(metrics.native_bytes, metrics.temporary_bytes).map_err(RowBuildError::Source)?,
            effects.native,
        )?,
        native,
        compact,
        body_native,
        body_compact,
    };
    // Normalization uses current decoded structure, never raw byte length. The
    // actual default codec envelope covers current optional/default field and
    // struct-sequence key expansion per container; a protocol/descriptor change
    // rebuilds it. Compound data stays charged by actual strings/scalars/items.
    let frame = default_metrics.compact_bytes;
    let json = |utf8,
                strings,
                scalars,
                entries,
                items,
                containers|
     -> Result<RowExpression, &'static str> {
        RowExpression::constant(frame)
            .checked_add(RowExpression::variable(utf8, 6))?
            .checked_add(RowExpression::variable(strings, 2))?
            .checked_add(RowExpression::variable(scalars, 24))?
            .checked_add(RowExpression::variable(entries, 2))?
            .checked_add(RowExpression::variable(items, 2))?
            .checked_add(RowExpression::variable(containers, add(frame, 2)?))
    };
    let grammar = CanonicalRowGrammar {
        property_bytes: json(
            RowVariable::PropertyUtf8,
            RowVariable::PropertyStrings,
            RowVariable::PropertyScalars,
            RowVariable::PropertyEntries,
            RowVariable::PropertyItems,
            RowVariable::PropertyContainers,
        )
        .map_err(RowBuildError::Source)?,
        record_bytes: json(
            RowVariable::RecordUtf8,
            RowVariable::RecordStrings,
            RowVariable::RecordScalars,
            RowVariable::RecordEntries,
            RowVariable::RecordItems,
            RowVariable::RecordContainers,
        )
        .map_err(RowBuildError::Source)?,
        node_sequence: true,
        property_sequence: true,
    };
    RecordRowSchemaPlan::from_schema_walk(default.template(), grammar, costs)
        .map_err(RowBuildError::Source)
}
