//! 节点与库创建轮廓（`CreateProfile`/`CreateProfiles`）及度量构造逻辑。

use super::*;

#[derive(Clone, Copy)]
pub(in super::super) struct CreateProfile {
    pub(super) witness: BlueprintDefinitionWitnessShape,
    pub(super) node: u64,
    pub(super) family: u64,
    #[cfg(test)]
    pub(super) raw_family: u64,
    pub(super) node_row: u64,
    pub(super) pin_row: u64,
    pub(super) pins: usize,
    pub(super) wire: u64,
}

pub(in super::super) fn library_creation_measure_work(text: usize) -> Result<u64, ProjectCommandError> {
    sum(&[
        (size_of::<NodeData>() + 3 * size_of::<crate::node_row_schema_plan::RawJsonShape>()) as u64
            * 32,
        (text as u64)
            .checked_mul(32)
            .ok_or_else(|| invalid("creation source text overflow"))?,
    ])
}
/// Numeric creation facts from the actual retained callable. No Pin/node body
/// is retained here. The generic owning visitor supplies property/record shape.
#[derive(Clone, Copy)]
pub(in super::super) struct LibraryCreationMetrics {
    pub(super) shape: blueprint_definition::SignatureShape,
    pub(super) row: crate::node_row_schema_plan::RawNodeRowShape,
    pub(super) node_native: u64,
}
impl LibraryCreationMetrics {
    pub(in super::super) fn from_source(
        import: crate::LibraryImportId,
        spec: &crate::function_library::CallableSpec,
        property: blueprint_definition::LibraryCallProperty,
        shape: blueprint_definition::SignatureShape,
    ) -> Result<Self, ProjectCommandError> {
        let id = NodeId::from_raw(import.into_raw());
        let node = NodeData {
            id,
            template: NodeTemplate::LibraryCall,
            title: spec.name.clone(),
            enabled: true,
            property: NodeProperty::LibraryCall(property),
            format_text_arguments: 1,
            pins: Vec::new(),
            dynamic_pins: Vec::new(),
        };
        let row = crate::node_row_schema_plan::RawNodeRowShape {
            template: node.template,
            title_utf8: spec.name.len() as u64,
            property: schema_raw_shape(&node.property)?,
            record: schema_raw_shape(&node)?,
            dynamic_pins: shape.pins,
            persistent_pins: shape.pins,
            record_sequence: false,
            property_sequence: false,
        };
        Ok(Self {
            shape,
            row,
            node_native: native(&node, true)?,
        })
    }
    pub(in super::super) fn maximum(mut self, rhs: Self) -> Self {
        macro_rules! max_shape {($($f:ident),*)=>{$(self.shape.$f=self.shape.$f.max(rhs.shape.$f);)*};}
        max_shape!(inputs, outputs, id_bytes, label_bytes, generated_work);
        self.shape.pins = self.shape.inputs.saturating_add(self.shape.outputs);
        self.row.title_utf8 = self.row.title_utf8.max(rhs.row.title_utf8);
        fn maximum(
            a: &mut crate::node_row_schema_plan::RawJsonShape,
            b: crate::node_row_schema_plan::RawJsonShape,
        ) {
            macro_rules! max {($($f:ident),*)=>{$(a.$f=a.$f.max(b.$f);)*};}
            max!(
                decoded_string_bytes,
                strings,
                scalars,
                values,
                entries,
                items,
                containers
            );
        }
        maximum(&mut self.row.property, rhs.row.property);
        maximum(&mut self.row.record, rhs.row.record);
        self.row.dynamic_pins = self.shape.pins;
        self.row.persistent_pins = self.shape.pins;
        self.node_native = self.node_native.max(rhs.node_native);
        self
    }
}
/// Upper structure from the same allocation-free owning serializer. Scalar and
/// container totals intentionally include all values, so enum tag wrappers and
/// omitted/default fields remain covered without parsing or a JSON allocation.
pub(crate) fn schema_raw_shape<T: ?Sized + Serialize>(
    source: &T,
) -> Result<crate::node_row_schema_plan::RawJsonShape, ProjectCommandError> {
    let s = json_owning::measure(source)?;
    Ok(crate::node_row_schema_plan::RawJsonShape {
        decoded_string_bytes: s.string_bytes,
        strings: s.strings,
        scalars: s.values,
        values: sum(&[s.values, s.strings, s.objects])?,
        entries: s.entries,
        items: s.list_elements,
        containers: sum(&[s.values, s.objects])?,
    })
}
pub(super) fn newborn_rows(
    state: &Working,
    mut row: crate::node_row_schema_plan::RawNodeRowShape,
    shape: blueprint_definition::SignatureShape,
) -> Result<
    (
        crate::node_row_schema_plan::RawNodeRowShape,
        crate::node_row_schema_plan::RawRowAggregate,
        crate::pin_row_source::PinRowMetrics,
    ),
    ProjectCommandError,
