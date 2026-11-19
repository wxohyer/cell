//! Owning costs of local author discovery, independent of edit/history fees.
//! The Blueprint component owns its schema and validated catalog; UI owns
//! materialization of widget heads, the attachment, public ABI and Plot.
use super::*;
use blueprint_editor::BlueprintDefinitionWitnessShape as Shape;
use cell_project::{
    ProjectDomainPreparationBudget as Budget, ProjectDomainTypedActionUpperBound as Peak,
};
use cell_semantics::{SemanticQuery, SemanticSnapshot, SemanticValue as V};
use std::mem::size_of;
fn overflow() -> ProjectCommandError {
    budget("current query cost overflow")
}
fn add(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_add(b).ok_or_else(overflow)
}
fn mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b).ok_or_else(overflow)
}
pub(super) fn invalid_scope() -> ProjectCommandError {
    ProjectCommandError::new(
        cell_project::ProjectErrorCode::InvalidTarget,
        "behavior owner is not in this asset",
    )
}
pub(super) fn owner_matches(query: &SemanticQuery) -> bool {
    query.kinds.is_empty() || query.kinds.contains("behavior.owner")
}

/// The public query can serialize a row once to measure its boundary and
/// again in the full page. Count geometric Vec growth and the final retained
/// buffer separately. Canonicalization/pruning walks the typed keys/values.
fn publish(allocator: &mut dyn Budget, shape: Shape, rows: u64) -> Result<(), ProjectCommandError> {
    let mut slots = add(shape.items, shape.fields)?;
    slots = add(slots, add(shape.arrays, shape.objects)?)?;
    let traversal = add(shape.compact_bytes, mul(slots, 64)?)?;
    let n = rows.max(1);
    let sorting = mul(traversal, u64::from(n.ilog2()) + 1)?;
    let buffers = add(mul(shape.compact_bytes, 8)?, mul(rows, 128)?)?;
    allocator.reserve(
        add(sorting, buffers)?,
        buffers,
        add(mul(shape.compact_bytes, 2)?, 128)?,
    )
}
fn host(
    root: &UiOwningWorking,
    budget: &mut dyn Budget,
    attached: bool,
) -> Result<(), ProjectCommandError> {
    // This charge belongs to the actual catalog held by this exact immutable
    // root. Missing environment cannot silently fall back to a new builtin
    // declaration registry during a current-author read.
    let (inventory, shape) = root.environment.host_inventory_metrics()?;
    budget.reserve(
        inventory.work_units,
        inventory.staged_bytes,
        inventory.resident_bytes,
    )?;
    let (actions, action_shape) = root.environment.host_owner_affordance_metrics(attached)?;
    budget.reserve(
        actions.work_units,
        actions.staged_bytes,
        actions.resident_bytes,
    )?;
    let mut row = shape.checked_add(action_shape)?;
    // Fixed owner metadata: complete ref, state, two readonly properties
    // and at most one dynamic omission diagnostic under the existing policy.
    let headers = (11
        * (size_of::<cell_semantics::SemanticName>()
            + size_of::<cell_semantics::SemanticProperty>())
        + 12 * size_of::<usize>()
        + 256) as u64;
    let fixed = 2 * headers + 3 * size_of::<cell_semantics::SemanticNode>() as u64 + 2048;
    budget.reserve(fixed * 2, fixed, fixed)?;
    row.compact_bytes = add(row.compact_bytes, 1024)?;
    row.fields = add(row.fields, 16)?;
    publish(budget, row, 1)
}
pub(super) fn append_empty_owner(
    root: &UiOwningWorking,
    revision: u64,
    output: &mut SemanticSnapshot,
    budget: &mut dyn Budget,
) -> Result<(), ProjectCommandError> {
    host(root, budget, false)?;
    let mut behavior = blueprint_editor::attachment_authoring::shared_attachment_snapshot(
        root.asset.into_raw(),
        revision,
        None,
        None,
        &crate::behavior::UiBehaviorHost {
            asset: Some(root.asset),
            document: root,
        },
    )?;
    blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut behavior);
    output.nodes.extend(behavior.nodes);
    Ok(())
}

