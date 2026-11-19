//! Borrow the Inline Definition's validation containers before decoding its
//! author DTO. Each tree is billed at its concrete K/V width and population.
use super::*;
use serde::de::{IgnoredAny, SeqAccess};
use std::marker::PhantomData;

type Result<T> = std::result::Result<T, ProjectCommandError>;

fn mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("Definition validation allocation overflow"))
}

fn tree<K, V>(count: u64) -> Result<u64> {
    if count == 0 {
        return Ok(0);
    }
    // Rust B-tree nodes have eleven inline entries and twelve child links.
    // Every non-root node has at least five entries. Independently allocated
    // small sets still pay their own leaf, including on validation failure.
    let unit = (11 * (size_of::<K>() + size_of::<V>()) + 12 * size_of::<usize>() + 256) as u64;
    mul(1 + (count - 1) / 5, unit)
}

fn set<K>(count: u64) -> Result<u64> {
    tree::<K, ()>(count)
}

fn collected<K>(count: u64) -> Result<u64> {
    if count == 0 {
        return Ok(0);
    }
    // Iterator collection may grow a Vec, then sort it with separate scratch
    // before constructing the tree. Borrowed IDs and names keep their layout.
    sum(&[
        set::<K>(count)?,
        mul(count.max(4), 6 * size_of::<K>() as u64)?,
        128,
    ])
}

#[derive(Default)]
struct Charge {
    stage: u64,
    nodes: u64,
    pins: u64,
    locals: u64,
    ports: u64,
    library_pins: u64,
    nominal_visits: u64,
}
impl Charge {
    fn merge(&mut self, other: Self) -> Result<()> {
        self.stage = sum(&[self.stage, other.stage])?;
        self.nodes = sum(&[self.nodes, other.nodes])?;
        self.pins = sum(&[self.pins, other.pins])?;
        self.locals = sum(&[self.locals, other.locals])?;
        self.ports = sum(&[self.ports, other.ports])?;
        self.library_pins = sum(&[self.library_pins, other.library_pins])?;
        self.nominal_visits = sum(&[self.nominal_visits, other.nominal_visits])?;
        Ok(())
    }
}

trait Row {
    fn charge(&self) -> Result<Charge>;
}
impl Row for IgnoredAny {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge::default())
    }
}

struct Rows<T> {
    count: u64,
    charge: Charge,
    row: PhantomData<T>,
}
impl<T> Default for Rows<T> {
    fn default() -> Self {
        Self {
            count: 0,
            charge: Charge::default(),
            row: PhantomData,
        }
    }
}
impl<T: Row> Rows<T> {
    fn add<E: serde::de::Error>(&mut self, value: T) -> std::result::Result<(), E> {
        self.count += 1; // Every row occupies at least one byte in the bounded body.
        self.charge
            .merge(value.charge().map_err(E::custom)?)
            .map_err(E::custom)
    }
}
impl<'de, T: Row + Deserialize<'de>> Deserialize<'de> for Rows<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Read<T>(PhantomData<T>);
        impl<'de, T: Row + Deserialize<'de>> Visitor<'de> for Read<T> {
            type Value = Rows<T>;
            fn expecting(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt.write_str("a Blueprint validation list")
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut rows: A,
            ) -> std::result::Result<Rows<T>, A::Error> {
                let mut result = Rows::<T>::default();
                while let Some(row) = rows.next_element()? {
                    result.add(row)?;
                }
                Ok(result)
            }
        }
        d.deserialize_seq(Read(PhantomData))
    }
}

struct Table<T>(Rows<T>);
impl<T> Default for Table<T> {
    fn default() -> Self {
        Self(Rows::default())
    }
}
impl<'de, T: Row + Deserialize<'de>> Deserialize<'de> for Table<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Read<T>(PhantomData<T>);
        impl<'de, T: Row + Deserialize<'de>> Visitor<'de> for Read<T> {
            type Value = Table<T>;
            fn expecting(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt.write_str("a Blueprint validation table")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut rows: A,
            ) -> std::result::Result<Table<T>, A::Error> {
                let mut result = Rows::<T>::default();
                while rows.next_key::<IgnoredAny>()?.is_some() {
                    result.add(rows.next_value()?)?;
                }
                Ok(Table(result))
            }
        }
        d.deserialize_map(Read(PhantomData))
    }
}