> {
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("birth schema source absent"))?;
    row.record
        .merge(
            environment
                .pin_definition_schema()
                .raw_shape_upper(shape.pins, shape.id_bytes, shape.label_bytes)
                .map_err(invalid)?,
        )
        .map_err(invalid)?;
    // One actual persistent PinId string per signature member; raw collection
    // slots are reflected before folding the unique NodeRow schema.
    row.record.decoded_string_bytes = sum(&[
        row.record.decoded_string_bytes,
        shape
            .pins
            .checked_mul(64)
            .ok_or_else(|| invalid("Pin ID width overflow"))?,
    ])?;
    row.record.strings = sum(&[row.record.strings, shape.pins])?;
    row.record.values = sum(&[row.record.values, shape.pins])?;
    row.record.items = sum(&[row.record.items, shape.pins])?;
    let mut rows = crate::node_row_schema_plan::RawRowAggregate::default();
    environment
        .record_schemas()
        .fold(row, &mut rows, |_| Ok::<_, ProjectCommandError>(()))
        .map_err(super::node_projection_metrics::row_error)?;
    let (node_ref, pin_ref, document_width) = property_growth::context(state)?;
    let pins = environment
        .pin_schema()
        .signature_direction_upper(
            shape.pins,
            shape.inputs,
            shape.outputs,
            shape.id_bytes,
            sum(&[shape.label_bytes, shape.id_bytes])?,
            node_ref,
            pin_ref,
            document_width,
        )
        .map_err(invalid)?;
    Ok((row, rows, pins))
}

pub(super) fn library_create_profile(
    state: &Working,
) -> Result<
    Option<(
        CreateProfile,
        cell_project::ProjectDomainTypedActionUpperBound,
    )>,
    ProjectCommandError,
> {
    let Some(metric) = state
        .signature_metrics
        .as_ref()
        .and_then(|s| s.library_creation_profile())
    else {
        return Ok(None);
    };
    library_profile_from_metrics(state, *metric).map(Some)
}
pub(super) fn library_profile_from_metrics(
    state: &Working,
    metric: LibraryCreationMetrics,
) -> Result<
    (
        CreateProfile,
        cell_project::ProjectDomainTypedActionUpperBound,
    ),
    ProjectCommandError,
> {
    let environment = state
        .base
        .environment
        .as_ref()
        .ok_or_else(|| invalid("creation row environment missing"))?;
    let shape = metric.shape;
    let (row, rows, pins) = newborn_rows(state, metric.row, shape)?;
    let definitions = environment
        .pin_definition_schema()
        .author_upper(shape.pins, shape.id_bytes, shape.label_bytes)
        .map_err(invalid)?;
    let node = sum(&[
        metric.node_native,
        definitions,
        shape
            .pins
            .checked_mul((4 * size_of::<BlueprintPinId>() + 128) as u64)
            .ok_or_else(|| invalid("creation Pin allocation overflow"))?,
    ])?;
    let family = sum(&[
        creation_profiles::family_header(
            usize::try_from(shape.pins).map_err(|_| invalid("creation Pin count width"))? + 1,
        )?,
        rows.native,
        pins.native_bytes,
    ])?;
    let source = state
        .signature_metrics
        .as_ref()
        .ok_or_else(|| invalid("creation source lookup missing"))?;
    let lookup = source.library_lookup_upper(
        usize::try_from(metric.row.property.decoded_string_bytes)
            .map_err(|_| invalid("creation lookup text width"))?,
    )?;
    let cost = cell_project::ProjectDomainTypedActionUpperBound {
        // One owning row metric and the complete node/Pin family projection;
        // paired Diff clones/serialization stay in the existing family/wire item.
        work_units: sum(&[
            rows.measurement_work
                .checked_mul(2)
                .ok_or_else(|| invalid("creation row work overflow"))?,
            rows.materialize_work,
            pins.work_units
                .checked_mul(2)
                .ok_or_else(|| invalid("creation Pin row work overflow"))?,
            lookup
                .0
                .checked_mul(8)
                .ok_or_else(|| invalid("creation lookup work overflow"))?,
            shape
                .generated_work
                .checked_mul(4)
                .ok_or_else(|| invalid("creation signature work overflow"))?,
        ])?,
        staged_bytes: sum(&[
            rows.measurement_stage
                .checked_mul(2)
                .ok_or_else(|| invalid("creation row scratch overflow"))?,
            rows.materialize_stage,
            pins.temporary_bytes
                .checked_mul(2)
                .ok_or_else(|| invalid("creation Pin scratch overflow"))?,
        ])?,
        resident_bytes: 0,
    };
    Ok((
        CreateProfile {
            witness: BlueprintDefinitionWitnessShape {
                records: 1,
                compact_bytes: rows.record_canonical,
                objects: row.record.containers,
                fields: row.record.entries,
                arrays: row.record.containers,
                items: row.record.items,
                strings: sum(&[row.record.strings, row.record.entries])?,
            },
            node,
            family,
            #[cfg(test)]
            raw_family: family,
            node_row: rows.native.max(rows.compact),
            pin_row: pins.native_bytes.max(pins.compact_bytes),
            pins: usize::try_from(shape.pins).map_err(|_| invalid("creation Pin width"))?,
            wire: sum(&[rows.record_canonical, 256])?,
        },
        cost,
    ))
}