/// A JSON object is lowered as a list of key/value pairs in json_semantic.
/// The Blueprint signature projection can instead produce SemanticValue maps.
/// Account for both layouts with actual map/field/list/string counts, not a
/// ratio on the complete UI document (which could include unrelated graphs).
fn value_bytes(s: Shape) -> Result<u64, ProjectCommandError> {
    let maps = mul(
        add(s.objects.min(s.fields), s.fields / 5)?,
        (11 * (size_of::<cell_semantics::SemanticName>() + size_of::<V>())
            + 12 * size_of::<usize>()
            + 256) as u64,
    )?;
    let lists = mul(
        4 * size_of::<V>() as u64,
        add(add(s.items, s.arrays)?, mul(3, s.fields)?)?,
    )?;
    add(
        add(maps, lists)?,
        add(mul(s.strings, 64)?, mul(s.compact_bytes, 2)?)?,
    )
}
fn materialized_value(
    b: &mut dyn Budget,
    s: Shape,
    copies: u64,
) -> Result<(), ProjectCommandError> {
    let heap = value_bytes(s)?;
    let stage = mul(heap, copies)?;
    b.reserve(add(stage, mul(s.compact_bytes, copies)?)?, stage, stage)
}

pub(super) fn complete_layout(
    root: &UiOwningWorking,
    b: &mut dyn Budget,
) -> Result<LayoutDocument, ProjectCommandError> {
    let count = root.live_nodes as u64;
    // Admit the immutable member/curve scans before measuring heads. Even a
    // fully filtered page belongs to the original complete discovery result.
    let visits = root.nodes.len() as u64
        + root.curves.record_count() as u64
        + root.base.public_slots.len() as u64
        + 1;
    b.reserve(
        mul(visits, 128 * (root.nodes.height() + 2) as u64)?,
        512,
        512,
    )?;
    let mut shell = root.base.title.len() as u64
        + root.stylesheet().len() as u64
        + size_of::<LayoutDocument>() as u64
        + 256;
    let mut widgets = Peak {
        work_units: 0,
        staged_bytes: 0,
        resident_bytes: 0,
    };
    let mut widget_live = 0;
    let mut plots = 0;
    root.nodes.try_visit_borrowed(|id, _| {
        if let Some(n) = root.raw_node(*id) {
            shell = add(
                shell,
                root.tree
                    .shell_native_upper(*id)
                    .ok_or_else(|| invalid("missing current UI row"))?,
            )?;
            let edge_slots = if root.tree.degree(*id) == 0 {
                0
            } else {
                4 * root.tree.degree(*id) as u64 + 4
            };
            shell = add(
                shell,
                mul(edge_slots, size_of::<cell_ui::ChildLink>() as u64)?,
            )?;
            let (row, returned) = rich_widget(root, n)?;
            widgets.work_units = add(widgets.work_units, row.work_units)?;
            widgets.staged_bytes = add(widgets.staged_bytes, row.staged_bytes)?;
            widgets.resident_bytes = widgets
                .resident_bytes
                .max(add(widget_live, row.resident_bytes)?);
            widget_live = add(widget_live, returned)?;
            plots += u64::from(n.tag == "Plot");
        }
        Ok::<_, ProjectCommandError>(())
    })?;
    let trees = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
    shell = add(
        shell,
        mul(
            trees,
            (11 * (size_of::<UiNodeId>() + size_of::<UiLayoutNode>())
                + 12 * size_of::<usize>()
                + 256) as u64,
        )?,
    )?;
    shell = add(shell, root.curves.retained_upper().ok_or_else(overflow)?)?;
    for slot in root.base.public_slots.values() {
        shell = add(shell, slot.name.len() as u64 + 1024)?;
    }
    let slot = root
        .attachment
        .as_ref()
        .map_or(0, AttachmentRoot::slot_retained_upper);
    shell = add(shell, slot)?;
    b.reserve(
        add(2 * shell, widgets.work_units)?,
        add(shell, widgets.staged_bytes)?,
        add(shell, widgets.resident_bytes)?,
    )?;
    host(root, b, root.attachment.is_some())?;
    let mut bp_rows = 0;
    let mut bp_native = 0;
    let mut bp_compact = 0;
    if let Some(def) = root.definition() {
        let quote = def.full_query_definition_upper(b)?;
        b.reserve(
            quote.build.work_units,
            quote.build.staged_bytes,
            quote.build.resident_bytes,
        )?;
        bp_rows = quote.rows;
        bp_native = quote.semantic_native;
        bp_compact = quote.semantic_compact;
        // The component build covers its materialized Definition and inline
        // clone. The additional EmbeddedBehavior Slot belongs to this host.
        let copied = slot;
        b.reserve(2 * copied, copied, copied)?;
        // shared_attachment_snapshot emits the full attachment record text
        // before query pruning. Both raw and bounded metadata are visited.
        let attachment = mul(
            2,
            add(
                root.attachment.as_ref().unwrap().slot_encoded_upper(),
                def.attachment_encoded_upper().ok_or_else(overflow)? as u64,
            )?,
        )?;
        b.reserve(4 * attachment, 4 * attachment, 2 * attachment)?;
    }
    let doc = root.project_layout();
    let mut extra_rows = 0u64;
    if let Some(attach) = doc.attachment.as_ref()
        && let Some(def) = attach.inline_definition()
    {
        extra_rows = 1 + (def.variables.len() + def.bindings.len()) as u64;
        let structural = (def.variables.len()
            + def.events.len()
            + def.interfaces.len()
            + def.bindings.len()
            + def.graphs.len()
            + 1) as u64;
        // Slot discovery contains an initial-value row for every variable,
        // including those that use the declaration's default. Bound the
        // enclosing row, its metadata/ref and its normalized value.
        let mut slot_values = Shape::default();
        for var in &def.variables {
            let value = attach
                .slot
                .initial_values
                .get(&var.id)
                .unwrap_or(&var.default);
            slot_values = slot_values.checked_add(Shape::from_value(value)?)?;
        }
        slot_values = slot_values
            .checked_add(Shape::from_value(&attach.slot.targets)?)?
            .checked_add(Shape::from_value(&attach.slot.resources)?)?;
        materialized_value(b, slot_values, 4)?;
        // Each affected slot row clones current BP action descriptors from
        // its prepared schema. The component provides those row costs.
        let row_bytes = mul(
            extra_rows,
            (size_of::<cell_semantics::SemanticNode>() + 12 * size_of::<V>() + 512) as u64,
        )?;
        b.reserve(
            add(mul(structural, 64)?, 2 * row_bytes)?,
            2 * row_bytes,
            row_bytes,
        )?;

        let mut catalog = Shape::default();
        if plots != 0 {
            for f in cell_ui::plot::numeric_function_candidates(def) {
                catalog = catalog.checked_add(Shape::from_value(f)?)?;
            }
            for v in def
                .variables
                .iter()
                .filter(|v| v.data_type == blueprint_definition::PinType::Number)
            {
                catalog = catalog.checked_add(Shape {
                    records: 1,
                    compact_bytes: 192 + 6 * v.name.len() as u64,
                    objects: 1,
                    fields: 2,
                    strings: 4,
                    ..Default::default()
                })?;
            }
            let catalog = catalog.checked_add(Shape {
                objects: 1,
                fields: 7,
                strings: 10,
                arrays: 2,
                items: catalog.records,
                compact_bytes: 384,
                ..Default::default()
            })?;
            // One retained catalog per Plot, plus temporary DTO and Value.
            materialized_value(b, catalog.scaled(plots)?, 3)?;
        }
        public_exports(b, def, structural, add(bp_rows, count)?)?;
    }
    let rows = add(
        add(count, bp_rows)?,
        extra_rows + root.base.public_slots.len() as u64 + 1,
    )?;
    // The shared scope filter owns references/adjoining child lists when
    // descendants are requested. Move-only page slicing retains at most the
    // original row vector. No unrelated document codec is charged here.
    let projection = add(widget_live, bp_native)?;
    let levels = u64::from(rows.max(1).ilog2()) + 1;
    b.reserve(
        mul(add(projection, bp_compact)?, levels + 3)?,
        projection,
        projection,
    )?;
    Ok(doc)
}

