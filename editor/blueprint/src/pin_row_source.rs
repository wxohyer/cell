//! Borrowed Pin rows. The same source supplies numeric construction bounds,
//! exact JSON measurement and the owning projection. Typed paths are shared
//! with NodeRowSource; no Pin URI or business-node storage profile lives here.
use crate::action_schema_source::{
    self as actions, ActionSchemaMetrics, ActionSchemaSource, ActionSource, SchemaBuildError,
    SchemaContainerLayout, SchemaPreparationCost,
};
use crate::node_row_source::{
    RefSource, ReferenceProjection, RowBuildError, measure_node_reference, measure_pin_reference,
};
use crate::{
    BlueprintEditor, BlueprintPinId, GraphTarget, NodeId, PinDefinition, PinDirection, PinType,
};
use cell_id::CellId;
use cell_semantics::{
    SemanticActionDescriptor, SemanticName, SemanticNode, SemanticOrigin, SemanticProperty,
    SemanticRef, SemanticRelation, SemanticState, SemanticValue,
};
use serde::{
    Serialize, Serializer,
    ser::{SerializeMap, SerializeSeq, SerializeStruct},
};
use std::{collections::BTreeMap, fmt, io::Write, mem::size_of};

/// Canonical PinDefinition map shell, taken from that type's actual Serialize
/// implementation. The two author text fields are the only variable slots here;
/// nominal type identities and optional typed PortId use their real serializers.
pub(crate) fn raw_action_schema() -> ActionSchemaSource<'static> {
    static OPERATIONS: std::sync::OnceLock<[actions::OperationSource<'static>; 2]> =
        std::sync::OnceLock::new();
    static SEGMENTS: std::sync::OnceLock<[&'static [actions::OperationSource<'static>]; 1]> =
        std::sync::OnceLock::new();
    let operations = OPERATIONS.get_or_init(|| {
        ["blueprint.pin_connect", "blueprint.pin_disconnect"].map(|operation| {
            actions::OperationSource {
                target_kinds: &[],
                action: actions::raw_action_source(operation).expect("declared Pin action"),
            }
        })
    });
    let segments = SEGMENTS.get_or_init(|| [operations.as_slice()]);
    ActionSchemaSource {
        flavor: actions::ActionSchemaFlavor::Custom,
        identity: actions::SchemaSourceIdentity {
            namespace: "cell.blueprint.actions.raw-pin-row",
            generation: 1,
            schema: 1,
            rules: 1,
        },
        domain: "cell.blueprint",
        segments,
    }
}
pub(crate) struct PinDefinitionSchema {
    fixed_compact_bytes: u64,
    fixed_author_native: u64,
    fixed_json_native: u64,
    fixed_pretty_extra: u64,
    fixed_pretty_lines: u64,
    raw_shape: crate::node_row_schema_plan::RawJsonShape,
}
impl PinDefinitionSchema {
    pub(crate) fn raw_shape_upper(
        &self,
        count: u64,
        ids: u64,
        labels: u64,
    ) -> Result<crate::node_row_schema_plan::RawJsonShape, &'static str> {
        let mut shape = self.raw_shape;
        macro_rules! scale {($($f:ident),*)=>{$(shape.$f=mul(shape.$f,count)?;)*};}
        scale!(
            decoded_string_bytes,
            strings,
            scalars,
            values,
            entries,
            items,
            containers
        );
        shape.decoded_string_bytes = sum(&[shape.decoded_string_bytes, ids, labels])?;
        Ok(shape)
    }
    pub(crate) fn author_upper(
        &self,
        count: u64,
        ids: u64,
        labels: u64,
    ) -> Result<u64, &'static str> {
        add(
            mul(count, self.fixed_author_native)?,
            mul(add(ids, labels)?, 2)?,
        )
    }
    pub(crate) fn json_upper(
        &self,
        count: u64,
        ids: u64,
        labels: u64,
    ) -> Result<u64, &'static str> {
        add(
            mul(count, self.fixed_json_native)?,
            mul(add(ids, labels)?, 2)?,
        )
    }
    pub(crate) fn pretty_extra(&self, count: u64, outer_indent: u64) -> Result<u64, &'static str> {
        mul(
            count,
            add(
                self.fixed_pretty_extra,
                mul(self.fixed_pretty_lines, outer_indent)?,
            )?,
        )
    }
    pub(crate) fn upper(
        &self,
        count: u64,
        total_id_bytes: u64,
        total_label_bytes: u64,
    ) -> Result<u64, &'static str> {
        add(
            mul(count, self.fixed_compact_bytes)?,
            mul(add(total_id_bytes, total_label_bytes)?, 6)?,
        )
    }
}
pub(crate) fn prepare_pin_definition_schema<E>(
    data_type: PinType,
    direction: PinDirection,
    port: Option<blueprint_definition::PortId>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<PinDefinitionSchema, RowBuildError<E>> {
    // All formatting fields are closed typed IDs/enums; no authored String or
    // JSON tree is inspected/allocated before this bounded metadata reservation.
    reserve(SchemaPreparationCost {
        work_units: ((size_of::<PinDefinition>() + size_of::<PinType>()) * 32) as u64,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    let source = PinDefinition {
        id: std::borrow::Cow::Borrowed(""),
        label: std::borrow::Cow::Borrowed(""),
        data_type,
        direction,
        port,
    };
    let fixed_compact_bytes = count_json(&source).map_err(RowBuildError::Source)?;
    reserve(SchemaPreparationCost {
        work_units: mul(fixed_compact_bytes, 12).map_err(RowBuildError::Source)?,
        staged_bytes: add(
            mul(fixed_compact_bytes, 2).map_err(RowBuildError::Source)?,
            32,
        )
        .map_err(RowBuildError::Source)?,
        resident_bytes: 0,
    })
    .map_err(RowBuildError::Reservation)?;
    let (fixed_author_native, fixed_json_native) =
        crate::program_adapter::incremental::node_budget::schema_allocation_shapes(&source)
            .map_err(|_| RowBuildError::Source("Pin schema native measurement failed"))?;
    struct Pretty {
        bytes: u64,
        lines: u64,
    }
    impl Write for Pretty {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.bytes = self
                .bytes
                .checked_add(b.len() as u64)
                .ok_or_else(|| std::io::Error::other("Pin pretty width overflow"))?;
            self.lines = self
                .lines
                .checked_add(b.iter().filter(|v| **v == b'\n').count() as u64)
                .ok_or_else(|| std::io::Error::other("Pin pretty lines overflow"))?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut pretty = Pretty { bytes: 0, lines: 0 };
    serde_json::to_writer_pretty(&mut pretty, &source)
        .map_err(|_| RowBuildError::Source("Pin pretty schema measurement failed"))?;
    Ok(PinDefinitionSchema {
        fixed_compact_bytes,
        fixed_author_native,
        fixed_json_native,
        fixed_pretty_extra: pretty
            .bytes
            .checked_sub(fixed_compact_bytes)
            .ok_or(RowBuildError::Source("Pin pretty width underflow"))?,
        fixed_pretty_lines: pretty.lines,
        raw_shape: crate::program_adapter::incremental::node_budget::schema_raw_shape(&source)
            .map_err(|_| RowBuildError::Source("Pin schema raw shape measurement failed"))?,
    })
}

/// Closed PinType codec alternatives, shared by the two range constructors.
/// The marker is only input to typed-ID serialization for numeric codec width;
/// no ID is returned, allocated into an author document, or treated as a source.
fn pin_type_codec_sources() -> [PinType; 18] {
    let raw = CellId::from_bytes([1; 16]).expect("non-nil codec-width marker");
    let ty = blueprint_definition::TypeId::from_raw(raw);
    let import = blueprint_definition::ImportId::from_raw(raw);
    let library = blueprint_definition::LibraryImportId::from_raw(raw);
    [
        PinType::Flow,
        PinType::Boolean,
        PinType::Integer,
        PinType::Number,
        PinType::String,
        PinType::Text,
        PinType::Color,
        PinType::Name,
        PinType::Vector,
        PinType::Object,
        PinType::Handle,
        PinType::Resource,
        PinType::Bytes,
        PinType::Any,
        PinType::NamedType(ty),
        PinType::ImportedType {
            import,
            type_id: ty,
        },
        PinType::LibraryType {
            import: library,
            type_id: ty,
        },
        PinType::ImportedLibraryType {
            import,
            library,
            type_id: ty,
        },
    ]
}

/// Maximum canonical field shell of every current PinType/direction/PortId
/// alternative. Real serializers decide enum fields and optional-port omission;
/// no chosen "longest" business sample or raw input length stands in for them.
pub(crate) fn prepare_all_pin_definition_schema<E>(
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<PinDefinitionSchema, RowBuildError<E>> {
    let port = blueprint_definition::PortId::from_raw(
        CellId::from_bytes([1; 16]).expect("non-nil codec-width marker"),
    );
    let mut fixed_compact_bytes = 0;
    let mut fixed_author_native = 0;
    let mut fixed_json_native = 0;
    let mut fixed_pretty_extra = 0;
    let mut fixed_pretty_lines = 0;
    let mut raw_shape = crate::node_row_schema_plan::RawJsonShape::default();
    for ty in pin_type_codec_sources() {
        for direction in [PinDirection::Input, PinDirection::Output] {
            for port in [None, Some(port)] {
                let schema = prepare_pin_definition_schema(ty, direction, port, &mut reserve)?;
                fixed_compact_bytes = fixed_compact_bytes.max(schema.fixed_compact_bytes);
                fixed_author_native = fixed_author_native.max(schema.fixed_author_native);
                fixed_json_native = fixed_json_native.max(schema.fixed_json_native);
                fixed_pretty_extra = fixed_pretty_extra.max(schema.fixed_pretty_extra);
                fixed_pretty_lines = fixed_pretty_lines.max(schema.fixed_pretty_lines);
                macro_rules! maximum {($($f:ident),*)=>{$(raw_shape.$f=raw_shape.$f.max(schema.raw_shape.$f);)*};}
                maximum!(
                    decoded_string_bytes,
                    strings,
                    scalars,
                    values,
                    entries,
                    items,
                    containers
                );
            }
        }
    }
    Ok(PinDefinitionSchema {
        fixed_compact_bytes,
        fixed_author_native,
        fixed_json_native,
        fixed_pretty_extra,
        fixed_pretty_lines,
        raw_shape,
    })
}

fn add(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_add(b).ok_or("Pin row addition overflow")
}
fn mul(a: u64, b: u64) -> Result<u64, &'static str> {
    a.checked_mul(b).ok_or("Pin row multiplication overflow")
}
fn sum(values: &[u64]) -> Result<u64, &'static str> {
    values.iter().try_fold(0, |n, v| add(n, *v))
}
fn name(value: &str) -> Result<SemanticName, &'static str> {
    SemanticName::new(value).map_err(|_| "invalid Pin semantic name")
}
fn schema_error<E>(e: SchemaBuildError<E>) -> RowBuildError<E> {
    match e {
        SchemaBuildError::Reservation(e) => RowBuildError::Reservation(e),
        SchemaBuildError::Source(e) => RowBuildError::Source(e),
    }
}
fn count_json(value: &impl Serialize) -> Result<u64, &'static str> {
    struct Count(u64);
    impl Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_add(b.len() as u64)
                .ok_or_else(|| std::io::Error::other("Pin JSON counter overflow"))?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value).map_err(|_| "Pin JSON counting failed")?;
    Ok(count.0)
}