/// Program-only profile owner. The Base field becomes one nullable Box word
/// rather than a BTreeMap header: non-Program roots have no extra allocation or
/// header growth. There remains one existing profile map, not a second index.
#[derive(Default)]
pub(in super::super) struct CreateProfiles(pub(super) Option<Box<ProgramProfiles>>);
pub(super) struct ProgramProfiles {
    pub(super) profiles: Arc<BTreeMap<String, CreateProfile>>,
    #[allow(dead_code)] // 保留完整内存布局尺寸静态断言
    pub(super) resolution: type_resolution_cost::TypeResolutionMetrics,
    #[allow(dead_code)] // 保留完整内存布局尺寸静态断言
    pub(super) scope: property_scope_budget::ScopeShape,
}
impl CreateProfiles {
    pub(in super::super) fn sequence_profile(
        &self,
        kind: &str,
    ) -> Option<(BlueprintDefinitionWitnessShape, u64, usize)> {
        let p = self.get(kind)?;
        Some((p.witness, p.family, p.pins))
    }
}
impl std::ops::Deref for CreateProfiles {
    type Target = BTreeMap<String, CreateProfile>;
    fn deref(&self) -> &Self::Target {
        static EMPTY: BTreeMap<String, CreateProfile> = BTreeMap::new();
        self.0
            .as_ref()
            .map_or(&EMPTY, |profiles| &profiles.profiles)
    }
}
const _: () = {
    assert!(size_of::<CreateProfiles>() == size_of::<usize>());
    assert!(size_of::<CreateProfiles>() <= size_of::<BTreeMap<String, CreateProfile>>());
    assert!(
        std::mem::align_of::<CreateProfiles>()
            <= std::mem::align_of::<BTreeMap<String, CreateProfile>>()
    );
    assert!(size_of::<type_resolution_cost::TypeResolutionMetrics>() == 5 * size_of::<u64>());
    let fields = size_of::<Arc<BTreeMap<String, CreateProfile>>>()
        + size_of::<type_resolution_cost::TypeResolutionMetrics>()
        + size_of::<property_scope_budget::ScopeShape>();
    assert!(size_of::<property_scope_budget::ScopeShape>() == 4 * size_of::<u64>());
    let alignment = std::mem::align_of::<ProgramProfiles>();
    assert!(size_of::<ProgramProfiles>() == fields.div_ceil(alignment) * alignment);
};
pub(super) fn program_profiles_shallow() -> Result<u64, ProjectCommandError> {
    size_of::<ProgramProfiles>()
        .checked_add(std::mem::align_of::<ProgramProfiles>() - 1)
        .and_then(|n| n.checked_add(64))
        .map(|n| n as u64)
        .ok_or_else(|| invalid("Program profile Box bound overflow"))
}
// Actual creation profile storage, measured from the prepared declaration
// provider. Construction traversal is prepaid by the projection schema source.
pub(super) fn profile_storage_upper(
    _registry: &BlueprintNodeRegistry,
) -> Result<cell_project::ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let bytes = program_profiles_shallow()?;
    Ok(cell_project::ProjectDomainWorkingStateOpenUpperBound {
        work_units: bytes,
        staged_bytes: bytes,
        resident_bytes: bytes,
    })
}
pub(in super::super) fn create_profiles(
    _asset: AssetId,
    definition: &BlueprintDefinition,
    environment: &domain_environment::PreparedEnvironment,
    resolution: type_resolution_cost::TypeResolutionMetrics,
) -> Result<CreateProfiles, ProjectCommandError> {
    let profiles = environment.creation_profiles();
    Ok(CreateProfiles(Some(Box::new(ProgramProfiles {
        profiles,
        resolution,
        scope: property_scope_budget::ScopeShape::build(definition)?,
    }))))
}
// Fee lookup only. This nonallocating parser does NOT authorize an identity;
// the owning reducer later validates the complete Ref including owner/Definition.
