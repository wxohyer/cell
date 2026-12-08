//! 节点行语义引用（节点、引脚、定义与局部符号）的模式定义、路径格式化与预算度量。

use super::*;

#[derive(Clone, Copy)]
pub(super) enum SymbolId {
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
pub(super) enum RefTarget {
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
    pub(super) document: CellId,
    pub(super) target: RefTarget,
}
#[derive(Clone, Copy)]
pub(super) struct ReferenceSchema {
    pub(super) kind: &'static str,
    pub(super) parts: &'static [ReferencePart],
}
#[derive(Clone, Copy)]
pub(super) enum ReferencePart {
    Text(&'static str),
    Id(&'static str),
}
pub(super) const GRAPH_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
];
pub(super) const NODE_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
    ReferencePart::Text("/nodes/"),
    ReferencePart::Id(NodeId::PREFIX),
];
pub(super) const PIN_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
    ReferencePart::Text("/nodes/"),
    ReferencePart::Id(NodeId::PREFIX),
    ReferencePart::Text("/pin/"),
    ReferencePart::Id(BlueprintPinId::PREFIX),
];
pub(super) const DEFINITION_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
];
pub(super) const LOCAL_PARTS: &[ReferencePart] = &[
    ReferencePart::Text("behavior/"),
    ReferencePart::Id(DefinitionId::PREFIX),
    ReferencePart::Text("/graphs/"),
    ReferencePart::Id(GraphId::PREFIX),
    ReferencePart::Text("/locals/"),
    ReferencePart::Id(LocalVariableId::PREFIX),
];
pub(super) fn member_schema(group: &'static str) -> ReferenceSchema {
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
pub(crate) struct RefPath(pub(super) RefTarget);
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
    pub(super) fn schema(self) -> Self {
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
pub(super) fn measure_reference<E>(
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