fn public_exports(
    b: &mut dyn Budget,
    def: &blueprint_definition::BlueprintDefinition,
    lookups: u64,
    rows: u64,
) -> Result<(), ProjectCommandError> {
    use blueprint_definition::{InterfaceKind, InterfaceVisibility, PinType};
    let mut shapes = Shape::default();
    let mut work = 0u64;
    for export in &def.interfaces {
        work = add(work, mul(rows + lookups, 64)?)?;
        if export.visibility != InterfaceVisibility::Public {
            continue;
        }
        let extra = if export.kind == InterfaceKind::Event && export.inputs.is_empty() {
            def.events
                .iter()
                .find(|e| Some(e.id) == export.event)
                .map(|e| e.parameters.as_slice())
                .unwrap_or_default()
        } else {
            &export.inputs
        };
        let ports = extra.iter().chain(&export.outputs);
        let mut s = Shape::from_value(&extra)?.checked_add(Shape::from_value(&export.outputs)?)?;
        if ports
            .clone()
            .any(|p| matches!(p.data_type, PinType::NamedType(_)))
        {
            s = s.checked_add(Shape::from_value(&def.types)?)?;
        }
        for import in &def.imports {
            if ports.clone().any(|p|matches!(p.data_type,PinType::ImportedType{import:id,..}|PinType::ImportedLibraryType{import:id,..} if id==import.id)){
                s=s.checked_add(Shape::from_value(&import.signature)?)?;
            }
        }
        for library in &def.library_imports {
            if ports.clone().any(
                |p| matches!(p.data_type,PinType::LibraryType{import,..} if import==library.id),
            ) {
                s = s.checked_add(Shape::from_value(library)?)?;
            }
        }
        s = s.checked_add(Shape {
            records: 1,
            compact_bytes: 1024 + 6 * export.name.len() as u64,
            objects: 4,
            fields: 18,
            arrays: 3,
            strings: 32,
            ..Default::default()
        })?;
        shapes = shapes.checked_add(s)?;
        // The public sync graph check traverses graph calls only for a
        // synchronous public function/command. Its search tables use IDs.
        if matches!(
            export.kind,
            InterfaceKind::Function | InterfaceKind::Command
        ) {
            let n = def
                .graphs
                .iter()
                .map(|g| g.data.nodes.len() as u64)
                .sum::<u64>();
            let scans = mul(n + 1, 64 * lookups)?;
            work = add(work, scans)?;
        }
    }
    // Public interface enrichment projects signatures/states; constructor
    // exports independently serializes actual signatures into a JSON array
    // and converts it to the semantic property. Each is retained in the full
    // snapshot prior to filtering, including on rejection of the byte cap.
    materialized_value(b, shapes, 6)?;
    b.reserve(work, 0, 0)
}