/// Descriptor for the actual PinType variant, including nominal variants.
/// Selectors/declarations must supply their own types; no caller substitutes a
/// Number sample or a purported globally longest label for this source.
#[derive(Clone, Copy)]
pub(crate) struct PinTypeSchema {
    kind: &'static str,
    label: &'static str,
}
impl PinTypeSchema {
    pub(crate) fn for_type(ty: PinType) -> Self {
        let kind = match ty {
            PinType::Flow => "blueprint.pin.flow",
            PinType::Boolean => "blueprint.pin.boolean",
            PinType::Integer => "blueprint.pin.integer",
            PinType::Number => "blueprint.pin.number",
            PinType::String => "blueprint.pin.string",
            PinType::Text => "blueprint.pin.text",
            PinType::Color => "blueprint.pin.color",
            PinType::Name => "blueprint.pin.name",
            PinType::Vector => "blueprint.pin.vector",
            PinType::Object => "blueprint.pin.object",
            PinType::Handle => "blueprint.pin.handle",
            PinType::Resource => "blueprint.pin.resource",
            PinType::Bytes => "blueprint.pin.bytes",
            PinType::Any => "blueprint.pin.any",
            PinType::NamedType(_) => "blueprint.pin.named",
            PinType::ImportedType { .. } => "blueprint.pin.imported",
            PinType::LibraryType { .. } => "blueprint.pin.library",
            PinType::ImportedLibraryType { .. } => "blueprint.pin.imported_library",
        };
        Self {
            kind,
            label: ty.label(),
        }
    }
}
fn direction_key(direction: PinDirection) -> &'static str {
    match direction {
        PinDirection::Input => "input",
        PinDirection::Output => "output",
    }
}
fn direction_label(direction: PinDirection) -> &'static str {
    match direction {
        PinDirection::Input => "输入",
        PinDirection::Output => "输出",
    }
}
struct Description {
    ty: PinTypeSchema,
    direction: PinDirection,
}
impl fmt::Display for Description {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} Pin",
            self.ty.label,
            direction_label(self.direction)
        )
    }
}
impl Serialize for Description {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PinTarget {
    pub node: NodeId,
    pub pin: BlueprintPinId,
}
#[derive(Clone, Copy)]
pub(crate) enum PinConnections<'a> {
    None,
    Targets(&'a [PinTarget]),
    /// Existing getter source: preserve actual edge order without collecting a
    /// target Vec before reservation. Its scan/lookup cost is charged first.
    Editor {
        editor: &'a BlueprintEditor,
        node: NodeId,
        index: usize,
    },
}
impl PinConnections<'_> {
    fn scan_work(self) -> Result<u64, &'static str> {
        match self {
            Self::None => Ok(0),
            Self::Targets(targets) => mul(targets.len() as u64, size_of::<PinTarget>() as u64),
            Self::Editor { editor, .. } => mul(
                editor.connections.len() as u64,
                add(
                    size_of::<crate::BlueprintConnection>() as u64,
                    mul(
                        editor.nodes.len() as u64,
                        size_of::<crate::BlueprintNode>() as u64,
                    )?,
                )?,
            ),
        }
    }
    fn visit(
        self,
        mut visitor: impl FnMut(PinTarget) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        match self {
            Self::None => Ok(()),
            Self::Targets(targets) => {
                for target in targets {
                    visitor(*target)?;
                }
                Ok(())
            }
            Self::Editor {
                editor,
                node,
                index,
            } => {
                for edge in &editor.connections {
                    if edge.from_node == node && edge.from_pin == index {
                        let target = editor
                            .node(edge.to_node)
                            .ok_or("Pin edge target node missing")?;
                        visitor(PinTarget {
                            node: edge.to_node,
                            pin: target
                                .pin_id(edge.to_pin)
                                .ok_or("Pin edge target Pin missing")?,
                        })?;
                    }
                }
                Ok(())
            }
        }
    }
}

