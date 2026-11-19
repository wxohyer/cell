use super::*;
use cell_semantics::{SemanticRef, SemanticValue as V};

const MAX: usize = crate::author_commands::MAX_PROPERTY_EDITS;
type Growth<'a> = (UiNodeId, &'a str, u64);

fn ordinary(key: &str) -> bool {
    matches!(key, "name" | "text" | "visible")
        || key
            .strip_prefix("attribute.")
            .is_some_and(crate::project_adapter::domain_full::attribute_supported)
}
/// The aggregate editor batch is bounded at 256. All views borrow the paid
/// request/delta. Use stack slots so a quote never constructs an after node
/// or installs a read cache merely to combine two edits on the same owner.
struct Fields<'a> {
    growth: [Growth<'a>; MAX],
    len: usize,
    values: u64,
}
impl<'a> Fields<'a> {
    fn new(root: &UiOwningWorking) -> Self {
        Self {
            growth: [(root.root(), "", 0); MAX],
            len: 0,
            values: 0,
        }
    }
    fn push(
        &mut self,
        root: &UiOwningWorking,
        id: UiNodeId,
        field: &'a str,
        new_bytes: u64,
    ) -> Result<bool, ProjectCommandError> {
        let Some(node) = root.raw_node(id) else {
            return Ok(false);
        };
        let supported = if node.resource_instance.is_some() {
            matches!(field, "name" | "visible")
        } else {
            root.full_metadata.local_fields_supported(id)
        };
        if !supported || !ordinary(field) || self.len >= MAX {
            return Ok(false);
        }
        let before = match field {
            "name" => node.name.len(),
            "text" => node.text.len(),
            "visible" => 5,
            _ => node
                .attributes
                .get(
                    field
                        .strip_prefix("attribute.")
                        .expect("ordinary attribute"),
                )
                .map_or(0, String::len),
        } as u64;
        self.values = add(self.values, add(6 * before, 6 * new_bytes + 64)?)?;
        self.growth[self.len] = (id, field, new_bytes);
        self.len += 1;
        Ok(true)
    }
    fn typed(
        &mut self,
        root: &UiOwningWorking,
        t: &SemanticRef,
        k: &'a V,
        v: &V,
    ) -> Result<bool, ProjectCommandError> {
        let Some(n) = root.local_property_node(t) else {
            return Ok(false);
        };
        let V::Text(key) = k else { return Ok(false) };
        let new = match v {
            V::Text(s) => s.len() as u64,
            V::Bool(_) | V::Null => 0,
            _ => return Ok(false),
        };
        self.push(root, n.id, key, new)
    }
    fn quote(
        &self,
        root: &UiOwningWorking,
        inputs: Shape,
        input: u64,
        prepare: bool,
    ) -> Result<Transition, ProjectCommandError> {
        let edits = &self.growth[..self.len];
        let mut paths = Paths::default();
        let mut v = eui::declarative::AuthoringValidationUpper::default();
        let mut host = records::zero().peak;
        let mut native = 0;
        let mut fields_wire = 0;
        let mut topo = 0;
        for (i, &(id, _, _)) in edits.iter().enumerate() {
            if edits[..i].iter().any(|e| e.0 == id) {
                continue;
            }
            let p = root
                .field_change_paths_upper(id)?
                .checked_add(
                    root.full_metadata
                        .scope_path_upper(id)
                        .map_err(|_| overflow())?,
                )
                .map_err(|_| overflow())?;
            paths = paths.checked_add(p).map_err(|_| overflow())?;
            let check = root.fields_validation_upper(id, edits)?;
            v.work_units = add(v.work_units, check.work_units)?;
            v.staged_bytes = add(v.staged_bytes, check.staged_bytes)?;
            native = add(
                native,
                root.tree
                    .shell_native_upper(id)
                    .ok_or_else(|| invalid("missing UI field shell metric"))?,
            )?;
            fields_wire = add(
                fields_wire,
                root.full_metadata
                    .field_bytes(id)
                    .ok_or_else(|| invalid("missing UI field wire metric"))?,
            )?;
            let n = root.raw_node(id).expect("admitted UI row");
            let mut password_growth = 0;
            let mut new_attrs = n.attributes.len();
            let old_attrs = new_attrs;
            let mut name = n.name.len() as u64;
            for &(_, field, growth) in edits.iter().filter(|e| e.0 == id) {
                native = add(native, growth + 64)?;
                if field == "name" {
                    name = growth;
                }
                if field == "visible" {
                    let global = root.rendered_topology_work();
                    topo = add(topo, global)?;
                    if n.visible {
                        topo = add(
                            topo,
                            (root.tree.subtree_members(id) + root.tree.depth(id) + 1) as u64
                                * 64
                                * (root.nodes.height() as u64 + 1),
                        )?;
                    }
                    v.staged_bytes = add(v.staged_bytes, global)?;
                }
                if field == "attribute.password" {
                    password_growth = growth;
                }
                if let Some(k) = field.strip_prefix("attribute.")
                    && !n.attributes.contains_key(k)
                {
                    new_attrs += 1;
                    native = add(native, k.len() as u64 + 32)?;
                }
            }
            let map_nodes = |n: usize| if n == 0 { 0 } else { 1 + (n - 1) / 5 };
            native = add(
                native,
                (map_nodes(new_attrs) - map_nodes(old_attrs)) as u64
                    * (22 * size_of::<String>() + 12 * size_of::<usize>() + 256) as u64,
            )?;
            // The independently retained name key is an Arc<str>. Its parent
            // map paths share the other keys, including unrelated long names.
            native = add(native, name + 2 * size_of::<usize>() as u64 + 64)?;
            if let Some(a) = &root.attachment {
                host = add_upper(
                    host,
                    a.affected_widgets_quote([id.into_raw()], |k, count| {
                        let mut h = root.host_callback_upper(k, count)?;
                        h.work_units = add(h.work_units, mul(count, password_growth)?)?;
                        Ok(h)
                    })?,
                )?;
            }
        }
        let count = edits.len() as u64;
        let wire = inputs.checked_add(Shape {
            records: count,
            compact_bytes: self.values,
            objects: 3 * count,
            fields: 9 * count,
            arrays: 1,
            items: count,
            strings: 14 * count,
        })?;
        let mut upper = Local {
            records: count,
            input,
            payload: native,
            paths,
            validation: v,
            lookup: topo + input,
        }
        .quote_shaped(prepare, wire)?;
        // Re-encoding old/new canonical attributes for the exact byte count
        // has temporary byte buffers, distinct from retained keys/values.
        let count_scratch = add(4 * fields_wire, 4 * self.values)?;
        upper.peak.work_units = add(upper.peak.work_units, count_scratch)?;
        upper.peak.staged_bytes = add(upper.peak.staged_bytes, count_scratch)?;
        upper.peak.resident_bytes = add(upper.peak.resident_bytes, count_scratch)?;
        upper.peak = add_upper(upper.peak, host)?;
        Ok(upper)
    }
}
pub(crate) fn property_prepare(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
    input: u64,
) -> Result<Option<Peak>, ProjectCommandError> {
    let mut fields = Fields::new(root);
    match r.operation.as_str() {
        "ui.property_set" if r.arguments.len() == 2 => {
            let (Some(k), Some(v)) = (
                r.arguments.get("ui.property_name"),
                r.arguments.get("ui.property_value"),
            ) else {
                return Ok(None);
            };
            if !fields.typed(root, &r.target, k, v)? {
                return Ok(None);
            }
        }
        "ui.properties_set" if r.arguments.len() == 1 => {
            let Some(V::List(list)) = r.arguments.get("ui.edits") else {
                return Ok(None);
            };
            if list.is_empty() || list.len() > MAX {
                return Ok(None);
            }
            for edit in list {
                let V::Object(f) = edit else { return Ok(None) };
                let (Some(V::Reference(t)), Some(k), Some(v)) = (
                    f.get("ui.node"),
                    f.get("ui.property_name"),
                    f.get("ui.property_value"),
                ) else {
                    return Ok(None);
                };
                if f.len() != 3 || !fields.typed(root, t, k, v)? {
                    return Ok(None);
                }
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(
        fields
            .quote(root, Shape::request_values(r, input)?, input, true)?
            .peak,
    ))
}
pub(in crate::owning_working::authoring_effect) fn property(
    root: &UiOwningWorking,
    delta: &Value,
    reverse: bool,
    input: u64,
) -> Result<Transition, ProjectCommandError> {
    let edits = delta
        .get("edits")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("UI field records missing"))?;
    if edits.is_empty() || edits.len() > MAX {
        return Err(budget("invalid UI property batch size"));
    }
    let mut fields = Fields::new(root);
    for e in edits {
        let id = e
            .field_path("/target/identity/path")
            .and_then(Value::as_str)
            .and_then(|p| p.strip_prefix("ui/widget/"))
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| invalid("UI property history address missing"))?;
        let field = e
            .get("property")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("missing field name"))?;
        let value = e
            .get(if reverse { "before" } else { "after" })
            .ok_or_else(|| invalid("missing directional field image"))?;
        let bytes = value
            .get("value")
            .and_then(Value::as_str)
            .map_or(0, str::len) as u64;
        if !fields.push(root, id, field, bytes)? {
            return Err(invalid("unqualified UI field record"));
        }
    }
    fields.quote(root, Shape::raw_input(delta, input)?, input, false)
}