type Count = Rows<IgnoredAny>;

// Metadata validators include SDK/type tables, text/value traversal and
// normalized type equivalence. Keep the broad former layout bound on those
// variable grammars alone. Scalar headers and graph/Pin collections never
// borrow that unrelated allocation width.
#[derive(Default)]
struct Complex(Shape);
impl<'de> Deserialize<'de> for Complex {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let mut shape = Shape::default();
        Seed {
            shape: &mut shape,
            depth: 0,
            array_item: false,
            points_array: false,
            current_members: false,
            place: CurrentPlace::Other,
        }
        .deserialize(d)?;
        Ok(Self(shape))
    }
}
impl Complex {
    fn stage(&self) -> Result<u64> {
        let shape = self.0;
        let count = sum(&[shape.items, shape.objects, shape.entries])?;
        let unit = (11 * (4 * size_of::<cell_id::CellId>() + 2 * size_of::<usize>())
            + 12 * size_of::<usize>()
            + 256) as u64;
        mul(mul(count, unit)?, 3)
    }
}

/// These counters follow the owning DTO field order for accepted struct
/// sequences and the same field names for ordinary maps. Missing/unknown
/// fields in the quote still go through the strict owning decoder.
#[derive(Default, Deserialize)]
#[serde(default)]
struct DefinitionRows {
    types: Complex,
    #[serde(rename = "id")]
    _id: IgnoredAny,
    graphs: Rows<GraphRow>,
    #[serde(rename = "main_event_graph")]
    _main_event_graph: IgnoredAny,
    variables: Rows<ValueRow>,
    events: Rows<EventRow>,
    interfaces: Rows<InterfaceRow>,
    handlers: Count,
    bindings: Count,
    imports: Complex,
    library_imports: Complex,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct GraphRow {
    locals: Rows<ValueRow>,
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "name")]
    _name: IgnoredAny,
    data: GraphRows,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct GraphRows {
    nodes: Rows<NodeRow>,
    connections: Count,
    presentation: PresentationRows,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct NodeRow {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "template")]
    _template: IgnoredAny,
    #[serde(rename = "title")]
    _title: IgnoredAny,
    #[serde(rename = "enabled")]
    _enabled: IgnoredAny,
    property: Complex,
    #[serde(rename = "format_text_arguments")]
    _format_text_arguments: IgnoredAny,
    pins: Count,
    dynamic_pins: Rows<DynamicPin>,
}
impl Row for NodeRow {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge {
            pins: self.pins.count,
            library_pins: self.dynamic_pins.charge.library_pins,
            stage: sum(&[
                collected::<&BlueprintPinId>(self.pins.count)?,
                set::<&str>(self.dynamic_pins.count)?,
                self.property.stage()?,
            ])?,
            ..Charge::default()
        })
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
struct DynamicPin(Complex);
impl Row for DynamicPin {
    fn charge(&self) -> Result<Charge> {
        // PinType's library variants always have an externally tagged
        // payload. Count their decoded keys anywhere in the dynamic Pin
        // row, also covering positional fields and invalid extra fields.
        // This borrows the JSON and needs no Pin DTO or cross-row map.
        Ok(Charge {
            library_pins: self.0.0.library_pin_type_tags,
            ..Charge::default()
        })
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PresentationRows {
    #[serde(rename = "nodes")]
    _nodes: Table<IgnoredAny>,
    comments: Table<CommentRow>,
    groups: Table<GroupRow>,
    group_pins: Table<ExposedPinRows>,
    routes: Table<IgnoredAny>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct CommentRow {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "title")]
    _title: IgnoredAny,
    #[serde(rename = "position")]
    _position: IgnoredAny,
    #[serde(rename = "size")]
    _size: IgnoredAny,
    #[serde(rename = "color")]
    _color: IgnoredAny,
    members: Count,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct GroupRow {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "title")]
    _title: IgnoredAny,
    members: Count,
    #[serde(rename = "parent")]
    _parent: IgnoredAny,
    #[serde(rename = "position")]
    _position: IgnoredAny,
    #[serde(rename = "size")]
    _size: IgnoredAny,
}
#[derive(Default, Deserialize)]
#[serde(transparent)]
struct ExposedPinRows(Count);
impl Row for CommentRow {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge {
            stage: collected::<&NodeId>(self.members.count)?,
            ..Charge::default()
        })
    }
}
impl Row for GroupRow {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge {
            stage: collected::<&NodeId>(self.members.count)?,
            ..Charge::default()
        })
    }
}
impl Row for ExposedPinRows {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge {
            stage: set::<blueprint_definition::GroupPin>(self.0.count)?,
            ..Charge::default()
        })
    }
}

