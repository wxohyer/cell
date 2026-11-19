//! Numeric source material for a directional sequence. Only addressed rows and
//! real affected edges enter the shadow. A prior JSON row can supply an ID,
//! schema and payload size without constructing a NodeData or author root.
use super::sequence_budget::{NodeBound, add, edge_shape};
use super::*;
use crate::{BlueprintDefinitionRecordKey as Key, BlueprintDefinitionWitnessShape as Shape};
use cell_project::{
    ProjectDomainTransitionUpperBound as Transition, ProjectDomainTypedActionUpperBound as Upper,
};
use serde_json::Value;

type Result<T> = std::result::Result<T, ProjectCommandError>;

#[derive(Default)]
pub(super) struct Profiles {
    rows: BTreeMap<NodeId, NodeBound>,
}

fn raw_node(d: &BlueprintWorkingDefinition, v: &Value) -> Result<NodeBound> {
    let row = Shape::from_value(v)?;
    let pins = v
        .get("pins")
        .and_then(Value::as_array)
        .ok_or_else(|| fail("stored graph node has no pins"))?
        .len();
    let template: NodeTemplate = serde::Deserialize::deserialize(
        v.get("template")
            .ok_or_else(|| fail("stored node has no template"))?,
    )
    .map_err(|_| fail("stored node template invalid"))?;
    let mut nominal = false;
    let mut signature = blueprint_definition::SignatureShape::default();
    if let Some(defs) = v.get("dynamic_pins").and_then(Value::as_array) {
        for p in defs {
            let string = |f| {
                p.get(f)
                    .and_then(Value::as_str)
                    .map(str::len)
                    .ok_or_else(|| fail("stored dynamic pin field absent"))
            };
            signature.pins = add(signature.pins, 1)?;
            signature.id_bytes = add(signature.id_bytes, string("id")? as u64)?;
            signature.label_bytes = add(signature.label_bytes, string("label")? as u64)?;
            match p.get("direction").and_then(Value::as_str) {
                Some("input") => signature.inputs += 1,
                Some("output") => signature.outputs += 1,
                _ => return Err(fail("stored dynamic pin direction invalid")),
            }
            nominal |= p.get("data_type").is_some_and(|ty| {
                ty.get("library_type").is_some() || ty.get("imported_library_type").is_some()
            });
        }
    }
    let materialized = if signature.pins == pins as u64 {
        signature.generated_work = add(
            super::sequence_budget::mul(signature.pins, 256)?,
            add(signature.id_bytes, signature.label_bytes)?,
        )?;
        Some(signature)
    } else if template.pins().len() == pins && !template.has_dynamic_signature() {
        Some(super::sequence_budget::pin_widths(template.pins().iter())?)
    } else {
        None
    };
    let (_, pin_family) = d.sequence_pin_fields_upper(signature)?;
    let family = add(
        d.sequence_template_family(template).unwrap_or(0),
        pin_family,
    )?;
    // Two owning JSON projections (geometry and node) and one materialization.
    // Enumeration/string costs come from this borrowed image.
    let family = add(family, row.upper()?.staged_bytes)?;
    Ok(NodeBound {
        row,
        family,
        incident: Shape::default(),
        pins,
        nominal,
        signature: materialized,
    })
}