const PROPERTY_NAMES: [&str; 3] = [
    "blueprint.port_direction",
    "blueprint.port_key",
    "blueprint.port_type",
];
const CONTAINED: &str = "semantic.contained_by";
const CONNECTED: &str = "blueprint.connected_to";
const ORIGIN: &str = "editor.blueprint_pin";
#[derive(Clone, Copy)]
struct PreparedAction<'a> {
    source: ActionSource<'a>,
    metrics: ActionSchemaMetrics,
}
pub(crate) struct PinRowSchema<'a> {
    connect: PreparedAction<'a>,
    disconnect: PreparedAction<'a>,
    property_map_native: u64,
    property_map_work: u64,
    fixed_compact: u64,
    contained_compact: u64,
    connected_compact: u64,
}
/// Fixed protocol/schema preparation. Real supplied action descriptors are
/// measured, including parameter/default trees, permission and operation text.
pub(crate) fn prepare_pin_row_schema<'a, E>(
    source: &ActionSchemaSource<'a>,
    layout: &impl SchemaContainerLayout,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<PinRowSchema<'a>, RowBuildError<E>> {
    let mut action = |operation: &'static str| {
        for segment in source.segments {
            reserve(SchemaPreparationCost {
                work_units: size_of::<&[actions::OperationSource<'_>]>() as u64,
                ..Default::default()
            })
            .map_err(RowBuildError::Reservation)?;
            for candidate in *segment {
                reserve(SchemaPreparationCost {
                    work_units: sum(&[
                        size_of::<actions::OperationSource<'_>>() as u64,
                        mul(
                            add(
                                candidate.action.operation.len() as u64,
                                operation.len() as u64,
                            )
                            .map_err(RowBuildError::Source)?,
                            2,
                        )
                        .map_err(RowBuildError::Source)?,
                    ])
                    .map_err(RowBuildError::Source)?,
                    ..Default::default()
                })
                .map_err(RowBuildError::Reservation)?;
            }
        }
        let source = source
            .action(operation)
            .ok_or(RowBuildError::MissingAffordance { operation })?;
        let metrics =
            actions::measure_action(&source, layout, &mut reserve).map_err(schema_error)?;
        Ok(PreparedAction { source, metrics })
    };
    let connect = action("blueprint.pin_connect")?;
    let disconnect = action("blueprint.pin_disconnect")?;
    let max_key = PROPERTY_NAMES.iter().map(|key| key.len()).max().unwrap();
    let map = layout
        .map(
            PROPERTY_NAMES.len(),
            size_of::<SemanticName>(),
            size_of::<SemanticProperty>(),
            max_key,
        )
        .map_err(RowBuildError::Source)?;
    let fixed_text = PROPERTY_NAMES.iter().map(|s| s.len() as u64).sum::<u64>()
        + CONTAINED.len() as u64
        + CONNECTED.len() as u64
        + ORIGIN.len() as u64;
    reserve(SchemaPreparationCost {
        work_units: sum(&[
            map.work_units,
            mul(fixed_text, 8).map_err(RowBuildError::Source)?,
            (size_of::<PinRowSchema<'_>>() + size_of::<SemanticState>() * 8) as u64,
        ])
        .map_err(RowBuildError::Source)?,
        staged_bytes: map.temporary_bytes,
        resident_bytes: 0,
    })
    .map_err(RowBuildError::Reservation)?;
    let mut fixed_compact = 2 + 8; // nine SemanticNode fields and their commas.
    for key in [
        "reference",
        "kind",
        "label",
        "description",
        "state",
        "properties",
        "relations",
        "affordances",
        "origin",
    ] {
        fixed_compact = add(
            fixed_compact,
            add(count_json(&key).map_err(RowBuildError::Source)?, 1)
                .map_err(RowBuildError::Source)?,
        )
        .map_err(RowBuildError::Source)?;
    }
    let state_compact = count_json(&SemanticState::default())
        .map_err(RowBuildError::Source)?
        .max(
            count_json(&SemanticState {
                enabled: true,
                ..Default::default()
            })
            .map_err(RowBuildError::Source)?,
        );
    let property = count_json(&Property {
        value: actions::SchemaValueSource::Text(""),
        mutable: false,
        sensitive: false,
    })
    .map_err(RowBuildError::Source)?;
    let mut properties = 2 + (PROPERTY_NAMES.len() - 1) as u64;
    for key in PROPERTY_NAMES {
        properties = sum(&[
            properties,
            count_json(&key).map_err(RowBuildError::Source)?,
            1,
            property,
        ])
        .map_err(RowBuildError::Source)?;
    }
    // Native Ref values are separate variable slots; only field syntax, kind
    // and the actual null label belong to this same relation protocol shell.
    let relation = |kind| -> Result<u64, &'static str> {
        sum(&[
            2 + 3,
            count_json(&"kind")?,
            1,
            count_json(&kind)?,
            count_json(&"source")?,
            1,
            count_json(&"target")?,
            1,
            count_json(&"label")?,
            1,
            4,
        ])
    };
    let contained_compact = relation(CONTAINED).map_err(RowBuildError::Source)?;
    let connected_compact = relation(CONNECTED).map_err(RowBuildError::Source)?;
    let origin = sum(&[
        2 + 3,
        count_json(&"source_kind").map_err(RowBuildError::Source)?,
        1,
        count_json(&ORIGIN).map_err(RowBuildError::Source)?,
        count_json(&"document").map_err(RowBuildError::Source)?,
        1,
        count_json(&"path").map_err(RowBuildError::Source)?,
        1,
        2,
        count_json(&"span").map_err(RowBuildError::Source)?,
        1,
        4,
    ])
    .map_err(RowBuildError::Source)?;
    fixed_compact = sum(&[fixed_compact, 6, state_compact, properties, 2, 2, origin])
        .map_err(RowBuildError::Source)?;
    Ok(PinRowSchema {
        connect,
        disconnect,
        property_map_native: map.native_bytes,
        property_map_work: map.work_units,
        fixed_compact,
        contained_compact,
        connected_compact,
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PinReferenceAggregate {
    pub own: ReferenceProjection,
    pub parent: ReferenceProjection,
    pub connected_sources: ReferenceProjection,
    pub connected_targets: ReferenceProjection,
    pub outgoing: u64,
    pub document_json_bytes: u64,
}
fn add_reference(a: &mut ReferenceProjection, b: ReferenceProjection) -> Result<(), &'static str> {
    a.native_bytes = add(a.native_bytes, b.native_bytes)?;
    a.compact_bytes = add(a.compact_bytes, b.compact_bytes)?;
    a.work_units = add(a.work_units, b.work_units)?;
    a.temporary_bytes = add(a.temporary_bytes, b.temporary_bytes)?;
    a.path_bytes = add(a.path_bytes, b.path_bytes)?;
    Ok(())
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PinRowAggregate {
    count: u64,
    inputs: u64,
    outputs: u64,
    id_bytes: u64,
    label_bytes: u64,
    kind_bytes: u64,
    type_bytes: u64,
    description_bytes: u64,
    direction_bytes: u64,
    references: PinReferenceAggregate,
}
impl PinRowAggregate {
    /// Totals are already sums for this batch. In particular label_bytes is NOT
    /// a per-Pin length and is never multiplied by count a second time.
    pub(crate) fn add_batch(
        &mut self,
        count: u64,
        id_bytes: u64,
        effective_label_bytes: u64,
        ty: PinTypeSchema,
        direction: PinDirection,
        references: PinReferenceAggregate,
    ) -> Result<(), &'static str> {
        let mut next = *self;
        next.count = add(next.count, count)?;
        match direction {
            PinDirection::Input => next.inputs = add(next.inputs, count)?,
            PinDirection::Output => next.outputs = add(next.outputs, count)?,
        }
        next.id_bytes = add(next.id_bytes, id_bytes)?;
        next.label_bytes = add(next.label_bytes, effective_label_bytes)?;
        next.kind_bytes = add(next.kind_bytes, mul(count, ty.kind.len() as u64)?)?;
        next.type_bytes = add(next.type_bytes, mul(count, ty.label.len() as u64)?)?;
        next.description_bytes = add(
            next.description_bytes,
            mul(
                count,
                sum(&[
                    ty.label.len() as u64,
                    direction_label(direction).len() as u64,
                    "  Pin".len() as u64,
                ])?,
            )?,
        )?;
        next.direction_bytes = add(
            next.direction_bytes,
            mul(count, direction_key(direction).len() as u64)?,
        )?;
        add_reference(&mut next.references.own, references.own)?;
        add_reference(&mut next.references.parent, references.parent)?;
        add_reference(
            &mut next.references.connected_sources,
            references.connected_sources,
        )?;
        add_reference(
            &mut next.references.connected_targets,
            references.connected_targets,
        )?;
        next.references.outgoing = add(next.references.outgoing, references.outgoing)?;
        next.references.document_json_bytes = add(
            next.references.document_json_bytes,
            references.document_json_bytes,
        )?;
        *self = next;
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PinRowMetrics {
    pub native_bytes: u64,
    pub compact_bytes: u64,
    pub work_units: u64,
    pub measure_work_units: u64,
    pub emit_work_units: u64,
    pub temporary_bytes: u64,
    pub outgoing: u64,
}
impl PinRowMetrics {
    pub(crate) fn materialize_upper(self) -> Result<SchemaPreparationCost, &'static str> {
        Ok(SchemaPreparationCost {
            work_units: self.emit_work_units,
            staged_bytes: add(self.native_bytes, self.temporary_bytes)?,
            resident_bytes: self.native_bytes,
        })
    }
}
impl PinRowSchema<'_> {
    /// Unconnected signature-row range when the concrete selector/declaration
    /// type and direction are not known yet. Each textual slot takes its maximum
    /// from the SAME closed type/direction source; the supplied authored byte
    /// totals remain totals. Existing edge closures are charged by their owner.
    pub(crate) fn signature_upper(
        &self,
        count: u64,
        total_id_bytes: u64,
        total_effective_label_bytes: u64,
        node_ref_per_pin: ReferenceProjection,
        pin_ref_per_pin: ReferenceProjection,
        document_json_width: u64,
    ) -> Result<PinRowMetrics, &'static str> {
        self.signature_direction_upper(
            count,
            0,
            count,
            total_id_bytes,
            total_effective_label_bytes,
            node_ref_per_pin,
            pin_ref_per_pin,
            document_json_width,
        )
    }
    pub(crate) fn signature_direction_upper(
        &self,
        count: u64,
        inputs: u64,
        outputs: u64,
        total_id_bytes: u64,
        total_effective_label_bytes: u64,
        node_ref_per_pin: ReferenceProjection,
        pin_ref_per_pin: ReferenceProjection,
        document_json_width: u64,
    ) -> Result<PinRowMetrics, &'static str> {
        self.signature_connections_upper(
            count,
            inputs,
            outputs,
            total_id_bytes,
            total_effective_label_bytes,
            node_ref_per_pin,
            pin_ref_per_pin,
            document_json_width,
            0,
        )
    }
    pub(crate) fn signature_connections_upper(
        &self,
        count: u64,
        inputs: u64,
        outputs: u64,
        total_id_bytes: u64,
        total_effective_label_bytes: u64,
        node_ref_per_pin: ReferenceProjection,
        pin_ref_per_pin: ReferenceProjection,
        document_json_width: u64,
        outgoing: u64,
    ) -> Result<PinRowMetrics, &'static str> {
        if add(inputs, outputs)? != count {
            return Err("Pin recipe direction totals differ");
        }
        let scale = |source: ReferenceProjection,
                     count: u64|
         -> Result<ReferenceProjection, &'static str> {
            Ok(ReferenceProjection {
                native_bytes: mul(source.native_bytes, count)?,
                compact_bytes: mul(source.compact_bytes, count)?,
                work_units: mul(source.work_units, count)?,
                temporary_bytes: mul(source.temporary_bytes, count)?,
                path_bytes: mul(source.path_bytes, count)?,
            })
        };
        let mut max_kind = 0;
        let mut max_type = 0;
        let mut max_description = 0;
        let mut max_direction = 0;
        for ty in pin_type_codec_sources() {
            let source = PinTypeSchema::for_type(ty);
            max_kind = max_kind.max(source.kind.len() as u64);
            max_type = max_type.max(source.label.len() as u64);
            for direction in [PinDirection::Input, PinDirection::Output] {
                max_description = max_description.max(sum(&[
                    source.label.len() as u64,
                    direction_label(direction).len() as u64,
                    "  Pin".len() as u64,
                ])?);
                max_direction = max_direction.max(direction_key(direction).len() as u64);
            }
        }
        self.aggregate_upper(&PinRowAggregate {
            count,
            inputs,
            outputs,
            id_bytes: total_id_bytes,
            label_bytes: total_effective_label_bytes,
            kind_bytes: mul(max_kind, count)?,
            type_bytes: mul(max_type, count)?,
            description_bytes: mul(max_description, count)?,
            direction_bytes: mul(max_direction, count)?,
            references: PinReferenceAggregate {
                own: scale(pin_ref_per_pin, count)?,
                parent: scale(node_ref_per_pin, count)?,
                connected_sources: scale(pin_ref_per_pin, outgoing)?,
                connected_targets: scale(pin_ref_per_pin, outgoing)?,
                outgoing,
                document_json_bytes: mul(document_json_width, count)?,
                ..Default::default()
            },
        })
    }

    /// Numeric constructor bound for sums from actual signature/schema slots.
    /// This does not validate identities or turn a caller's arbitrary counters
    /// into author authority. The later exact source measurement checks it.
    pub(crate) fn aggregate_upper(
        &self,
        total: &PinRowAggregate,
    ) -> Result<PinRowMetrics, &'static str> {
        if add(total.inputs, total.outputs)? != total.count {
            return Err("Pin direction totals differ");
        }
        let n = total.count;
        let extra = total.references.outgoing;
        let own = total.references.own;
        let parent = total.references.parent;
        let extra_sources = total.references.connected_sources;
        let targets = total.references.connected_targets;
        let dynamic = sum(&[
            total.id_bytes,
            total.label_bytes,
            total.kind_bytes,
            total.type_bytes,
            total.description_bytes,
            total.direction_bytes,
        ])?;
        let property_names = PROPERTY_NAMES
            .iter()
            .try_fold(0u64, |n, s| add(n, s.len() as u64))?;
        let static_text = sum(&[
            mul(n, property_names)?,
            mul(n, ORIGIN.len() as u64)?,
            mul(n, CONTAINED.len() as u64)?,
            mul(extra, CONNECTED.len() as u64)?,
        ])?;
        let actions_native = add(
            mul(n, self.disconnect.metrics.native_bytes)?,
            mul(total.outputs, self.connect.metrics.native_bytes)?,
        )?;
        let action_count = add(n, total.outputs)?;
        let native_bytes = sum(&[
            mul(n, size_of::<SemanticNode>() as u64)?,
            mul(n, self.property_map_native)?,
            mul(add(n, extra)?, size_of::<SemanticRelation>() as u64)?,
            mul(action_count, size_of::<SemanticActionDescriptor>() as u64)?,
            mul(dynamic, 2)?,
            mul(static_text, 2)?,
            // 11 actual string constructors per base row; one extra relation
            // kind per outgoing relation. Origin's path is a separate source.
            mul(add(mul(n, 11)?, extra)?, 32)?,
            mul(own.native_bytes, 2)?,
            parent.native_bytes,
            extra_sources.native_bytes,
            targets.native_bytes,
            mul(own.path_bytes, 2)?,
            mul(n, 32)?,
            actions_native,
        ])?;
        let compact_bytes = sum(&[
            mul(n, self.fixed_compact)?,
            mul(dynamic, 6)?,
            mul(own.compact_bytes, 2)?,
            parent.compact_bytes,
            extra_sources.compact_bytes,
            targets.compact_bytes,
            mul(own.path_bytes, 6)?,
            total.references.document_json_bytes,
            mul(n, self.contained_compact)?,
            mul(extra, self.connected_compact)?,
            extra,
            mul(n, self.disconnect.metrics.json_bytes)?,
            mul(total.outputs, self.connect.metrics.json_bytes)?,
            total.outputs,
        ])?;
        let action_work = add(
            mul(n, self.disconnect.metrics.materialize_upper()?.work_units)?,
            mul(
                total.outputs,
                self.connect.metrics.materialize_upper()?.work_units,
            )?,
        )?;
        let temporary_bytes = sum(&[
            mul(n, self.disconnect.metrics.temporary_bytes)?,
            mul(total.outputs, self.connect.metrics.temporary_bytes)?,
            own.temporary_bytes,
            parent.temporary_bytes,
            extra_sources.temporary_bytes,
            targets.temporary_bytes,
        ])?;
        // Measurement traverses/escapes sources and counts JSON. Emission
        // allocates the actual row/actions/maps; a Clone does neither parser.
        let measure_work_units = sum(&[
            mul(compact_bytes, 2)?,
            mul(own.work_units, 2)?,
            parent.work_units,
            extra_sources.work_units,
            targets.work_units,
        ])?;
        let emit_work_units = sum(&[
            mul(native_bytes, 4)?,
            action_work,
            mul(n, self.property_map_work)?,
        ])?;
        let work_units = add(measure_work_units, emit_work_units)?;
        Ok(PinRowMetrics {
            native_bytes,
            compact_bytes,
            work_units,
            measure_work_units,
            emit_work_units,
            temporary_bytes,
            outgoing: extra,
        })
    }
}

