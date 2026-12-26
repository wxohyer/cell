//! Opening-only pricing. Parse the UI rows, never an unedited embedded graph,
//! under a separate reservation. Rows price their real accepted heads and edges.
use super::*;
use crate::layout_document::{UiLayoutNode, composition::ResourceNode};
use cell_project::{
    ProjectDomainFullImageOpenKind, ProjectDomainPreparationBudget,
    ProjectDomainWorkingStateOpenUpperBound,
};
use eui::declarative::{AuthoringValidationUpper as Fee, StyleSheetShape};
use serde::Deserialize;
use std::{collections::BTreeMap, mem::size_of};
#[path = "current_open/json_layout.rs"]
mod json_layout;
#[path = "current_open/relations.rs"]
mod relations;
#[cfg(test)]
#[path = "current_open/tests.rs"]
mod tests;
use json_layout::JsonLayout;
const FULL_VALIDATIONS: u64 = 5;
fn checked(parts: &[u64]) -> Result<u64, ProjectCommandError> {
    parts
        .iter()
        .try_fold(0u64, |a, &b| a.checked_add(b).ok_or_else(overflow))
}

#[derive(Deserialize)]
struct Header<'a> {
    #[serde(borrow)]
    nodes: &'a serde_json::value::RawValue,
    #[serde(borrow)]
    stylesheet: &'a serde_json::value::RawValue,
    #[serde(borrow, default)]
    attachment: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow, default)]
    public_slots: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow, default)]
    plot_curves: Option<&'a serde_json::value::RawValue>,
    #[serde(borrow, default)]
    property_bindings: Option<&'a serde_json::value::RawValue>,
}
fn sum(fee: &mut Fee, cost: Option<Fee>) -> Result<(), ProjectCommandError> {
    let c = cost.ok_or_else(|| {
        ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "factory has no closed opening cost",
        )
    })?;
    fee.work_units = fee
        .work_units
        .checked_add(c.work_units)
        .ok_or_else(overflow)?;
    fee.staged_bytes = fee
        .staged_bytes
        .checked_add(c.staged_bytes)
        .ok_or_else(overflow)?;
    Ok(())
}
fn selected_sheet(
    source: Option<&str>,
    sheet: StyleSheetShape,
    tag: &str,
    id: &str,
    classes: &str,
) -> Result<StyleSheetShape, ProjectCommandError> {
    let Some(source) = source else {
        return Ok(sheet);
    };
    if sheet.rules == 0 {
        return Ok(sheet);
    }
    // The matcher still visits the complete sheet. Only declarations that
    // can flow into this particular lowered head are reduced.
    Ok(StyleSheetShape {
        declarations: eui::StyleSheet::authoring_source_declarations_for_fields(
            source, tag, id, classes,
        )
        .map_err(adapter_error)?,
        ..sheet
    })
}
/// Called after the bounded streaming header check has counted all rows.
pub(super) fn quote(
    raw: &[u8],
    nodes: u64,
    b: &mut dyn ProjectDomainPreparationBudget,
    environment: Option<&blueprint_editor::BlueprintDefinitionEnvironment>,
    kind: Option<ProjectDomainFullImageOpenKind>,
) -> Result<ProjectDomainWorkingStateOpenUpperBound, ProjectCommandError> {
    let input = raw.len() as u64;
    // Pay the lexical/header scan before a possibly escaped field name
    // reaches serde. RawValue borrows the existing document backing store.
    b.reserve(input * 4 + 256, 256, 256)?;
    let all = JsonLayout::count(raw)?;
    b.reserve(
        input * 2 + 256,
        4 * all.max_escape + 512,
        2 * all.max_escape + 512,
    )?;
    let header: Header<'_> = serde_json::from_slice(raw).map_err(adapter_error)?;
    let wire = header.nodes.get().as_bytes();
    let ui = JsonLayout::count(wire)?;
    let css = header.stylesheet.get().as_bytes();
    // A typed row can be large, even if the underlying JSON text is small.
    // Arrays of []/{} cannot use a scalar string's allocation allowance.
    let row_mem = nodes * (size_of::<ResourceNode>() + size_of::<UiLayoutNode>() + 256) as u64;
    let resource_parse = relations::constructor_parse(wire, ui, nodes, b)?;
    let parse = checked(&[ui.parser(nodes)?, resource_parse])?;
    // The table stores incoming layouts only for child lookups; this is one
    // flat map. No parent/sibling/Definition body is cloned to price an edge.
    let index_native =
        nodes * (size_of::<cell_ui::UiNodeId>() + size_of::<cell_ui::StoredSlot>() + 256) as u64;
    let css_bytes = css.len() as u64;
    let scratch = checked(&[parse, row_mem, index_native, 4 * css_bytes, 2048])?;
    b.reserve(scratch * 2, scratch, scratch)?;
    let stylesheet: std::borrow::Cow<'_, str> =
        serde_json::from_slice(css).map_err(adapter_error)?;
    let rows: Vec<ResourceNode> = serde_json::from_slice(wire).map_err(adapter_error)?;
    let rows: Vec<_> = rows.into_iter().map(ResourceNode::into_node).collect();
    let mut incoming = BTreeMap::new();
    for n in &rows {
        // Caller content of a resource mount lowers as a new part root.
        if n.resource_instance.is_none() {
            for l in &n.children {
                incoming.insert(l.child, l.slot);
            }
        }
    }
    if kind.is_some() {
        b.reserve(32 * css_bytes + 512, 512, 512)?;
    }
    let shape = eui::StyleSheet::authoring_quote_parse_shape(&stylesheet).map_err(adapter_error)?;
    let sheet = StyleSheetShape {
        rules: shape.rules,
        rule_size_bytes: eui::StyleSheet::default()
            .authoring_shape()
            .map_err(adapter_error)?
            .rule_size_bytes,
        selector_atoms: shape.selector_atoms,
        selector_class_items: shape.selector_class_items,
        selector_owned_text_bytes: shape.selector_owned_text_bytes,
        declarations: shape.expanded_declarations,
    };
    let stylesheet_source = kind.map(|_| stylesheet.as_ref());
    if stylesheet_source.is_some() && sheet.rules != 0 {
        let mut scans = 0;
        let mut classes = 0;
        for n in &rows {
            scans += 1 + u64::from(!n.visible);
            if matches!(incoming.get(&n.id), Some(cell_ui::StoredSlot::Dock { .. })) {
                scans += 1;
            }
            if sheet.selector_class_items != 0
                && let Some(class) = n.attributes.get("class")
            {
                let span_bytes = sheet.selector_owned_text_bytes
                    + (shape.source_bytes - shape.uncommented_bytes);
                classes = checked(&[
                    classes,
                    2 * sheet.selector_class_items * (class.len() as u64 + 1),
                    span_bytes * (class.split_ascii_whitespace().count() as u64 + 1),
                ])?;
            }
        }
        // Prepay the borrowed CSS grammar visits, including rescanning
        // selector spans for each class token, before the first match.
        let scan = (32 * shape.source_bytes + 64)
            .checked_mul(scans)
            .ok_or_else(overflow)?;
        b.reserve(checked(&[scan, classes])?, 512, 512)?;
    }
    let mut stage = 0;
    let mut peak = 0;
    let mut work = 0;
    let mut link_peak = 0;
    cell_ui_eui::with_author_registry(|r| -> Result<(), ProjectCommandError> {
        for n in &rows {
            let tag = cell_ui_eui::lowering::render_tag(n);
            let slot = incoming.get(&n.id).copied();
            let own = selected_sheet(
                stylesheet_source,
                sheet,
                tag,
                &n.name,
                n.attributes.get("class").map_or("", String::as_str),
            )?;
            let s = cell_ui_eui::lowering::authoring_input_shape(
                n,
                if n.visible { slot } else { None },
            )
            .ok_or_else(overflow)?;
            let mut f = r
                .authoring_node_upper_for_position(
                    tag,
                    s,
                    own,
                    kind.is_none() || (n.visible && slot.is_none()),
                )
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        cell_project::ProjectErrorCode::Unsupported,
                        "UI registration requires a closed opening allocation contract",
                    )
                })?;
            if kind.is_none() || !n.visible || slot.is_some() {
                sum(&mut f, r.authoring_edge_upper(tag, s, own))?;
            }
            if !n.visible {
                let hidden = cell_ui_eui::lowering::hidden_input_shape(slot);
                let wrapper = selected_sheet(stylesheet_source, sheet, "Visibility", "", "")?;
                sum(
                    &mut f,
                    r.authoring_node_upper_for_position(
                        "Visibility",
                        hidden,
                        wrapper,
                        kind.is_none() || slot.is_none(),
                    ),
                )?;
                if kind.is_none() || slot.is_some() {
                    sum(
                        &mut f,
                        r.authoring_edge_upper("Visibility", hidden, wrapper),
                    )?;
                }
            }
            if let Some(slot @ cell_ui::StoredSlot::Dock { region, .. }) = slot {
                sum(
                    &mut f,
                    r.authoring_edge_upper(
                        region.tag(),
                        cell_ui_eui::slot::authoring_region_shape(slot).ok_or_else(overflow)?,
                        selected_sheet(stylesheet_source, sheet, region.tag(), "", "")?,
                    ),
                )?;
            }
            if kind.is_some() {
                // validate_record walks every real ChildLink, including
                // caller content, and checks Grid/Dock uniqueness per parent.
                let links = n.children.len() as u64;
                let bytes = links * (4 * size_of::<cell_ui::ChildLink>() as u64 + 128);
                stage = checked(&[stage, bytes])?;
                work = checked(&[work, bytes * (1 + links.max(1).ilog2() as u64)])?;
                link_peak = link_peak.max(bytes);
            }
            stage = checked(&[stage, f.staged_bytes])?;
            work = checked(&[work, f.work_units])?;
            peak = peak.max(f.staged_bytes);
        }
        Ok(())
    })?;
    // Every registered native head, including the lowered resource mount,
    // takes the same actual validation pass. Foreign caller subtrees start
    // new parts and carry no incoming native Slot from the mount. Opaque
    // callbacks have no closed numeric authority from this fixed adapter.
    let passes = match kind {
        None => FULL_VALIDATIONS,
        Some(ProjectDomainFullImageOpenKind::Current) => 1,
        Some(ProjectDomainFullImageOpenKind::Exact) => 2,
    };
    let mut owned = relations::cost(&header, nodes, passes, b)?;
    if let Some(def) = owned.definition {
        let environment = environment.ok_or_else(|| {
            ProjectCommandError::new(
                cell_project::ProjectErrorCode::Unsupported,
                "inline opening requires the pre-admitted Blueprint environment",
            )
        })?;
        let validation = environment.ui_validation_upper(def, b)?;
        let child = environment.opening_upper(def, b)?;
        // One Definition decode/index open, distinct from the host's pure
        // document validation. Per-pass temporary state is released before
        // the next pass. The child root and the UI root remain live together.
        owned.opening.work_units = checked(&[owned.opening.work_units, child.work_units])?;
        owned.opening.staged_bytes = checked(&[owned.opening.staged_bytes, child.staged_bytes])?;
        owned.opening.resident_bytes =
            checked(&[owned.opening.resident_bytes, child.resident_bytes])?;
        owned.validation.work_units = checked(&[
            owned.validation.work_units,
            validation
                .work_units
                .checked_mul(passes)
                .ok_or_else(overflow)?,
        ])?;
        owned.validation.staged_bytes = checked(&[
            owned.validation.staged_bytes,
            validation
                .staged_bytes
                .checked_mul(passes)
                .ok_or_else(overflow)?,
        ])?;
        owned.validation_peak = checked(&[owned.validation_peak, validation.resident_bytes])?;
    }
    let paths = crate::owning_working::UiOwningWorking::opening_paths_upper(nodes as usize)?;
    // The official opener runs global topology, shell/author validation, and
    // each head/edge against its actual parent. Only one such factory result is
    // live at a time. FullBuilder fallback is restricted to its old reservation.
    let live = crate::owning_working::UiOwningWorking::opening_live_upper(nodes as usize)?;
    let mut auxiliary = 0;
    for field in [
        header.public_slots,
        header.plot_curves,
        header.property_bindings,
    ]
    .into_iter()
    .flatten()
    {
        let shape = JsonLayout::count(field.get().as_bytes())?;
        auxiliary = checked(&[auxiliary, shape.parser(0)?])?;
    }
    let style_entries = shape
        .expanded_declarations
        .clone_staged_bytes_upper()
        .map_err(adapter_error)?;
    let parsed_style = checked(&[
        sheet.rule_size_bytes * shape.rules,
        style_entries,
        shape.selector_owned_text_bytes,
        shape.selector_class_items * 64,
        4 * css_bytes,
    ])?;
    // The combined path prices CSS parsing independently of per-head
    // selection: every block and expanded rule is still allocated by parse.
    let (parsed_style, style_parse_stage) = if kind.is_some() {
        let rules = if shape.rules == 0 {
            0
        } else {
            2 * shape.rules.max(4) * sheet.rule_size_bytes
        };
        let selectors =
            (2 * shape.selector_class_items + 4 * shape.rules) * size_of::<String>() as u64;
        let retained = checked(&[
            rules,
            selectors,
            shape.selector_owned_text_bytes,
            64 * shape.selector_atoms,
            style_entries,
        ])?;
        let blocks = shape
            .block_declarations
            .clone_staged_bytes_upper()
            .map_err(adapter_error)?;
        let parse = checked(&[retained, 2 * rules, 2 * selectors, blocks, 6 * css_bytes])?;
        (retained, parse)
    } else {
        (parsed_style, parsed_style)
    };
    // Global membership, names, title/text, validated parent/Slot index and
    // two-space canonical output coexist with a single actual head/edge pass.
    // Only one immutable UI index set is constructed. Child Definition
    // opening is reserved independently by the outer adapter.
    // The Definition codec and the Slot, curve and public maps have their
    // own terms. Count the rest of this wrapper without multiplying the
    // complete unrelated producer child by a host UI factor.
    let headers = input
        - ui.bytes
        - css_bytes
        - [
            header.attachment,
            header.public_slots,
            header.plot_curves,
            header.property_bindings,
        ]
        .into_iter()
        .flatten()
        .map(|v| v.get().len() as u64)
        .sum::<u64>();
    let common = checked(&[
        parse,
        row_mem,
        index_native,
        auxiliary,
        style_parse_stage,
        4 * headers,
        4096,
    ])?;
    let canonical = checked(&[2 * input, 2 * all.pretty_indent, 4 * all.strings, 2048])?;
    let name_bytes = rows.iter().map(|n| n.name.len() as u64 + 96).sum::<u64>();
    let name_work = name_bytes * (2 + 2 * nodes.max(1).ilog2() as u64);
    let original_rows = rows
        .iter()
        .map(crate::owning_working::UiOwningWorking::opening_row_native)
        .sum::<u64>();

    if let Some(kind) = kind {
        // Conservatively price Vec growth separately from its final retained
        // capacity. The writer and the opener's counting serializer walk
        // the same canonical layout. Core also hashes the returned vector.
        let codec_capacity = checked(&[2 * canonical, 128])?;
        let codec_stage = 2 * codec_capacity;
        let retained = checked(&[
            live,
            name_bytes,
            original_rows,
            auxiliary,
            parsed_style,
            nodes * 256,
            owned.opening.resident_bytes,
        ])?;
        let validation_peak = checked(&[common, 2 * peak, link_peak, owned.validation_peak])?;
        let construction_peak =
            checked(&[retained, common, codec_capacity, owned.validation_peak])?;
        let resident_bytes = match kind {
            ProjectDomainFullImageOpenKind::Current => construction_peak.max(validation_peak),
            ProjectDomainFullImageOpenKind::Exact => {
                construction_peak.max(checked(&[retained, codec_capacity, validation_peak])?)
            }
        };
        return Ok(ProjectDomainWorkingStateOpenUpperBound {
            work_units: checked(&[
                work * passes,
                owned.validation.work_units,
                owned.opening.work_units,
                2 * common * passes,
                paths.staged_shallow_bytes,
                name_work,
                2 * style_parse_stage,
                8 * canonical,
                4 * input,
            ])?,
            staged_bytes: checked(&[
                stage * passes,
                owned.validation.staged_bytes,
                owned.opening.staged_bytes,
                common * passes,
                paths.staged_shallow_bytes,
                name_bytes,
                style_parse_stage,
                codec_stage,
            ])?,
            resident_bytes,
        });
    }

    let index_live = checked(&[live, name_bytes, original_rows, style_entries, nodes * 256])?;
    let peak_live = checked(&[
        common,
        canonical,
        index_live,
        peak,
        owned.opening.resident_bytes,
        owned.validation_peak,
    ])?;
    Ok(ProjectDomainWorkingStateOpenUpperBound {
        work_units: checked(&[
            work * passes,
            owned.opening.work_units,
            owned.validation.work_units,
            2 * common * FULL_VALIDATIONS,
            paths.staged_shallow_bytes,
            name_work,
            canonical,
        ])?,
        staged_bytes: checked(&[
            stage * passes,
            owned.opening.staged_bytes,
            owned.validation.staged_bytes,
            common * FULL_VALIDATIONS,
            paths.staged_shallow_bytes,
            name_bytes,
            canonical,
        ])?,
        resident_bytes: peak_live,
    })
}
