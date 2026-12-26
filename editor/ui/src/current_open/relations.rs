//! Opening-only Slot and Plot consumers. Their native rows and reverse lookup
//! indexes are independent of the Definition's one-time construction.
use super::*;
use serde_json::value::RawValue;
type Open = ProjectDomainWorkingStateOpenUpperBound;
#[derive(Deserialize)]
struct Attachment<'a> {
    #[serde(borrow)]
    slot: &'a RawValue,
    #[serde(borrow)]
    source: &'a RawValue,
}
#[derive(Deserialize)]
struct SlotFields<'a> {
    #[serde(borrow, default)]
    initial_values: Option<&'a RawValue>,
    #[serde(borrow, default)]
    resources: Option<&'a RawValue>,
    #[serde(borrow, default)]
    targets: Option<&'a RawValue>,
}
#[derive(Deserialize)]
struct Source<'a> {
    #[serde(borrow, default)]
    definition: Option<&'a RawValue>,
}
#[derive(Deserialize, Default)]
struct Counts<'a> {
    #[serde(borrow, default)]
    bindings: Option<&'a RawValue>,
    #[serde(borrow, default)]
    variables: Option<&'a RawValue>,
    #[serde(borrow, default)]
    handlers: Option<&'a RawValue>,
    #[serde(borrow, default)]
    interfaces: Option<&'a RawValue>,
    #[serde(borrow, default)]
    events: Option<&'a RawValue>,
}
fn layout(raw: Option<&RawValue>) -> Result<JsonLayout, ProjectCommandError> {
    raw.map(|v| JsonLayout::count(v.get().as_bytes()))
        .transpose()
        .map(Option::unwrap_or_default)
}
fn rect(s: JsonLayout) -> blueprint_editor::BlueprintDefinitionWitnessShape {
    blueprint_editor::BlueprintDefinitionWitnessShape {
        records: 1,
        compact_bytes: s.bytes,
        fields: s.fields,
        objects: s.objects,
        arrays: s.arrays,
        items: s.items,
        strings: s.strings,
    }
}
pub(super) struct Ownership<'a> {
    pub definition: Option<&'a [u8]>,
    pub opening: Open,
    pub validation: Fee,
    pub validation_peak: u64,
}
pub(super) fn cost<'a>(
    header: &Header<'a>,
    nodes: u64,
    passes: u64,
    b: &mut dyn ProjectDomainPreparationBudget,
) -> Result<Ownership<'a>, ProjectCommandError> {
    let mut q = Ownership {
        definition: None,
        opening: Open {
            work_units: 0,
            staged_bytes: 0,
            resident_bytes: 0,
        },
        validation: Fee::default(),
        validation_peak: 0,
    };
    let plots = layout(header.plot_curves)?;
    let prop_bindings = layout(header.property_bindings)?;
    let public = layout(header.public_slots)?;
    let plot_count = plots.top_items;
    let binding_count = prop_bindings.top_items;
    let mut params = 0u64;
    if let Some(raw) = header.plot_curves {
        // One borrowed RawValue per series. The parameter map may be empty
        // even on a wide project; only its own fields drive reverse indexes.
        let cap =
            plot_count * (size_of::<&RawValue>() as u64 * 4 + 32) + 4 * plots.max_escape + 512;
        b.reserve(plots.bytes * 3 + cap, cap, cap)?;
        let rows: Vec<&RawValue> = serde_json::from_str(raw.get()).map_err(adapter_error)?;
        #[derive(Deserialize)]
        struct Curve<'a> {
            #[serde(borrow)]
            parameters: &'a RawValue,
        }
        for row in rows {
            let curve: Curve<'_> = serde_json::from_str(row.get()).map_err(adapter_error)?;
            params += layout(Some(curve.parameters))?.top_fields;
        }
    }
    let curve_paths = crate::owning_working::UiOwningWorking::opening_curve_paths(
        plot_count as usize,
        params as usize,
    )?;
    let binding_paths =
        crate::owning_working::UiOwningWorking::opening_binding_paths(binding_count as usize)?;
    let owned = checked(&[
        plots.parser(plot_count)?,
        prop_bindings.parser(binding_count)?,
    ])?;
    q.opening.work_units = checked(&[
        curve_paths.staged_shallow_bytes,
        binding_paths.staged_shallow_bytes,
        owned * 2,
    ])?;
    q.opening.staged_bytes = checked(&[
        curve_paths.staged_shallow_bytes,
        binding_paths.staged_shallow_bytes,
        owned,
    ])?;
    // Stable series/bindings, target+function and each linked variable have at most
    // two levels of fixed-width tree records, plus the owned curve/binding value.
    let rows = (plot_count + binding_count) * 6 + params * 2;
    q.opening.resident_bytes = checked(&[
        owned,
        rows * (11 * size_of::<cell_ui::plot::PlotSeriesId>() + 256) as u64,
    ])?;
    let public_rows = public.top_fields;
    q.validation.work_units = checked(&[
        public.bytes,
        public_rows * (nodes.max(1).ilog2() as u64 + 1) * 256,
        plots.bytes,
        prop_bindings.bytes,
    ])?;
    q.validation.staged_bytes = checked(&[public.parser(public_rows)?, owned])?;
    q.validation_peak = q.validation.staged_bytes;
    if let Some(raw) = header.attachment {
        let a: Attachment<'_> = serde_json::from_str(raw.get()).map_err(adapter_error)?;
        let slot: SlotFields<'_> = serde_json::from_str(a.slot.get()).map_err(adapter_error)?;
        let source: Source<'_> = serde_json::from_str(a.source.get()).map_err(adapter_error)?;
        let def = source
            .definition
            .filter(|v| v.get().as_bytes().first() == Some(&b'{'));
        q.definition = def.map(|d| d.get().as_bytes());
        let c: Counts<'_> = def
            .map(|d| serde_json::from_str(d.get()).map_err(adapter_error))
            .transpose()?
            .unwrap_or_default();
        let initial = layout(slot.initial_values)?.top_fields;
        let resources = layout(slot.resources)?.top_fields;
        let targets = layout(slot.targets)?.top_fields;
        let shape = layout(Some(a.slot))?;
        let upper = blueprint_editor::attachment_working::AttachmentWorking::<
            crate::behavior::UiBehaviorTarget,
        >::slot_opening_upper(initial, resources, targets, rect(shape))?;
        let variables = layout(c.variables)?.top_items;
        let bindings = layout(c.bindings)?.top_items;
        let events = layout(c.events)?.top_items;
        let handlers = layout(c.handlers)?.top_items;
        let interfaces = layout(c.interfaces)?.top_items;
        // Two unresolved/resolved Slot passes. Both search the actual
        // declaration vectors. Plot's complete validator builds its numeric
        // variable set per curve and walks the selected signature.
        let comparisons = 2 * ((targets + resources) * bindings + initial * (variables + bindings))
            + handlers * events
            + plot_count * (variables + interfaces)
            + params * 257;
        let host = crate::behavior::max_event_schema_native();
        let callbacks = checked(&[
            (handlers + resources + targets) * (host + 512),
            shape.parser(initial + resources + targets)?,
        ])?;
        let set_bytes = plot_count
            * variables
            * (size_of::<blueprint_definition::VariableId>() as u64 * 3 + 128);
        q.validation.work_units = checked(&[
            q.validation.work_units,
            comparisons * 64,
            callbacks * 2,
            set_bytes,
        ])?;
        q.validation.staged_bytes = checked(&[q.validation.staged_bytes, callbacks, set_bytes])?;
        q.validation_peak = q.validation_peak.max(
            callbacks
                + if plot_count == 0 {
                    0
                } else {
                    set_bytes / plot_count
                },
        );
        q.opening.work_units = checked(&[q.opening.work_units, upper.work_units])?;
        q.opening.staged_bytes = checked(&[q.opening.staged_bytes, upper.staged_bytes])?;
        q.opening.resident_bytes = checked(&[q.opening.resident_bytes, upper.resident_bytes])?;
    }
    q.validation.work_units = q
        .validation
        .work_units
        .checked_mul(passes)
        .ok_or_else(overflow)?;
    q.validation.staged_bytes = q
        .validation
        .staged_bytes
        .checked_mul(passes)
        .ok_or_else(overflow)?;
    Ok(q)
}