pub(crate) struct PinRowSource<'a> {
    pub document: CellId,
    pub graph: GraphTarget,
    pub node: NodeId,
    pub pin: BlueprintPinId,
    pub enabled: bool,
    pub port: &'a PinDefinition,
    pub connections: PinConnections<'a>,
    pub schema: &'a PinRowSchema<'a>,
}
impl PinRowSource<'_> {
    fn reference(&self) -> RefSource {
        RefSource::pin(self.document, self.graph, self.node, self.pin)
    }
    fn parent(&self) -> RefSource {
        RefSource::node(self.document, self.graph, self.node)
    }
    fn ty(&self) -> PinTypeSchema {
        PinTypeSchema::for_type(self.port.data_type)
    }
    fn label(&self) -> &str {
        if self.port.label.is_empty() {
            self.port.id.as_ref()
        } else {
            self.port.label.as_ref()
        }
    }
}
#[derive(Serialize)]
struct Property<'a> {
    value: actions::SchemaValueSource<'a>,
    mutable: bool,
    sensitive: bool,
}
struct Properties<'s, 'a>(&'s PinRowSource<'a>);
impl Serialize for Properties<'_, '_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(PROPERTY_NAMES.len()))?;
        for (key, value) in [
            (PROPERTY_NAMES[0], direction_key(self.0.port.direction)),
            (PROPERTY_NAMES[1], self.0.port.id.as_ref()),
            (PROPERTY_NAMES[2], self.0.ty().label),
        ] {
            map.serialize_entry(
                key,
                &Property {
                    value: actions::SchemaValueSource::Text(value),
                    mutable: false,
                    sensitive: false,
                },
            )?;
        }
        map.end()
    }
}
#[derive(Serialize)]
struct Relation {
    kind: &'static str,
    source: RefSource,
    target: RefSource,
    label: Option<&'static str>,
}
struct Relations<'s, 'a>(&'s PinRowSource<'a>);
impl Serialize for Relations<'_, '_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(None)?;
        seq.serialize_element(&Relation {
            kind: CONTAINED,
            source: self.0.reference(),
            target: self.0.parent(),
            label: None,
        })?;
        let mut error = None;
        self.0
            .connections
            .visit(|target| {
                if let Err(e) = seq.serialize_element(&Relation {
                    kind: CONNECTED,
                    source: self.0.reference(),
                    target: RefSource::pin(self.0.document, self.0.graph, target.node, target.pin),
                    label: None,
                }) {
                    error = Some(e);
                    return Err("Pin relation serialization");
                }
                Ok(())
            })
            .map_err(serde::ser::Error::custom)?;
        if let Some(error) = error {
            return Err(error);
        }
        seq.end()
    }
}
struct Affordances<'s, 'a>(&'s PinRowSource<'a>);
impl Serialize for Affordances<'_, '_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(if self.0.port.direction == PinDirection::Output {
            2
        } else {
            1
        }))?;
        if self.0.port.direction == PinDirection::Output {
            seq.serialize_element(&self.0.schema.connect.source)?;
        }
        seq.serialize_element(&self.0.schema.disconnect.source)?;
        seq.end()
    }
}
impl Serialize for PinRowSource<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Origin<P: Serialize> {
            source_kind: &'static str,
            document: Option<CellId>,
            path: Option<P>,
            span: Option<cell_semantics::SemanticSourceSpan>,
        }
        let mut row = s.serialize_struct("SemanticNode", 9)?;
        row.serialize_field("reference", &self.reference())?;
        row.serialize_field("kind", self.ty().kind)?;
        row.serialize_field("label", self.label())?;
        row.serialize_field(
            "description",
            &Description {
                ty: self.ty(),
                direction: self.port.direction,
            },
        )?;
        row.serialize_field(
            "state",
            &SemanticState {
                enabled: self.enabled,
                ..Default::default()
            },
        )?;
        row.serialize_field("properties", &Properties(self))?;
        row.serialize_field("relations", &Relations(self))?;
        row.serialize_field("affordances", &Affordances(self))?;
        row.serialize_field(
            "origin",
            &Origin {
                source_kind: ORIGIN,
                document: Some(self.document),
                path: Some(self.reference().path()),
                span: None,
            },
        )?;
        row.end()
    }
}