impl Row for GraphRow {
    fn charge(&self) -> Result<Charge> {
        type Edge = (NodeId, BlueprintPinId, NodeId, BlueprintPinId);
        type Endpoint = (NodeId, BlueprintPinId);
        let data = &self.data;
        let nodes = data.nodes.count;
        let edges = data.connections.count;
        let pins = data.nodes.charge.pins;
        let library_pins = data.nodes.charge.library_pins;
        let presentation = &data.presentation;
        let groups = presentation.groups.0.count;
        let routes = presentation.routes.0.count;
        let identities = sum(&[presentation.comments.0.count, groups, routes])?;
        // A group can visit every other group and then encounter one missing
        // parent on rejection. Pair checks use no owning sets.
        let ancestry = mul(groups, collected::<PresentationId>(sum(&[groups, 1])?)?)?;
        Ok(Charge {
            nodes,
            pins,
            locals: self.locals.count,
            // A successful comparison with a library Pin needs a library
            // input. Each such non-Flow destination can occur only once.
            // Compatibility runs before the duplicate-destination check,
            // so also pay the first rejected pair (including scalar/nominal).
            nominal_visits: edges.min(sum(&[library_pins, u64::from(library_pins != 0)])?),
            stage: sum(&[
                data.nodes.charge.stage,
                tree::<NodeId, &NodeData>(nodes)?,
                set::<BlueprintPinId>(pins)?,
                set::<Edge>(edges)?,
                mul(2, set::<Endpoint>(edges)?)?,
                collected::<NodeId>(nodes)?,
                set::<PresentationId>(identities)?,
                set::<Edge>(routes)?,
                presentation.comments.0.charge.stage,
                presentation.groups.0.charge.stage,
                presentation.group_pins.0.charge.stage,
                ancestry,
                if groups == 0 {
                    0
                } else {
                    sum(&[mul(groups, size_of::<&CollapsedGroup>() as u64)?, 64])?
                },
                set::<&String>(self.locals.count)?,
                self.locals.charge.stage,
            ])?,
            ..Charge::default()
        })
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ValueRow {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "name")]
    _name: IgnoredAny,
    #[serde(rename = "data_type")]
    _data_type: IgnoredAny,
    default: Complex,
}
impl Row for ValueRow {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge {
            stage: self.default.stage()?,
            ..Charge::default()
        })
    }
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct EventRow {
    #[serde(rename = "host_event")]
    _host_event: IgnoredAny,
    #[serde(rename = "entry")]
    _entry: IgnoredAny,
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "name")]
    _name: IgnoredAny,
    parameters: Count,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct InterfaceRow {
    #[serde(rename = "id")]
    _id: IgnoredAny,
    #[serde(rename = "name")]
    _name: IgnoredAny,
    #[serde(rename = "kind")]
    _kind: IgnoredAny,
    #[serde(rename = "purity")]
    _purity: IgnoredAny,
    #[serde(rename = "visibility")]
    _visibility: IgnoredAny,
    inputs: Count,
    outputs: Count,
    #[serde(rename = "graph")]
    _graph: IgnoredAny,
    #[serde(rename = "variable")]
    _variable: IgnoredAny,
    #[serde(rename = "event")]
    _event: IgnoredAny,
}
impl Row for EventRow {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge {
            stage: set::<&String>(self.parameters.count)?,
            ports: self.parameters.count,
            ..Charge::default()
        })
    }
}
impl Row for InterfaceRow {
    fn charge(&self) -> Result<Charge> {
        Ok(Charge {
            stage: sum(&[
                set::<&String>(self.inputs.count)?,
                set::<&String>(self.outputs.count)?,
            ])?,
            ports: sum(&[self.inputs.count, self.outputs.count])?,
            ..Charge::default()
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Paths {
    pub stage: u64,
    pub nominal_visits: Option<u64>,
    nominal_source_text: u64,
}

impl Paths {
    pub(super) fn nominal_pair_stage(&self, types: u64, members: u64) -> Result<u64> {
        use blueprint_definition::{FieldId, NumericContract, TypeDeclaration, TypeId, VariantId};
        fn collected_map<K, V>(rows: u64) -> Result<u64> {
            // Map collection can buffer and sort an iterator before building
            // its tree. A node and the per-row sort allowance also bound many
            // independently constructed sparse maps with the same row sum.
            mul(
                rows,
                sum(&[tree::<K, V>(1)?, 6 * size_of::<(K, V)>() as u64, 128])?,
            )
        }
        let fields =
            collected_map::<FieldId, (&String, PinType, &Option<NumericContract>)>(members)?;
        let variants = collected_map::<VariantId, &String>(members)?;
        // library_type_tables_equivalent inserts the left type IDs into a
        // set and collects the borrowed right table. Each matching Struct
        // or Enum builds two member maps, even for an alias of the same
        // source. The counts cover both direct and forwarded library types.
        // Only source identity strings are cloned; SourceKey borrows all
        // other metadata, including callable definitions.
        sum(&[
            set::<TypeId>(types)?,
            collected_map::<TypeId, &TypeDeclaration>(types)?,
            mul(fields.max(variants), 2)?,
            mul(self.nominal_source_text, 4)?,
            4096,
        ])
    }
}

pub(super) fn paths(raw: &[u8]) -> Result<Paths> {
    let row: DefinitionRows = serde_json::from_slice(raw).map_err(|e| invalid(e.to_string()))?;
    let graphs = row.graphs.count;
    let graph = &row.graphs.charge;
    let ports = sum(&[row.events.charge.ports, row.interfaces.charge.ports])?;
    // The Definition-wide identity tree also sees type, field and import IDs.
    // Their source visitors retain the broader inventory reservation above.
    let opaque_ids = sum(&[
        row.types.0.items,
        row.imports.0.items,
        row.library_imports.0.items,
    ])?;
    let identities = sum(&[
        1,
        graphs,
        graph.nodes,
        graph.pins,
        graph.locals,
        row.variables.count,
        row.bindings.count,
        row.events.count,
        row.handlers.count,
        row.interfaces.count,
        ports,
        opaque_ids,
    ])?;
    let imports = row.imports.stage()?;
    let libraries = row.library_imports.stage()?;
    let stage = sum(&[
        graph.stage,
        set::<GraphId>(graphs)?,
        set::<NodeId>(graph.nodes)?,
        set::<BlueprintPinId>(graph.pins)?,
        set::<cell_id::CellId>(identities)?,
        set::<PortId>(ports)?,
        set::<BindingId>(row.bindings.count)?,
        set::<&String>(row.variables.count)?,
        set::<&String>(row.interfaces.count)?,
        row.variables.charge.stage,
        row.events.charge.stage,
        row.interfaces.charge.stage,
        row.types.stage()?,
        imports,
        libraries,
        // Compiler host-operation selection collects a set from a filtered
        // node iterator. The catalog itself is independently quoted.
        collected::<HostOperation>(graph.nodes)?,
        // Validation can allocate a diagnostic on any rejected prefix.
        4096,
    ])?;
    // The default inventory is the actual NodeData::pin source, including
    // the FormatText subset. A new library-typed static Pin can use the
    // previous all-edge reservation until its own projection is available.
    let default_signatures_are_closed = NodeTemplate::ALL.iter().all(|template| {
        template.pins().iter().all(|pin| {
            !matches!(
                pin.data_type,
                PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
            )
        })
    });
    let nominal_visits = default_signatures_are_closed.then_some(graph.nominal_visits);
    Ok(Paths {
        stage,
        nominal_visits,
        nominal_source_text: sum(&[row.imports.0.strings, row.library_imports.0.strings])?,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_allocated_bytes;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn typed_validation_paths_cover_sparse_graphs_and_a_rejected_ancestor() {
        let mut ids = SequenceIdGenerator::new(58_381_800);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let mut final_group = None;
        for _ in 0..12 {
            let mut data = GraphData::default();
            let source = NodeData::new(ids.generate(), NodeTemplate::Float);
            let target = NodeData::new(ids.generate(), NodeTemplate::Add);
            let edge = ConnectionData {
                from_node: source.id,
                from_pin: source.pins[0],
                to_node: target.id,
                to_pin: target.pins[0],
            };
            let group = ids.generate();
            let nested = ids.generate();
            data.presentation.groups.insert(
                group,
                CollapsedGroup {
                    id: group,
                    title: "Group".into(),
                    members: vec![source.id, target.id],
                    parent: None,
                    position: [0., 0.],
                    size: [120., 120.],
                },
            );
            data.presentation.groups.insert(
                nested,
                CollapsedGroup {
                    id: nested,
                    title: "Nested".into(),
                    members: vec![source.id],
                    parent: Some(group),
                    position: [0., 0.],
                    size: [60., 60.],
                },
            );
            let route = ids.generate();
            data.presentation.routes.insert(
                route,
                WireRoute {
                    id: route,
                    connection: edge.clone(),
                    points: vec![[10., 20.], [30., 40.]],
                    name: None,
                },
            );
            data.connections.push(edge);
            data.push_node(source, [0., 0.]);
            data.push_node(target, [240., 0.]);
            definition.graphs.push(GraphDefinition {
                locals: Vec::new(),
                id: ids.generate(),
                name: "Graph".into(),
                data,
            });
            final_group = Some(nested);
        }
        for fail in [false, true] {
            if fail {
                definition
                    .graphs
                    .last_mut()
                    .unwrap()
                    .data
                    .presentation
                    .groups
                    .get_mut(&final_group.unwrap())
                    .unwrap()
                    .parent = Some(ids.generate());
            }
            let shape = paths(&serde_json::to_vec(&definition).unwrap()).unwrap();
            let (result, _, cumulative) =
                measured_allocated_bytes(|| definition.validate(Default::default()));
            assert_eq!(result.is_err(), fail);
            assert!(
                cumulative > 0 && cumulative as u64 <= shape.stage,
                "failed={fail}, measured={cumulative}, quote={shape:?}"
            );
        }
    }

    #[test]
    fn positional_graph_and_node_use_same_validation_containers() {
        let mut ids = SequenceIdGenerator::new(58_384_000);
        let graph: GraphId = ids.generate();
        let id: DefinitionId = ids.generate();
        let node = NodeData::new(ids.generate(), NodeTemplate::Float);
        let positional = serde_json::json!([
            [],
            id,
            [[
                [],
                graph,
                "Graph",
                [
                    [[
                        node.id,
                        node.template,
                        node.title,
                        node.enabled,
                        node.property,
                        node.format_text_arguments,
                        node.pins,
                        node.dynamic_pins
                    ]],
                    [],
                    [{}, {}, {}, {}, {}]
                ]
            ]],
            null,
            [],
            [],
            [],
            [],
            [],
            [],
            []
        ]);
        let bytes = serde_json::to_vec(&positional).unwrap();
        let decoded: BlueprintDefinition = serde_json::from_slice(&bytes).unwrap();
        decoded.validate(Default::default()).unwrap();
        assert_eq!(paths(&bytes).unwrap().nominal_visits, Some(0));
        assert_eq!(
            paths(&bytes).unwrap(),
            paths(&serde_json::to_vec(&decoded).unwrap()).unwrap(),
        );
    }

    #[test]
    fn nominal_edges_pay_pin_inventory_and_one_rejected_pair() {
        use blueprint_definition::{PinDirection, PinType};
        use serde_json::json;

        let mut ids = SequenceIdGenerator::new(58_385_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let mut source = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
        let mut target = NodeData::new(ids.generate(), NodeTemplate::Return);
        source.pins = vec![ids.generate()];
        target.pins = vec![ids.generate()];
        source.dynamic_pins.push(PinDefinition::new(
            "library-source",
            "Output",
            PinType::LibraryType {
                import: ids.generate(),
                type_id: ids.generate(),
            },
            PinDirection::Output,
        ));
        target.dynamic_pins.push(PinDefinition::new(
            "library-target",
            "Input",
            PinType::ImportedLibraryType {
                import: ids.generate(),
                library: ids.generate(),
                type_id: ids.generate(),
            },
            PinDirection::Input,
        ));
        let edge = ConnectionData {
            from_node: source.id,
            from_pin: source.pins[0],
            to_node: target.id,
            to_pin: target.pins[0],
        };
        let mut data = GraphData::default();
        data.push_node(source, [0., 0.]);
        data.push_node(target, [240., 0.]);
        // Repeated destinations and a missing source cannot reach more than
        // one failing comparison after a prefix of unique destinations.
        data.connections = vec![edge; 48];
        definition.graphs.push(GraphDefinition {
            locals: Vec::new(),
            id: ids.generate(),
            name: "Nominal graph".into(),
            data,
        });

        let mut rows = serde_json::to_value(&definition).unwrap();
        let mapped = paths(&serde_json::to_vec(&rows).unwrap()).unwrap();
        assert_eq!(mapped.nominal_visits, Some(3));
        for (row, node) in rows["graphs"][0]["data"]["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(&definition.graphs[0].data.nodes)
        {
            let pin = &node.dynamic_pins[0];
            *row = json!([
                node.id,
                node.template,
                node.title,
                node.enabled,
                node.property,
                node.format_text_arguments,
                node.pins,
                [[pin.id, pin.label, pin.data_type, pin.direction, pin.port]],
            ]);
        }
        let positional = serde_json::to_vec(&rows).unwrap();
        assert_eq!(
            serde_json::from_slice::<BlueprintDefinition>(&positional).unwrap(),
            definition
        );
        assert_eq!(paths(&positional).unwrap(), mapped);
        let (result, _, allocated) =
            measured_allocated_bytes(|| definition.validate(Default::default()));
        assert!(result.is_err());
        assert!(allocated as u64 <= mapped.stage + 3 * mapped.nominal_pair_stage(0, 0).unwrap());
    }

    #[test]
    fn nominal_width_covers_independent_sparse_and_split_member_maps() {
        use blueprint_definition::{
            EnumVariantDeclaration, StructFieldDeclaration, TypeDeclaration, TypeDeclarationKind,
            library_type_tables_equivalent,
        };

        let mut ids = SequenceIdGenerator::new(58_386_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        for row in 1..24 {
            let body = if row % 2 == 0 {
                TypeDeclarationKind::Struct {
                    fields: (0..row)
                        .map(|index| StructFieldDeclaration {
                            id: ids.generate(),
                            name: index.to_string(),
                            data_type: PinType::Number,
                            numeric: None,
                        })
                        .collect(),
                }
            } else {
                TypeDeclarationKind::Enum {
                    variants: (0..row)
                        .map(|index| EnumVariantDeclaration {
                            id: ids.generate(),
                            name: index.to_string(),
                        })
                        .collect(),
                }
            };
            definition.types.push(TypeDeclaration {
                id: ids.generate(),
                name: row.to_string(),
                body,
            });
        }
        let raw = serde_json::to_vec(&definition).unwrap();
        let (types, members) =
            signature_cache_budget::raw_definition_counts_after_scan_reservation(&raw)
                .unwrap()
                .type_members()
                .unwrap();
        assert_eq!((types, members), (23, 276));
        let upper = paths(&raw)
            .unwrap()
            .nominal_pair_stage(types, members)
            .unwrap();
        let mut alias = definition.types.clone();
        alias.reverse();
        let (equivalent, _, allocated) =
            measured_allocated_bytes(|| library_type_tables_equivalent(&definition.types, &alias));
        assert!(equivalent);
        assert!(allocated > 0 && allocated as u64 <= upper);
    }
}