/// Count only the constructor subtrees before deserializing their typed
/// resource payloads. These records can contain larger native elements than
/// an ordinary string-valued widget attribute; a long unrelated Label string
/// contributes no constructor items or maps.
pub(super) fn constructor_parse(
    raw: &[u8],
    wire: JsonLayout,
    nodes: u64,
    b: &mut dyn ProjectDomainPreparationBudget,
) -> Result<u64, ProjectCommandError> {
    #[derive(Deserialize)]
    struct Row<'a> {
        #[serde(borrow)]
        content: &'a RawValue,
    }
    #[derive(Deserialize)]
    struct Head<'a> {
        #[serde(borrow, default)]
        properties: Option<&'a RawValue>,
    }
    let pointers = 4 * nodes * size_of::<Row>() as u64 + 4 * wire.max_escape + 512;
    b.reserve(3 * wire.bytes + pointers, pointers, pointers)?;
    let heads: Vec<Row<'_>> = serde_json::from_slice(raw).map_err(adapter_error)?;
    let mut sum = 0;
    let item = [
        size_of::<crate::resource_instance::UiConstructorProperty>(),
        size_of::<blueprint_definition::LibraryImport>(),
        size_of::<blueprint_definition::function_library::CallableSpec>(),
        size_of::<blueprint_definition::function_library::ExactCallableRef>(),
        size_of::<blueprint_definition::TypeDeclaration>(),
        size_of::<blueprint_definition::AuthorValue>(),
    ]
    .into_iter()
    .max()
    .expect("closed constructor families") as u64;
    for row in heads {
        let head: Head<'_> = serde_json::from_str(row.content.get()).map_err(adapter_error)?;
        if let Some(properties) = head.properties {
            let s = layout(Some(properties))?;
            let maps = s.objects.min(s.fields) + s.fields / 5;
            let bytes = checked(&[
                maps * (11 * (size_of::<blueprint_definition::FieldId>() as u64 + item)
                    + 12 * size_of::<usize>() as u64
                    + 256),
                4 * item * (s.items + s.arrays),
                2 * s.string_bytes + 64 * s.strings,
            ])?;
            sum = checked(&[sum, bytes])?;
        }
    }
    Ok(sum)
}
