//! Full, read-only projection costs from the actual prepared schema and
//! immutable Definition. Windowed graph access and edits use their own paths.
use super::*;
use crate::action_schema_source::{ActionSchemaFlavor, SchemaBuildError};
use cell_project::{
    ProjectDomainPreparationBudget as Budget, ProjectDomainTypedActionUpperBound as Upper,
};
type Shape = BlueprintDefinitionWitnessShape;

const FAMILIES: [&str; 13] = [
    "owner.empty",
    "owner.present",
    "blueprint.definition",
    "blueprint.graph",
    "blueprint.variable",
    "blueprint.event",
    "blueprint.interface",
    "blueprint.binding",
    "blueprint.handler",
    "blueprint.import",
    "blueprint.library_import",
    "blueprint.local",
    "blueprint.type",
];
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b)
        .ok_or_else(|| invalid("Definition query addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("Definition query product overflow"))
}
#[derive(Clone, Copy, Default)]
struct Cost {
    stage: u64,
    work: u64,
    native: u64,
    shape: Shape,
}
impl Cost {
    fn append(&mut self, n: u64, item: Self) -> Result<(), ProjectCommandError> {
        self.stage = add(self.stage, mul(n, item.stage)?)?;
        self.work = add(self.work, mul(n, item.work)?)?;
        self.native = add(self.native, mul(n, item.native)?)?;
        self.shape = self.shape.checked_add(item.shape.scaled(n)?)?;
        Ok(())
    }
}
pub(super) struct QueryActions {
    families: [Cost; FAMILIES.len()],
}
impl QueryActions {
    pub(super) fn prepare(budget: &mut dyn Budget) -> Result<Self, ProjectCommandError> {
        let mut result = Self {
            families: [Cost::default(); FAMILIES.len()],
        };
        let own = std::mem::size_of::<Self>() as u64 + 128;
        budget.reserve(own, own, own)?;
        for flavor in [
            ActionSchemaFlavor::Behavior,
            ActionSchemaFlavor::Attachment,
            ActionSchemaFlavor::Types,
            ActionSchemaFlavor::Local,
        ] {
            let schema = crate::schema_environment::require(flavor)?;
            let source = crate::action_schema_source::current_source(flavor);
            for op in &schema.operations {
                let code = op.action.operation.as_str();
                let matches = |kind: &str| match kind {
                    "owner.empty" | "owner.present" => {
                        (flavor == ActionSchemaFlavor::Behavior
                            && crate::behavior::query_owner_actions(kind == "owner.present")
                                .contains(&code))
                            || (flavor == ActionSchemaFlavor::Attachment
                                && code == "behavior.source_set")
                    }
                    _ => {
                        flavor != ActionSchemaFlavor::Attachment
                            && op.target_kinds.iter().any(|k| k.as_str() == kind)
                    }
                };
                if !FAMILIES.iter().any(|k| matches(k)) {
                    continue;
                }
                let action = source
                    .action(code)
                    .ok_or_else(|| invalid("query descriptor source absent"))?;
                let m = crate::action_schema_source::measure_action(
                    &action,
                    &crate::schema_environment::layout,
                    |c| budget.reserve(c.work_units, c.staged_bytes, 0),
                )
                .map_err(|e| match e {
                    SchemaBuildError::Reservation(e) => e,
                    SchemaBuildError::Source(s) => invalid(s),
                })?;
                let construction = m.materialize_upper().map_err(invalid)?;
                budget.reserve(construction.work_units, construction.staged_bytes, 0)?;
                let shape = Shape::from_value(&op.action)?;
                let cost = Cost {
                    native: m.native_bytes,
                    work: construction.work_units,
                    stage: construction.staged_bytes,
                    shape,
                };
                for (i, kind) in FAMILIES.iter().enumerate() {
                    if matches(kind) {
                        result.families[i].append(1, cost)?;
                    }
                }
            }
        }
        Ok(result)
    }
    pub(super) fn owner(&self, present: bool) -> (Upper, Shape) {
        let c = self.families[usize::from(present)];
        (
            Upper {
                work_units: c.work,
                staged_bytes: c.stage,
                resident_bytes: c.native,
            },
            c.shape,
        )
    }
    fn class(&self, kind: &str) -> Cost {
        FAMILIES
            .iter()
            .position(|k| *k == kind)
            .map_or_else(Default::default, |i| self.families[i])
    }
}

pub struct BlueprintDefinitionQueryCost {
    pub build: Upper,
    pub rows: u64,
    pub semantic_native: u64,
    pub semantic_compact: u64,
    pub author_native: u64,
}

impl BlueprintWorkingDefinition {
    /// Build of the complete normalized Blueprint portion of the broad query.
    /// Includes one explicit materialization of the current Definition, an
    /// inline author clone, visual graph conversion, all ordinary graph and
    /// declaration rows, connected Pin rows, and their canonical record fields.
    /// The enclosing host budgets its Slot, full validation passes, host list,
    /// owner actions, public export enrichment and response serialization.
    pub fn full_query_definition_upper(
        &self,
        budget: &mut dyn Budget,
    ) -> Result<BlueprintDefinitionQueryCost, ProjectCommandError> {
        use crate::BlueprintDefinitionRecordKey as K;
        use std::mem::size_of;
        let w = &self.state;
        let h = w
            .headers
            .as_ref()
            .ok_or_else(|| invalid("unindexed full Definition query"))?;
        let env = w
            .base
            .environment
            .as_ref()
            .ok_or_else(|| invalid("missing Definition query sources"))?;
        let actions = env.query_actions()?;
        let stats = w
            .witness_shapes
            .as_ref()
            .ok_or_else(|| invalid("missing current Definition row measurements"))?;
        let nodes = w.indexes().live_count() as u64;
        let pins = w.indexes().live_pin_count() as u64;
        let edges = w.wires.as_ref().expect("indexed graph edges").edge_count() as u64;
        let addresses = add(stats.len() as u64, 1)?;
        let height = u64::from(u64::BITS - addresses.leading_zeros()) * 2 + 2;
        // The live row set is traversed once. Each lookup follows a checked
        // AVL tree for the typed payload/measurement attached to that key.
        budget.reserve(
            mul(
                mul(addresses, add(height, 1)?)?,
                (2 * size_of::<K>() + 4 * size_of::<usize>()) as u64,
            )?,
            0,
            0,
        )?;
        let mut rows = 2u64; // behavior.owner and Definition
        let mut node_native = 0;
        let mut node_compact = 0;
        let mut node_work = 0;
        let mut node_temp = 0;
        let mut author = h.query_static_native;
        let mut value_uses = Shape::default();
        let mut owned_actions = actions.class("blueprint.definition");
        let mut plain = 2u64;
        let mut role = |kind: &str, n: u64| -> Result<(), ProjectCommandError> {
            rows = add(rows, n)?;
            plain = add(plain, n)?;
            owned_actions.append(n, actions.class(kind))
        };
        stats.try_visit(|k, raw| -> Result<(), ProjectCommandError> {
            match *k {
                K::Node(g, id) => {
                    let record = w
                        .indexes()
                        .record_metrics((g, id))
                        .ok_or_else(|| invalid("current semantic node metric absent"))?;
                    author = add(author, record.native as u64)?;
                    node_native = add(
                        node_native,
                        add(
                            record.projection.body_native as u64,
                            record.projection.geometry_native as u64,
                        )?,
                    )?;
                    // Two position and two size floats plus their fixed keys.
                    node_compact = add(
                        node_compact,
                        add(record.projection.body_compact as u64, 4 * (32 + 32))?,
                    )?;
                    node_work = add(
                        node_work,
                        add(
                            record.projection.row_work as u64,
                            record.projection.eligibility_work as u64,
                        )?,
                    )?;
                    node_temp = add(
                        node_temp,
                        add(
                            record.projection.row_temporary as u64,
                            record.projection.eligibility_temporary as u64,
                        )?,
                    )?;
                }
                K::Graph(g) => {
                    role("blueprint.graph", 1)?;
                    author = add(
                        author,
                        add(
                            size_of::<GraphDefinition>() as u64,
                            h.metadata
                                .metric(&definition_declarations::DeclKey::Graph(g))
                                .map_or(raw.compact_bytes, |m| m.0),
                        )?,
                    )?;
                }
                K::Local(g, id) => {
                    role("blueprint.local", 1)?;
                    author = add(
                        author,
                        h.metadata
                            .metric(&definition_declarations::DeclKey::Local(g, id))
                            .ok_or_else(|| invalid("local source absent"))?
                            .0,
                    )?;
                }
                K::Variable(id) => {
                    role("blueprint.variable", 1)?;
                    author = add(
                        author,
                        h.metadata
                            .metric(&definition_declarations::DeclKey::Variable(id))
                            .ok_or_else(|| invalid("variable source absent"))?
                            .0,
                    )?;
                    value_uses = value_uses.checked_add(*raw)?;
                }
                K::Interface(id) => {
                    role("blueprint.interface", 1)?;
                    author = add(
                        author,
                        h.metadata
                            .metric(&definition_declarations::DeclKey::Interface(id))
                            .ok_or_else(|| invalid("interface source absent"))?
                            .0,
                    )?;
                }
                K::Event(id) => {
                    role("blueprint.event", 1)?;
                    author = add(
                        author,
                        h.metadata
                            .metric(&definition_declarations::DeclKey::Event(id))
                            .ok_or_else(|| invalid("event source absent"))?
                            .0,
                    )?;
                }
                K::Binding(id) => {
                    role("blueprint.binding", 1)?;
                    author = add(
                        author,
                        h.metadata
                            .metric(&definition_declarations::DeclKey::Binding(id))
                            .ok_or_else(|| invalid("binding source absent"))?
                            .0,
                    )?;
                }
                K::Handler(id) => {
                    role("blueprint.handler", 1)?;
                    author = add(
                        author,
                        h.metadata
                            .metric(&definition_declarations::DeclKey::Handler(id))
                            .ok_or_else(|| invalid("handler source absent"))?
                            .0,
                    )?;
                }
                K::LibraryImport(id) => {
                    role("blueprint.library_import", 1)?;
                    author = add(
                        author,
                        h.metadata
                            .metric(&definition_declarations::DeclKey::LibraryImport(id))
                            .ok_or_else(|| invalid("library source absent"))?
                            .0,
                    )?;
                }
                K::Wire(..) => author = add(author, size_of::<ConnectionData>() as u64)?,
                K::Presentation(..) => {
                    author = add(author, node_budget::map::<NodeId, NodePresentation>(1)?)?
                }
                K::Comment(g, id) => {
                    author = add(
                        author,
                        node_budget::sum(&[
                            node_budget::map::<PresentationId, CommentBox>(1)?,
                            w.current_members
                                .comment_metrics(g, id)
                                .ok_or_else(|| invalid("comment source absent"))?
                                .native,
                        ])?,
                    )?
                }
                K::Group(g, id) => {
                    author = add(
                        author,
                        node_budget::sum(&[
                            node_budget::map::<PresentationId, CollapsedGroup>(1)?,
                            w.current_members
                                .group_metrics(g, id)
                                .ok_or_else(|| invalid("group source absent"))?
                                .native,
                        ])?,
                    )?
                }
                K::GroupPins(g, id) => {
                    author = add(
                        author,
                        node_budget::sum(&[
                            node_budget::map::<PresentationId, Vec<blueprint_definition::GroupPin>>(
                                1,
                            )?,
                            w.current_members
                                .group_pin_metrics(g, id)
                                .ok_or_else(|| invalid("group pins absent"))?
                                .native,
                        ])?,
                    )?
                }
                K::Route(..) => {} // all routes are summed per graph below
                K::MainEventGraph => {}
            }
            Ok(())
        })?;
        let base = w.base.document.definition();
        role("blueprint.type", base.types.len() as u64)?;
        role("blueprint.import", base.imports.len() as u64)?;
        let decl_ports = h.identities.port_count() as u64;
        role("blueprint.interface_port", decl_ports)?;
        author = add(author, w.query_route_native()?)?;
        rows = add(rows, add(nodes, pins)?)?;
        let mut pin_native = 0;
        let mut pin_compact = 0;
        let mut pin_work = 0;
        let mut pin_temp = 0;
        if pins != 0 {
            let (node_ref, pin_ref, doc_width) = node_budget::symbolic_pin_reference_metrics(w)?;
            let (ids, labels, _) = w.indexes().pin_text_totals();
            // PortSnapshot emits one connected relation per outgoing connection.
            // Taking each actual port as output also covers optional connect
            // affordances; count live edges only once.
            let p = crate::schema_environment::raw_pin_schema()
                .signature_connections_upper(
                    pins,
                    0,
                    pins,
                    ids,
                    add(labels, ids)?,
                    node_ref,
                    pin_ref,
                    doc_width,
                    edges,
                )
                .map_err(invalid)?;
            pin_native = p.native_bytes;
            pin_compact = p.compact_bytes;
            pin_work = p.work_units;
            pin_temp = p.temporary_bytes;
        }
        let raw = w.encoded_upper_bound as u64;
        // Rows outside the measured Node/Pin schemas have <=11 properties,
        // including the graph/port metadata fields. Each declaration ref can
        // contain the document + graph + node + port identities, along with
        // a repeated contained-by and source/target references in properties.
        let max_path = 4 * (64 + 1) + 64; // canonical typed IDs and fixed path segments
        let reference = (size_of::<SemanticRef>()
            + size_of::<cell_semantics::SemanticName>()
            + 2 * (max_path + 128)
            + 96) as u64;
        let map_leaf =
            (11 * size_of::<(
                cell_semantics::SemanticName,
                cell_semantics::SemanticProperty,
            )>() + 12 * size_of::<usize>()
                + 256) as u64;
        let plain_shell = mul(
            plain,
            node_budget::sum(&[
                size_of::<cell_semantics::SemanticNode>() as u64,
                mul(reference, 7)?,
                size_of::<cell_semantics::SemanticRelation>() as u64,
                map_leaf,
                11 * (128 + 32),
            ])?,
        )?;
        // Each graph data or declaration is encoded into a Text property once.
        // Other labels, name/type tables, graph node order and import order are
        // kept separately; compound variable values create a typed semantic
        // object/list at each actual source value.
        let variable_native = node_budget::sequence_shape_native(value_uses)?;
        let semantic_native = node_budget::sum(&[
            node_native,
            pin_native,
            plain_shell,
            owned_actions.native,
            mul(raw, 4)?,
            mul(
                nodes + h.library_imports.len() as u64,
                (size_of::<SemanticValue>() + 96) as u64,
            )?,
            mul(variable_native, 4)?,
        ])?;
        // Nested author JSON is escaped when placed inside the final semantic
        // string. The structural caps are for the stated row grammar, not an
        // allowance for arbitrary widget or Blueprint application names.
        let compact = node_budget::sum(&[
            node_compact,
            pin_compact,
            owned_actions.shape.compact_bytes,
            mul(
                plain,
                add(mul(max_path as u64 + 160, 7)?, 11 * (128 + 144))?,
            )?,
            mul(raw, 8)?,
            mul(nodes + decl_ports, 96)?,
            mul(variable_native, 2)?,
        ])?;
        let sort_slots = mul(
            rows,
            (size_of::<cell_semantics::SemanticNode>() + 64) as u64,
        )?;
        let stage = node_budget::sum(&[
            mul(author, 3)?,
            semantic_native,
            owned_actions.stage,
            node_temp,
            pin_temp,
            mul(raw, 4)?,
            mul(sort_slots, 6)?,
        ])?;
        let levels = u64::from(u64::BITS - rows.max(1).leading_zeros()) + 1;
        // Editor port presentation examines actual graph connections while
        // resolving both endpoints. Unrelated resource/host rows aren't read.
        let relation_work = mul(mul(pins, edges)?, 128)?;
        let work = node_budget::sum(&[
            stage,
            node_work,
            pin_work,
            owned_actions.work,
            relation_work,
            mul(mul(rows, levels)?, max_path as u64)?,
            mul(compact, 2)?,
        ])?;
        Ok(BlueprintDefinitionQueryCost {
            build: Upper {
                work_units: work,
                staged_bytes: stage,
                resident_bytes: semantic_native,
            },
            rows,
            semantic_native,
            semantic_compact: compact,
            author_native: author,
        })
    }
}
impl Working {
    fn query_route_native(&self) -> Result<u64, ProjectCommandError> {
        let mut sum = 0;
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("current query wires absent"))?;
        self.headers
            .as_ref()
            .ok_or_else(|| invalid("current query headers absent"))?
            .graphs
            .iter()
            .try_for_each(|(g, _)| {
                let w = wires.graph(*g);
                sum = add(
                    sum,
                    add(
                        node_budget::map::<PresentationId, WireRoute>(w.routes.len())?,
                        w.route_native_bytes,
                    )?,
                )?;
                Ok::<_, ProjectCommandError>(())
            })?;
        Ok(sum)
    }
}