/// Actual descriptor allowlist and affordance costs come from their owning
/// catalog/schema. The rest is the real node shell, ordered Slot fields and
/// roster of events on this control. No Host-operation inventory is built
/// by the widget row.
pub(super) fn rich_widget(
    root: &UiOwningWorking,
    n: &UiLayoutNode,
) -> Result<(Peak, u64), ProjectCommandError> {
    let (contracts, retained) = cell_ui_eui::with_author_registry(|r| {
        crate::property_discovery::allowed_projection_upper(r, &n.tag)
    })?;
    let actions = crate::discovery::widget_action_clone_upper()?;
    let scalar = root
        .tree
        .input_shape(n.id)
        .ok_or_else(|| invalid("missing widget row extent"))?
        .text_bytes;
    let attrs = n.attributes.len() as u64;
    let degree = root.tree.degree(n.id) as u64;
    // Scalar key/value transforms include the canonical ordered links, the
    // semantic Slot/value projection and complete child/document references.
    let field_pairs = attrs * (6 * size_of::<V>() as u64 + 96);
    let strings = 8 * scalar;
    let links = degree * 16_384;
    let mut extra = 0;
    if n.id == root.root() {
        extra = (root.base.title.len() + root.stylesheet().len()) as u64 * 8;
        for s in root.base.public_slots.values() {
            extra = add(extra, 16_384 + 32 * s.name.len() as u64)?;
        }
    }
    if n.id == root.root() || n.tag == "Plot" {
        for c in root
            .curves
            .iter()
            .filter(|c| n.id == root.root() || c.target == n.id)
        {
            // Projection clones each selected curve. On the root it also
            // converts every real PortId/variable pair and the style fields.
            let shape = Shape::from_value(c)?;
            extra = add(
                extra,
                mul(value_bytes(shape)?, if n.id == root.root() { 3 } else { 1 })?,
            )?;
        }
    }
    let events =
        crate::behavior::UI_HOST_EVENTS.len() as u64 * crate::behavior::max_event_schema_native();
    let fixed = (size_of::<cell_semantics::SemanticNode>()
        + 24 * size_of::<cell_semantics::SemanticProperty>()
        + 512) as u64;
    let dynamic = add(add(strings, field_pairs)?, add(links, extra)?)?;
    let copies = add(
        add(dynamic, actions)?,
        add(fixed, mul(events, if n.id == root.root() { 8 } else { 4 })?)?,
    )?;
    Ok((
        Peak {
            work_units: add(contracts.work_units, 2 * copies)?,
            staged_bytes: add(contracts.staged_bytes, copies)?,
            resident_bytes: add(contracts.resident_bytes, copies)?,
        },
        add(retained, copies)?,
    ))
}