impl Profiles {
    pub fn node(
        &mut self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        id: NodeId,
    ) -> Result<NodeBound> {
        if let Some(v) = self.rows.get(&id) {
            return Ok(*v);
        }
        let bound = if d.record_shape(&Key::Node(g, id)).is_some() {
            NodeBound::source(d, g, id)?
        } else {
            NodeBound::default()
        };
        self.rows.insert(id, bound);
        Ok(bound)
    }
    fn image(&mut self, d: &BlueprintWorkingDefinition, g: GraphId, n: &Value) -> Result<()> {
        let id = n
            .get("id")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| fail("invalid stored node id"))?;
        let current = self.node(d, g, id)?;
        let mut after = raw_node(d, n)?;
        after.incident = current.incident;
        self.rows.insert(id, after);
        Ok(())
    }
    pub fn advance(
        &mut self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        rec: &Value,
        reverse: bool,
    ) -> Result<()> {
        let side = if reverse { "before" } else { "after" };
        if let Some(n) = rec.get("node_insert").and_then(|v| v.get("node")) {
            self.image(d, g, n)?;
        } else if let Some(n) = rec
            .get("pin_shape")
            .and_then(|v| v.get(side))
            .and_then(|v| v.get("node"))
        {
            self.image(d, g, n)?;
        } else if let Some(edits) = rec
            .get("definition_declarations")
            .and_then(|v| v.get("edits"))
            .and_then(Value::as_array)
        {
            for edit in edits {
                if let Some(n) = edit
                    .get(side)
                    .and_then(|v| v.get("node"))
                    .and_then(|v| v.get("node"))
                {
                    self.image(d, g, n)?
                }
            }
        } else if let Some(edit) = rec.get("edit") {
            let path = rec
                .get("target")
                .and_then(|v| v.get("identity"))
                .and_then(|v| v.get("path"))
                .and_then(Value::as_str)
                .ok_or_else(|| fail("graph edit requires node locator"))?;
            let id = path
                .rsplit('/')
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| fail("graph edit node locator invalid"))?;
            let changed = edit
                .get(side)
                .ok_or_else(|| fail("missing graph edit value"))?;
            if edit.get("field").and_then(Value::as_str) == Some("LibraryErrorMode") {
                self.image(d, g, changed)?
            } else {
                let mut row = self.node(d, g, id)?;
                let mut extra = Shape::from_value(changed)?;
                extra.records = 0;
                row.row = row.row.checked_add(extra)?;
                row.family = add(row.family, extra.upper()?.staged_bytes)?;
                self.rows.insert(id, row);
            }
        }
        // Only one new wire can be created by an original action. Reverse
        // restoration can also reintroduce previously removed routes/groups.
        // All such bytes appear explicitly in the stored removal payload.
        let removal = rec
            .get("wire_patch")
            .or_else(|| rec.get("pin_shape").and_then(|v| v.get("removal")));
        let extras = if reverse {
            let r = removal.and_then(|p| p.get("removed_routes").or_else(|| p.get("routes")));
            let groups = rec.get("pin_shape").and_then(|p| p.get("group_pins"));
            let mut extra = Shape::default();
            for a in [r, groups]
                .into_iter()
                .flatten()
                .filter_map(Value::as_array)
            {
                for v in a {
                    extra = extra.checked_add(Shape::from_value(v)?)?
                }
            }
            extra
        } else {
            Shape::default()
        };
        d.visit_changed_record_keys_for_quote(rec, |k| {
            if let Key::Wire(_, a, _, b, _) = k {
                for id in [a, b] {
                    let mut row = self.node(d, g, id)?;
                    row.incident = row.incident.checked_add(edge_shape())?;
                    self.rows.insert(id, row);
                }
            }
            if let Key::Node(_, id) = k
                && rec.get("pin_shape").is_some()
            {
                let mut row = self.node(d, g, id)?;
                row.incident = row.incident.checked_add(extras)?;
                self.rows.insert(id, row);
            }
            Ok(())
        })?;
        // A restored route belongs to its own two actual wire endpoints, not
        // every removed edge's endpoints. Avoid a routes × edges price.
        if reverse
            && let Some(routes) = removal
                .and_then(|v| v.get("removed_routes").or_else(|| v.get("routes")))
                .and_then(Value::as_array)
        {
            for route in routes {
                let route = route.get("route").unwrap_or(route);
                let edge = route
                    .get("connection")
                    .ok_or_else(|| fail("stored wire route has no connection"))?;
                let shape = Shape::from_value(route)?;
                for field in ["from_node", "to_node"] {
                    let id = edge
                        .get(field)
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| fail("route endpoint missing"))?;
                    let mut row = self.node(d, g, id)?;
                    row.incident = row.incident.checked_add(shape)?;
                    self.rows.insert(id, row);
                }
            }
        }
        Ok(())
    }
    pub(super) fn scalar_retained(
        &mut self,
        d: &BlueprintWorkingDefinition,
        graph: GraphId,
        record: &Value,
        growth: usize,
        reverse: bool,
    ) -> Result<Option<u64>> {
        let Some(edit) = record.get("edit") else {
            return Ok(None);
        };
        let mut row = None;
        d.visit_changed_record_keys_for_quote(record, |key| {
            if let Key::Node(g, n) = key
                && g == graph
            {
                row = Some(self.node(d, g, n)?.row);
            }
            Ok(())
        })?;
        let Some(row) = row else { return Ok(None) };
        d.sequence_scalar_retained_upper(graph, growth, row, edit, reverse)
    }

    /// Price the same Pin/Wire kernel as a live intermediate debit. It needs
    /// the request endpoints even for a disconnect with no removed survivors.
    pub fn ordinary(
        &mut self,
        d: &BlueprintWorkingDefinition,
        g: GraphId,
        rec: &Value,
        growth: usize,
        lib: &crate::SequenceLibraryGrowth,
    ) -> Result<Transition> {
        let input = Shape::from_value(rec)?;
        let position = rec
            .get("edit")
            .and_then(|v| v.get("field"))
            .and_then(Value::as_str)
            == Some("Presentation");
        if rec.get("moves").is_some() || position {
            let mut total = NodeBound::default();
            let mut count = 0usize;
            d.visit_changed_record_keys_for_quote(rec, |k| {
                if let Key::Presentation(_, n) = k {
                    total = total.combined(self.node(d, g, n)?)?;
                    count = count
                        .checked_add(1)
                        .ok_or_else(super::sequence_budget::overflow)?;
                }
                Ok(())
            })?;
            return total.move_kernel(d, g, growth, count, input, false);
        }
        if let Some(p) = rec.get("wire_patch") {
            let req = p
                .get("request")
                .ok_or_else(|| fail("missing wire request"))?;
            let mut endpoints = NodeBound::default();
            for r in [
                req.get("target"),
                req.get("arguments")
                    .and_then(|a| a.get("blueprint.target_pin"))
                    .and_then(|v| v.get("value")),
            ]
            .into_iter()
            .flatten()
            {
                if Shape::from_value(r)?.compact_bytes > 1024 {
                    return Err(fail("stored endpoint locator exceeds header bound"));
                }
                let rf = serde::Deserialize::deserialize(r)
                    .map_err(|_| fail("invalid stored endpoint locator"))?;
                let (_, _, n, _) =
                    parse_pin_target(&rf).ok_or_else(|| fail("stored endpoint is not a pin"))?;
                endpoints = endpoints.combined(self.node(d, g, n)?)?;
            }
            // There may be removed edges/routes not present on the initial
            // root in this direction. The raw payload supplies their entirety.
            let mut removed = Shape::default();
            for run in p
                .get("removed_runs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let count = run
                    .get("edges")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                removed = removed.checked_add(edge_shape().scaled(count as u64)?)?;
            }
            if let Some(routes) = p.get("removed_routes").and_then(Value::as_array) {
                for v in routes {
                    removed = removed.checked_add(Shape::from_value(v)?)?
                }
            }
            endpoints.incident = endpoints.incident.checked_add(removed)?;
            return endpoints.wire_kernel(d, g, growth, input, lib, false);
        }
        if let Some(p) = rec.get("pin_shape") {
            let get = |side| {
                p.get(side)
                    .and_then(|v| v.get("node"))
                    .ok_or_else(|| fail("stored pin shape node absent"))
            };
            let old = get("before")?;
            let id = old
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| fail("stored pin image ID absent"))?;
            let mut pair = raw_node(d, old)?.combined(raw_node(d, get("after")?)?)?;
            pair.incident = self.node(d, g, id)?.incident;
            let removed = p
                .get("removal")
                .ok_or_else(|| fail("stored pin shape removal absent"))?;
            if let Some(rows) = removed.get("runs").and_then(Value::as_array) {
                for run in rows {
                    let n = run
                        .get("edges")
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len);
                    pair.incident = pair.incident.checked_add(edge_shape().scaled(n as u64)?)?;
                }
            }
            for list in [removed.get("routes"), p.get("group_pins")]
                .into_iter()
                .flatten()
                .filter_map(Value::as_array)
            {
                for v in list {
                    pair.incident = pair.incident.checked_add(Shape::from_value(v)?)?
                }
            }
            let field = p
                .get("request")
                .and_then(|v| v.get("arguments"))
                .and_then(|v| v.get("blueprint.property_name"))
                .and_then(|v| v.get("value"))
                .and_then(Value::as_str);
            return pair.pin_kernel(d, g, growth, input, field, lib, false);
        }
        if rec
            .get("node_insert")
            .and_then(|v| v.get("request"))
            .and_then(|v| v.get("operation"))
            .and_then(Value::as_str)
            == Some("blueprint.library_call_create")
        {
            return Ok(Transition {
                peak: d.sequence_library_node_extra(lib)?,
                retained_resident_bytes: None,
            });
        }
        Ok(Transition {
            peak: Upper::default(),
            retained_resident_bytes: None,
        })
    }
}