pub(crate) struct MeasuredPinRow<'s, 'a> {
    source: &'s PinRowSource<'a>,
    metrics: PinRowMetrics,
}
impl MeasuredPinRow<'_, '_> {
    pub(crate) fn metrics(&self) -> PinRowMetrics {
        self.metrics
    }
}

pub(crate) fn measure_pin_row<'s, 'a, E>(
    source: &'s PinRowSource<'a>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<MeasuredPinRow<'s, 'a>, RowBuildError<E>> {
    let scan = source
        .connections
        .scan_work()
        .map_err(RowBuildError::Source)?;
    reserve(SchemaPreparationCost {
        work_units: sum(&[
            scan,
            source.port.id.len() as u64,
            source.label().len() as u64,
            size_of::<PinRowSource<'_>>() as u64,
        ])
        .map_err(RowBuildError::Source)?,
        ..Default::default()
    })
    .map_err(RowBuildError::Reservation)?;
    let own = measure_pin_reference(
        source.document,
        source.graph,
        source.node,
        source.pin,
        &mut reserve,
    )?;
    let parent = measure_node_reference(source.document, source.graph, source.node, &mut reserve)?;
    let mut references = PinReferenceAggregate {
        own,
        parent,
        document_json_bytes: count_json(&source.document).map_err(RowBuildError::Source)?,
        ..Default::default()
    };
    let mut nested_error = None;
    source
        .connections
        .visit(|target| {
            let measured = match measure_pin_reference(
                source.document,
                source.graph,
                target.node,
                target.pin,
                &mut reserve,
            ) {
                Ok(v) => v,
                Err(e) => {
                    nested_error = Some(e);
                    return Err("connected Pin measurement failed");
                }
            };
            add_reference(&mut references.connected_sources, own)?;
            add_reference(&mut references.connected_targets, measured)?;
            references.outgoing = add(references.outgoing, 1)?;
            Ok(())
        })
        .map_err(|e| nested_error.take().unwrap_or(RowBuildError::Source(e)))?;
    let mut total = PinRowAggregate::default();
    total
        .add_batch(
            1,
            source.port.id.len() as u64,
            source.label().len() as u64,
            source.ty(),
            source.port.direction,
            references,
        )
        .map_err(RowBuildError::Source)?;
    let mut metrics = source
        .schema
        .aggregate_upper(&total)
        .map_err(RowBuildError::Source)?;
    // Pay complete string escaping, typed-ref formatting, action serializers and
    // connection traversal BEFORE invoking the borrowed exact JSON counter.
    reserve(SchemaPreparationCost {
        work_units: add(metrics.measure_work_units, scan).map_err(RowBuildError::Source)?,
        staged_bytes: metrics.temporary_bytes,
        resident_bytes: 0,
    })
    .map_err(RowBuildError::Reservation)?;
    let compact = count_json(source).map_err(RowBuildError::Source)?;
    if compact > metrics.compact_bytes {
        return Err(RowBuildError::Source(
            "exact Pin row exceeds schema compact bound",
        ));
    }
    metrics.compact_bytes = compact;
    metrics.measure_work_units =
        add(metrics.measure_work_units, scan).map_err(RowBuildError::Source)?;
    metrics.work_units =
        add(metrics.measure_work_units, metrics.emit_work_units).map_err(RowBuildError::Source)?;
    Ok(MeasuredPinRow { source, metrics })
}
pub(crate) fn materialize_pin_row<E>(
    measured: MeasuredPinRow<'_, '_>,
    mut reserve: impl FnMut(SchemaPreparationCost) -> Result<(), E>,
) -> Result<SemanticNode, RowBuildError<E>> {
    reserve(
        measured
            .metrics
            .materialize_upper()
            .map_err(RowBuildError::Source)?,
    )
    .map_err(RowBuildError::Reservation)?;
    let source = measured.source;
    let reference = source.reference().emit().map_err(RowBuildError::Source)?;
    let mut properties = BTreeMap::new();
    for (key, text) in [
        (PROPERTY_NAMES[0], direction_key(source.port.direction)),
        (PROPERTY_NAMES[1], source.port.id.as_ref()),
        (PROPERTY_NAMES[2], source.ty().label),
    ] {
        properties.insert(
            name(key).map_err(RowBuildError::Source)?,
            SemanticProperty {
                value: SemanticValue::Text(text.to_owned()),
                mutable: false,
                sensitive: false,
            },
        );
    }
    let relation_count = measured
        .metrics
        .outgoing
        .checked_add(1)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(RowBuildError::Source("Pin relation count overflow"))?;
    let mut relations = Vec::with_capacity(relation_count);
    relations.push(SemanticRelation {
        kind: name(CONTAINED).map_err(RowBuildError::Source)?,
        source: reference.clone(),
        target: source.parent().emit().map_err(RowBuildError::Source)?,
        label: None,
    });
    source
        .connections
        .visit(|target| {
            relations.push(SemanticRelation {
                kind: name(CONNECTED)?,
                source: reference.clone(),
                target: RefSource::pin(source.document, source.graph, target.node, target.pin)
                    .emit()?,
                label: None,
            });
            Ok(())
        })
        .map_err(RowBuildError::Source)?;
    let mut affordances = Vec::with_capacity(if source.port.direction == PinDirection::Output {
        2
    } else {
        1
    });
    if source.port.direction == PinDirection::Output {
        affordances.push(
            source
                .schema
                .connect
                .source
                .emit()
                .map_err(RowBuildError::Source)?,
        );
    }
    affordances.push(
        source
            .schema
            .disconnect
            .source
            .emit()
            .map_err(RowBuildError::Source)?,
    );
    Ok(SemanticNode {
        reference,
        kind: name(source.ty().kind).map_err(RowBuildError::Source)?,
        label: source.label().to_owned(),
        description: Some(
            Description {
                ty: source.ty(),
                direction: source.port.direction,
            }
            .to_string(),
        ),
        state: SemanticState {
            enabled: source.enabled,
            ..Default::default()
        },
        properties,
        relations,
        affordances,
        origin: Some(SemanticOrigin {
            source_kind: name(ORIGIN).map_err(RowBuildError::Source)?,
            document: Some(source.document),
            path: Some(source.reference().path().to_string()),
            span: None,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action_schema_source::{ActionSchemaFlavor, OperationSource, SchemaSourceIdentity};
    use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
    use std::borrow::Cow;

    fn with_schema(f: impl FnOnce(&PinRowSchema<'_>)) {
        let ops = ["blueprint.pin_connect", "blueprint.pin_disconnect"].map(|operation| {
            OperationSource {
                target_kinds: &[],
                action: actions::raw_action_source(operation).unwrap(),
            }
        });
        let segments = [&ops[..]];
        let source = ActionSchemaSource {
            flavor: ActionSchemaFlavor::Custom,
            identity: SchemaSourceIdentity {
                namespace: "qa.pin.actual.protocol",
                generation: 1,
                schema: 1,
                rules: 1,
            },
            domain: "cell.blueprint",
            segments: &segments,
        };
        let schema = prepare_pin_row_schema(&source, &crate::schema_environment::layout, |_| {
            Ok::<_, ()>(())
        })
        .unwrap();
        f(&schema)
    }
    fn context() -> (CellId, GraphTarget, NodeId, BlueprintPinId) {
        let document = SystemIdGenerator.generate::<db::AssetId>().into_raw();
        let ids = NamespacedIdGenerator::new(document);
        (
            document,
            GraphTarget::Definition {
                definition: ids.derive("definition"),
                graph: ids.derive("graph"),
            },
            ids.derive("node"),
            ids.derive("pin"),
        )
    }
    fn types() -> [PinType; 18] {
        let ids =
            NamespacedIdGenerator::new(SystemIdGenerator.generate::<db::AssetId>().into_raw());
        [
            PinType::Flow,
            PinType::Boolean,
            PinType::Integer,
            PinType::Number,
            PinType::String,
            PinType::Text,
            PinType::Color,
            PinType::Name,
            PinType::Vector,
            PinType::Object,
            PinType::Handle,
            PinType::Resource,
            PinType::Bytes,
            PinType::Any,
            PinType::NamedType(ids.derive("type")),
            PinType::ImportedType {
                import: ids.derive("import"),
                type_id: ids.derive("type"),
            },
            PinType::LibraryType {
                import: ids.derive("library"),
                type_id: ids.derive("type"),
            },
            PinType::ImportedLibraryType {
                import: ids.derive("import"),
                library: ids.derive("library"),
                type_id: ids.derive("type"),
            },
        ]
    }
    // Frozen pre-change getter. No new source/type-schema/serializer is used.
    fn old_snapshot(
        document: CellId,
        graph: GraphTarget,
        node: NodeId,
        pin: BlueprintPinId,
        enabled: bool,
        port: &PinDefinition,
        targets: &[PinTarget],
    ) -> SemanticNode {
        let reference = crate::pin_semantic_ref(document, graph, node, pin);
        let kind = match port.data_type {
            PinType::Flow => "blueprint.pin.flow",
            PinType::Boolean => "blueprint.pin.boolean",
            PinType::Integer => "blueprint.pin.integer",
            PinType::Number => "blueprint.pin.number",
            PinType::String => "blueprint.pin.string",
            PinType::Text => "blueprint.pin.text",
            PinType::Color => "blueprint.pin.color",
            PinType::Name => "blueprint.pin.name",
            PinType::Vector => "blueprint.pin.vector",
            PinType::Object => "blueprint.pin.object",
            PinType::Handle => "blueprint.pin.handle",
            PinType::Resource => "blueprint.pin.resource",
            PinType::Bytes => "blueprint.pin.bytes",
            PinType::Any => "blueprint.pin.any",
            PinType::NamedType(_) => "blueprint.pin.named",
            PinType::ImportedType { .. } => "blueprint.pin.imported",
            PinType::LibraryType { .. } => "blueprint.pin.library",
            PinType::ImportedLibraryType { .. } => "blueprint.pin.imported_library",
        };
        let mut relations = vec![SemanticRelation {
            kind: name("semantic.contained_by").unwrap(),
            source: reference.clone(),
            target: crate::node_semantic_ref(document, graph, node),
            label: None,
        }];
        for target in targets {
            relations.push(SemanticRelation {
                kind: name("blueprint.connected_to").unwrap(),
                source: reference.clone(),
                target: crate::pin_semantic_ref(document, graph, target.node, target.pin),
                label: None,
            });
        }
        let property = |text| SemanticProperty {
            value: SemanticValue::Text(text),
            mutable: false,
            sensitive: false,
        };
        let mut affordances = Vec::new();
        if port.direction == PinDirection::Output {
            affordances.push(
                actions::raw_action_source("blueprint.pin_connect")
                    .unwrap()
                    .emit()
                    .unwrap(),
            );
        }
        affordances.push(
            actions::raw_action_source("blueprint.pin_disconnect")
                .unwrap()
                .emit()
                .unwrap(),
        );
        SemanticNode {
            reference,
            kind: name(kind).unwrap(),
            label: if port.label.is_empty() {
                port.id.to_string()
            } else {
                port.label.to_string()
            },
            description: Some(format!(
                "{} {} Pin",
                port.data_type.label(),
                if port.direction == PinDirection::Input {
                    "输入"
                } else {
                    "输出"
                }
            )),
            state: SemanticState {
                enabled,
                ..Default::default()
            },
            properties: BTreeMap::from([
                (
                    name("blueprint.port_key").unwrap(),
                    property(port.id.to_string()),
                ),
                (
                    name("blueprint.port_direction").unwrap(),
                    property(if port.direction == PinDirection::Input {
                        "input".into()
                    } else {
                        "output".into()
                    }),
                ),
                (
                    name("blueprint.port_type").unwrap(),
                    property(port.data_type.label().to_owned()),
                ),
            ]),
            relations,
            affordances,
            origin: Some(SemanticOrigin {
                source_kind: name("editor.blueprint_pin").unwrap(),
                document: Some(document),
                path: Some(graph.pin_path(node, pin)),
                span: None,
            }),
        }
    }
    #[test]
    fn complete_old_pin_snapshot_matches_all_types_directions_labels_and_edges() {
        let (document, graph, node, pin) = context();
        let ids = NamespacedIdGenerator::new(document);
        let targets = [
            PinTarget {
                node: ids.derive("target1"),
                pin: ids.derive("pin1"),
            },
            PinTarget {
                node: ids.derive("target2"),
                pin: ids.derive("pin2"),
            },
        ];
        with_schema(|schema| {
            for ty in types() {
                for direction in [PinDirection::Input, PinDirection::Output] {
                    for label in ["", "未知字段 字\"\\\n\u{0}"] {
                        let port = PinDefinition {
                            id: Cow::Owned("unregistered_host_field_".repeat(12)),
                            label: Cow::Borrowed(label),
                            data_type: ty,
                            direction,
                            port: Some(ids.derive("port-key")),
                        };
                        let source = PinRowSource {
                            document,
                            graph,
                            node,
                            pin,
                            enabled: false,
                            port: &port,
                            connections: PinConnections::Targets(&targets),
                            schema,
                        };
                        let measured = measure_pin_row(&source, |_| Ok::<_, ()>(())).unwrap();
                        let metrics = measured.metrics();
                        let actual = materialize_pin_row(measured, |_| Ok::<_, ()>(())).unwrap();
                        assert_eq!(
                            actual,
                            old_snapshot(document, graph, node, pin, false, &port, &targets)
                        );
                        assert_eq!(
                            serde_json::to_vec(&actual).unwrap(),
                            serde_json::to_vec(&source).unwrap()
                        );
                        assert_eq!(
                            metrics.compact_bytes,
                            serde_json::to_vec(&actual).unwrap().len() as u64
                        );
                    }
                }
            }
        });
    }
    #[test]
    fn pin_definition_normalization_uses_actual_serde_slots_and_optional_port() {
        let ids =
            NamespacedIdGenerator::new(SystemIdGenerator.generate::<db::AssetId>().into_raw());
        for ty in types() {
            for port in [None, Some(ids.derive("callable-port"))] {
                let shape = prepare_pin_definition_schema(ty, PinDirection::Output, port, |_| {
                    Ok::<_, ()>(())
                })
                .unwrap();
                let source = PinDefinition {
                    id: Cow::Owned("k".repeat(256)),
                    label: Cow::Borrowed("字\u{0}\"\n"),
                    data_type: ty,
                    direction: PinDirection::Output,
                    port,
                };
                let bytes = serde_json::to_vec(&source).unwrap();
                assert!(
                    bytes.len() as u64
                        <= shape
                            .upper(1, source.id.len() as u64, source.label.len() as u64)
                            .unwrap()
                );
                let object: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(
                    object.get("port").is_some(),
                    port.is_some(),
                    "None is omitted by current codec"
                );
                let sequence = if let Some(port) = port {
                    serde_json::json!([source.id, source.label, ty, "output", port])
                } else {
                    serde_json::json!([source.id, source.label, ty, "output"])
                };
                let decoded: PinDefinition = serde_json::from_value(sequence).unwrap();
                assert_eq!(serde_json::to_vec(&decoded).unwrap(), bytes);
            }
        }
    }
    #[test]
    fn aggregate_label_totals_scale_linearly_and_overflow_is_atomic() {
        with_schema(|schema| {
            let mut a = PinRowAggregate::default();
            a.add_batch(
                100,
                25_600,
                19_000,
                PinTypeSchema::for_type(PinType::Resource),
                PinDirection::Output,
                PinReferenceAggregate::default(),
            )
            .unwrap();
            let one = schema.aggregate_upper(&a).unwrap();
            let mut b = PinRowAggregate::default();
            b.add_batch(
                200,
                51_200,
                38_000,
                PinTypeSchema::for_type(PinType::Resource),
                PinDirection::Output,
                PinReferenceAggregate::default(),
            )
            .unwrap();
            let two = schema.aggregate_upper(&b).unwrap();
            assert_eq!(two.native_bytes, one.native_bytes * 2);
            assert_eq!(two.compact_bytes, one.compact_bytes * 2);
            let before = a;
            assert!(
                a.add_batch(
                    u64::MAX,
                    0,
                    0,
                    PinTypeSchema::for_type(PinType::Flow),
                    PinDirection::Input,
                    PinReferenceAggregate::default()
                )
                .is_err()
            );
            assert_eq!(format!("{a:?}"), format!("{before:?}"));
            assert!(
                prepare_pin_definition_schema(
                    PinType::Number,
                    PinDirection::Input,
                    None,
                    |_| Ok::<_, ()>(())
                )
                .unwrap()
                .upper(u64::MAX, 0, 0)
                .is_err()
            );
        });
    }
    #[test]
    fn mixed_type_aggregate_covers_exact_rows_with_actual_typed_references() {
        with_schema(|schema| {
            let (document, graph, node, _) = context();
            let ids = NamespacedIdGenerator::new(document);
            let mut aggregate = PinRowAggregate::default();
            let mut native = 0u64;
            let mut compact = 0u64;
            for (index, ty) in types().into_iter().enumerate() {
                let direction = if index % 2 == 0 {
                    PinDirection::Input
                } else {
                    PinDirection::Output
                };
                let pin = ids.derive(format!("mixed-pin/{index}"));
                let port = PinDefinition {
                    id: Cow::Owned(format!("actual_unknown_key_{index}_{}", "x".repeat(index))),
                    label: Cow::Borrowed("字\n\u{0}"),
                    data_type: ty,
                    direction,
                    port: None,
                };
                let refs = PinReferenceAggregate {
                    own: measure_pin_reference(document, graph, node, pin, |_| Ok::<_, ()>(()))
                        .unwrap(),
                    parent: measure_node_reference(document, graph, node, |_| Ok::<_, ()>(()))
                        .unwrap(),
                    document_json_bytes: count_json(&document).unwrap(),
                    ..Default::default()
                };
                aggregate
                    .add_batch(
                        1,
                        port.id.len() as u64,
                        port.label.len() as u64,
                        PinTypeSchema::for_type(ty),
                        direction,
                        refs,
                    )
                    .unwrap();
                let source = PinRowSource {
                    document,
                    graph,
                    node,
                    pin,
                    enabled: index % 3 == 0,
                    port: &port,
                    connections: PinConnections::None,
                    schema,
                };
                let row = measure_pin_row(&source, |_| Ok::<_, ()>(()))
                    .unwrap()
                    .metrics();
                native = add(native, row.native_bytes).unwrap();
                compact = add(compact, row.compact_bytes).unwrap();
            }
            let upper = schema.aggregate_upper(&aggregate).unwrap();
            assert_eq!(upper.native_bytes, native);
            assert!(upper.compact_bytes >= compact);
        });
    }
    #[test]
    fn reservation_rejection_precedes_measurement_and_owning_emit() {
        with_schema(|schema| {
            let (document, graph, node, pin) = context();
            let port =
                PinDefinition::new("foreign_field", "", PinType::Boolean, PinDirection::Input);
            let source = PinRowSource {
                document,
                graph,
                node,
                pin,
                enabled: true,
                port: &port,
                connections: PinConnections::None,
                schema,
            };
            assert!(matches!(
                measure_pin_row(&source, |_| Err("blocked scan")),
                Err(RowBuildError::Reservation("blocked scan"))
            ));
            let measured = measure_pin_row(&source, |_| Ok::<_, ()>(())).unwrap();
            assert!(matches!(
                materialize_pin_row(measured, |_| Err("blocked allocation")),
                Err(RowBuildError::Reservation("blocked allocation"))
            ));
        });
    }
    #[test]
    fn borrowed_editor_connection_source_preserves_actual_edge_order() {
        with_schema(|schema| {
            let (document, graph, _, _) = context();
            let mut editor = BlueprintEditor::new();
            let node = editor.add_node(crate::NodeTemplate::Float, math::Vec2::ZERO);
            let a = editor.add_node(crate::NodeTemplate::FormatText, math::Vec2::new(300., 0.));
            let b = editor.add_node(crate::NodeTemplate::FormatText, math::Vec2::new(300., 200.));
            editor.connect(node, 0, b, 1).unwrap();
            editor.connect(node, 0, a, 1).unwrap();
            let visual = editor.node(node).unwrap();
            let pin = visual.pin_id(0).unwrap();
            let port = visual.pin(0).unwrap();
            let targets = [
                PinTarget {
                    node: b,
                    pin: editor.node(b).unwrap().pin_id(1).unwrap(),
                },
                PinTarget {
                    node: a,
                    pin: editor.node(a).unwrap().pin_id(1).unwrap(),
                },
            ];
            let source = PinRowSource {
                document,
                graph,
                node,
                pin,
                enabled: true,
                port,
                connections: PinConnections::Editor {
                    editor: &editor,
                    node,
                    index: 0,
                },
                schema,
            };
            let measured = measure_pin_row(&source, |_| Ok::<_, ()>(())).unwrap();
            let actual = materialize_pin_row(measured, |_| Ok::<_, ()>(())).unwrap();
            assert_eq!(
                actual,
                old_snapshot(document, graph, node, pin, true, port, &targets)
            );
        });
    }
    #[test]
    fn action_labels_and_descriptions_are_measured_from_supplied_schema() {
        let label = "外部动作\n\u{0}\"".repeat(80);
        let mut connect = actions::raw_action_source("blueprint.pin_connect").unwrap();
        connect.label = &label;
        connect.description = Some(&label);
        let ops = [
            OperationSource {
                target_kinds: &[],
                action: connect,
            },
            OperationSource {
                target_kinds: &[],
                action: actions::raw_action_source("blueprint.pin_disconnect").unwrap(),
            },
        ];
        let segments = [&ops[..]];
        let actions = ActionSchemaSource {
            flavor: ActionSchemaFlavor::Custom,
            identity: SchemaSourceIdentity {
                namespace: "qa.foreign.pin.actions",
                generation: 2,
                schema: 1,
                rules: 1,
            },
            domain: "cell.blueprint",
            segments: &segments,
        };
        let schema = prepare_pin_row_schema(&actions, &crate::schema_environment::layout, |_| {
            Ok::<_, ()>(())
        })
        .unwrap();
        let (document, graph, node, pin) = context();
        let port = PinDefinition::new("field", "", PinType::Handle, PinDirection::Output);
        let source = PinRowSource {
            document,
            graph,
            node,
            pin,
            enabled: true,
            port: &port,
            connections: PinConnections::None,
            schema: &schema,
        };
        let measured = measure_pin_row(&source, |_| Ok::<_, ()>(())).unwrap();
        let metrics = measured.metrics();
        let actual = materialize_pin_row(measured, |_| Ok::<_, ()>(())).unwrap();
        assert_eq!(actual.affordances[0].label, label);
        assert_eq!(
            actual.affordances[0].description.as_deref(),
            Some(label.as_str())
        );
        assert_eq!(
            metrics.compact_bytes,
            serde_json::to_vec(&actual).unwrap().len() as u64
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn borrowed_pin_measurement_is_allocation_free_and_emit_peak_is_prepaid() {
        use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::{
            measured, measured_peak_bytes,
        };
        with_schema(|schema| {
            let (document, graph, node, pin) = context();
            let port = PinDefinition {
                id: Cow::Owned("u".repeat(256)),
                label: Cow::Owned("长标签\n\u{0}\"\\".repeat(19)),
                data_type: PinType::Resource,
                direction: PinDirection::Output,
                port: None,
            };
            let source = PinRowSource {
                document,
                graph,
                node,
                pin,
                enabled: true,
                port: &port,
                connections: PinConnections::None,
                schema,
            };
            let (measured_row, allocations) =
                measured(|| measure_pin_row(&source, |_| Ok::<_, ()>(())));
            assert_eq!(allocations, 0, "measurement cannot emit String/Value/Ref");
            let measured_row = measured_row.unwrap();
            let metrics = measured_row.metrics();
            let (row, peak, allocated) = measured_peak_bytes(|| {
                materialize_pin_row(measured_row, |_| Ok::<_, ()>(())).unwrap()
            });
            assert!(
                metrics.native_bytes >= peak as u64,
                "peak={peak} bound={metrics:?}"
            );
            assert!(
                metrics.materialize_upper().unwrap().staged_bytes >= allocated as u64,
                "allocated={allocated} bound={metrics:?}"
            );
            assert_eq!(
                metrics.compact_bytes,
                serde_json::to_vec(&row).unwrap().len() as u64
            );
            println!(
                "PIN_ROW_ACTUAL peak={peak} allocated={allocated} native_upper={} compact={}",
                metrics.native_bytes, metrics.compact_bytes
            );
        });
    }
}
