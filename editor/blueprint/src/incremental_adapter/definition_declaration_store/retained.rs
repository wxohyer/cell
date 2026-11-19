//! Newly owned paths and payloads of the directional declaration reducer.
use super::*;
use blueprint_definition::author_collections::CollectionAllocationUpper as Allocation;
use serde_json::Value;

type Result<T> = std::result::Result<T, ProjectCommandError>;

fn size(
    upper: std::result::Result<
        Allocation,
        blueprint_definition::author_collections::CollectionError,
    >,
) -> Result<u64> {
    Ok(upper
        .map_err(|_| invalid("declaration retained path overflow"))?
        .retained_shallow_bytes)
}

fn mul(a: u64, b: usize) -> Result<u64> {
    a.checked_mul(b as u64)
        .ok_or_else(|| invalid("declaration retained allocation overflow"))
}

fn arc_text(text: &Value) -> Result<u64> {
    let len = text.as_str().map_or(0, str::len);
    if len == 0 {
        return Ok(0);
    }
    node_budget::sum(&[len as u64, node_budget::caller_arc_shallow::<()>()?])
}

fn string(text: &Value) -> Result<u64> {
    let len = text.as_str().map_or(0, str::len);
    if len == 0 {
        return Ok(0);
    }
    node_budget::sum(&[mul(len as u64, 2)?, 64])
}

fn vec_items<T>(len: usize) -> Result<u64> {
    if len == 0 {
        return Ok(0);
    }
    // Serde's Vec may reserve fewer entries than announced, then grow. A
    // clone retains only the live elements. Cover either final capacity.
    node_budget::sum(&[mul(mul(size_of::<T>() as u64, len.max(4))?, 2)?, 64])
}

fn entries(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn author_map<K>(value: &Value, depth: usize) -> Result<u64> {
    let Some(fields) = value.as_object().filter(|m| !m.is_empty()) else {
        return Ok(0);
    };
    // The owning map keeps typed keys and values inline in B-tree nodes.
    let unit =
        (11 * (size_of::<K>() + size_of::<AuthorValue>()) + 12 * size_of::<usize>() + 256) as u64;
    fields
        .values()
        .try_fold(mul(unit, 1 + (fields.len() - 1) / 5)?, |n, v| {
            node_budget::sum(&[n, author_value(v, depth + 1)?])
        })
}

fn author_value(value: &Value, depth: usize) -> Result<u64> {
    if depth > 128 {
        return Err(invalid("declaration value exceeds nesting limit"));
    }
    let data = &value["value"];
    match value["kind"].as_str() {
        Some("string" | "text" | "name") => string(data),
        Some("array") => {
            let items = entries(&data["items"]);
            items
                .iter()
                .try_fold(vec_items::<AuthorValue>(items.len())?, |n, v| {
                    node_budget::sum(&[n, author_value(v, depth + 1)?])
                })
        }
        Some("struct") => author_map::<blueprint_definition::FieldId>(&data["fields"], depth),
        _ => Ok(0), // Remaining valid variants have no nested allocation.
    }
}

fn ports(row: &Value, field: &str) -> Result<u64> {
    let ports = entries(&row[field]);
    if ports.len() > 256 {
        return Err(invalid("declaration port count exceeds limit"));
    }
    ports
        .iter()
        .try_fold(vec_items::<PortDeclaration>(ports.len())?, |n, v| {
            node_budget::sum(&[n, string(&v["name"])?])
        })
}

fn node_payload(value: &Value) -> Result<u64> {
    let node = &value["node"];
    let prop = &node["property"]["value"];
    // All string leaves of NodeProperty cover the statically typed string
    // members as well as strings in its two AuthorValue override maps.
    let property_text = json_profile(prop, 0)?.1;
    let pins = entries(&node["dynamic_pins"]);
    let pin_text = pins.iter().try_fold(0, |n, p| {
        node_budget::sum(&[n, string(&p["id"])?, string(&p["label"])?])
    })?;
    node_budget::sum(&[
        node_budget::caller_arc_shallow::<NodeData>()?,
        string(&node["title"])?,
        vec_items::<BlueprintPinId>(entries(&node["pins"]).len())?,
        vec_items::<PinDefinition>(pins.len())?,
        pin_text,
        property_text,
        author_map::<PortId>(&prop["input_overrides"], 0)?,
        author_map::<blueprint_definition::FieldId>(&prop["parameter_overrides"], 0)?,
    ])
}

// Count potential nominal source edges (one per library type occurrence) and
// ownable string leaves without constructing the typed DTO.
fn json_profile(value: &Value, depth: usize) -> Result<(usize, u64)> {
    if depth > 128 {
        return Err(invalid("declaration row exceeds nesting limit"));
    }
    fn add(a: (usize, u64), b: (usize, u64)) -> Result<(usize, u64)> {
        Ok((
            a.0.checked_add(b.0)
                .ok_or_else(|| invalid("declaration nominal count overflow"))?,
            node_budget::sum(&[a.1, b.1])?,
        ))
    }
    match value {
        Value::Object(map) => map.values().try_fold(
            (usize::from(map.contains_key("library_type")), 0),
            |n, v| add(n, json_profile(v, depth + 1)?),
        ),
        Value::Array(items) => items
            .iter()
            .try_fold((0, 0), |n, v| add(n, json_profile(v, depth + 1)?)),
        Value::String(_) => Ok((0, string(value)?)),
        _ => Ok((0, 0)),
    }
}

fn side<'a>(row: &'a Value, field: &str, key: K) -> Result<Option<&'a Value>> {
    let Some(value) = row.get(field).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let tag = match key {
        K::Graph(_) => "graph",
        K::Local(..) => "local",
        K::Binding(_) => "binding",
        K::Variable(_) => "variable",
        K::Interface(_) => "interface",
        K::Event(_) => "event",
        K::Handler(_) => "handler",
        K::Node(..) => "node",
        K::Wire(..) => "wire",
        K::MainEventGraph => "main_event_graph",
        K::LibraryImport(_) => "library_import",
        K::Group(..) => "group",
        K::Comment(..) => "comment",
        K::GroupPins(..) => "group_pins",
        K::Route(..) => "route",
    };
    let map = value.as_object().filter(|m| m.len() == 1);
    map.and_then(|m| m.get(tag))
        .map(Some)
        .ok_or_else(|| invalid("declaration retained key/image differs"))
}

#[derive(Clone, Copy)]
struct MapExtent {
    height: usize,
    len: usize,
}
impl MapExtent {
    fn upper<K, V>(self, puts: usize, removes: usize) -> Result<u64> {
        // Insertion is at least as expensive as replacement. Both are valid
        // operations on the evolving table, and the map quote covers rotation.
        size(PersistentAuthorMap::<K, V>::operations_at_upper(
            self.height,
            self.len,
            puts,
            0,
            removes,
        ))
    }
    fn ordered<K: Copy + Ord, V: Clone>(
        table: Option<&OrderedMembers<K, V>>,
        prior: usize,
        birth: bool,
        retirement: bool,
        neighbors: usize,
    ) -> Result<u64> {
        let len = table.map_or(0, |t| t.slot_count());
        let height = table.map_or(0, |t| t.lookup_height());
        let len = len
            .checked_add(prior)
            .ok_or_else(|| invalid("declaration retained width overflow"))?;
        let height = height
            .checked_add(prior)
            .ok_or_else(|| invalid("declaration retained height overflow"))?
            .min(2 * (usize::BITS - len.max(1).leading_zeros()) as usize + 2);
        let changes = if birth || retirement { neighbors } else { 0 };
        let insert = usize::from(birth);
        // The addressed identity may be a restored slot. An insertion upper
        // also dominates that one existing-key write.
        size(
            PersistentAuthorMap::<K, ordered_members::Slot<K, V>>::operations_at_upper(
                height,
                len,
                insert,
                changes + usize::from(!birth),
                0,
            ),
        )
    }
}

impl Working {
    pub(in crate::program_adapter::incremental) fn declaration_retained_upper(
        &self,
        edits: &[Value],
        reverse: bool,
        prior: usize,
    ) -> Result<Option<u64>> {
        let h = self.headers()?;
        let len = h
            .identities
            .count()
            .checked_add(self.indexes().known_count())
            .and_then(|n| n.checked_add(self.indexes().known_pins_len()))
            .and_then(|n| n.checked_add(self.wires.as_ref()?.edge_count()))
            .and_then(|n| n.checked_add(prior))
            .ok_or_else(|| invalid("declaration retained tree extent overflow"))?;
        // For maps that can receive several per-row sources, include all pin,
        // port and relation writes when constructing the max extent below.
        let mut growth = edits.len();
        for row in edits {
            let key = definition_declarations::fee_key(&row["key"])?;
            for field in ["before", "after"] {
                if let Some(v) = side(row, field, key)? {
                    let sources = json_profile(v, 0)?.0;
                    for count in [
                        sources,
                        entries(&v["node"]["pins"]).len(),
                        entries(&v["parameters"]).len(),
                        entries(&v["inputs"]).len(),
                        entries(&v["outputs"]).len(),
                    ] {
                        growth = growth.checked_add(count).ok_or_else(|| {
                            invalid("declaration retained source extent overflow")
                        })?;
                    }
                }
            }
        }
        let graph_len = h
            .graphs
            .slot_count()
            .checked_add(prior)
            .and_then(|n| n.checked_add(edits.len()))
            .ok_or_else(|| invalid("declaration graph extent overflow"))?;
        let graph_maps = MapExtent {
            height: 2 * (usize::BITS - graph_len.max(1).leading_zeros()) as usize + 2,
            len: graph_len,
        };
        let len = len
            .checked_add(growth)
            .ok_or_else(|| invalid("declaration retained tree extent overflow"))?;
        let maps = MapExtent {
            height: 2 * (usize::BITS - len.max(1).leading_zeros()) as usize + 2,
            len,
        };
        let mut result = node_budget::caller_arc_shallow::<Working>()?;
        let mut headers = false;
        let mut node_count = 0usize;
        let mut node_pin_count = 0usize;
        let mut node_sources = 0usize;
        let mut wire_count = 0usize;
        let mut removed_wires = 0usize;
        let mut node_ref_add = 0usize;
        let mut node_ref_remove = 0usize;
        let mut aux_metric_puts = 0usize;
        let mut witness_rows = edits.len();
        for offset in 0..edits.len() {
            let index = if reverse {
                edits.len() - 1 - offset
            } else {
                offset
            };
            let row = &edits[index];
            let key = definition_declarations::fee_key(&row["key"])?;
            let (a, b) = if reverse {
                ("after", "before")
            } else {
                ("before", "after")
            };
            let before = side(row, a, key)?;
            let after = side(row, b, key)?;
            let old = before.unwrap_or(&Value::Null);
            let new = after.unwrap_or(&Value::Null);
            let birth = before.is_none() && after.is_some();
            let retire = after.is_none() && before.is_some();
            let neighbors = ["previous", "next"]
                .into_iter()
                .filter(|k| row.get(k).is_some_and(|v| !v.is_null()))
                .count();
            let prior = prior
                .checked_add(offset)
                .ok_or_else(|| invalid("declaration retained prior overflow"))?;
            let mut add = |n| {
                result = node_budget::sum(&[result, n])?;
                Ok::<(), ProjectCommandError>(())
            };
            macro_rules! ordered {
                ($table:expr) => {
                    add(MapExtent::ordered($table, prior, birth, retire, neighbors)?)?;
                };
            }
            macro_rules! paths {
                ($key:ty, $value:ty, $put:expr, $remove:expr) => {
                    add(maps.upper::<$key, $value>($put, $remove)?)?;
                };
            }
            match key {
                K::MainEventGraph => continue,
                K::LibraryImport(_)
                | K::Route(..)
                | K::Group(..)
                | K::GroupPins(..)
                | K::Comment(..) => return Ok(None),
                K::Graph(id) => {
                    ordered!(Some(&h.graphs));
                    if after.is_some() && (!birth || h.graphs.known(&id).is_none()) {
                        add(node_budget::caller_arc_shallow::<
                            definition_headers::GraphHeader,
                        >()?)?;
                        add(arc_text(&new["name"])?)?;
                    }
                    if birth && h.graphs.known(&id).is_none() {
                        macro_rules! graph {
                            ($value:ty) => {
                                add(graph_maps.upper::<GraphId, $value>(1, 0)?)?;
                            };
                        }
                        graph!(NodeMembers);
                        graph!(wire_state::GraphWireState);
                        graph!(PersistentAuthorMap<PresentationId, CollapsedGroup>);
                        graph!(PersistentAuthorMap<PresentationId, CommentBox>);
                        graph!(PersistentAuthorMap<PresentationId, Vec<blueprint_definition::GroupPin>>);
                        graph!(PersistentAuthorMap<PresentationId, ()>);
                        graph!((u64, usize));
                        graph!(bool);
                        graph!(usize);
                    }
                }
                K::Variable(_) => {
                    ordered!(Some(&self.variables.values));
                    if old["name"] != new["name"] {
                        paths!(
                            Arc<str>,
                            VariableId,
                            usize::from(after.is_some()),
                            usize::from(before.is_some())
                        );
                        add(arc_text(&new["name"])?)?;
                    }
                    if after.is_some() {
                        add(node_budget::caller_arc_shallow::<VariableDeclaration>()?)?;
                        add(string(&new["name"])?)?;
                        add(author_value(&new["default"], 0)?)?;
                    }
                }
                K::Binding(_) => {
                    ordered!(Some(&h.bindings));
                    if after.is_some() {
                        add(node_budget::caller_arc_shallow::<Row<BindingDeclaration>>()?)?;
                        add(node_budget::caller_arc_shallow::<BindingDeclaration>()?)?;
                        add(string(&new["name"])?)?;
                    }
                }
                K::Local(g, _) => {
                    ordered!(h.graphs.get(&g).map(|g| &g.locals));
                    add(MapExtent::ordered(Some(&h.graphs), prior, false, false, 0)?)?;
                    add(node_budget::caller_arc_shallow::<
                        definition_headers::GraphHeader,
                    >()?)?;
                    if old["name"] != new["name"] {
                        paths!(
                            Arc<str>,
                            LocalVariableId,
                            usize::from(after.is_some()),
                            usize::from(before.is_some())
                        );
                        add(arc_text(&new["name"])?)?;
                    }
                    if after.is_some() {
                        add(node_budget::caller_arc_shallow::<
                            Row<LocalVariableDeclaration>,
                        >()?)?;
                        add(node_budget::caller_arc_shallow::<LocalVariableDeclaration>()?)?;
                        add(string(&new["name"])?)?;
                        add(author_value(&new["default"], 0)?)?;
                    }
                }
                K::Interface(_) | K::Event(_) => {
                    let interface = matches!(key, K::Interface(_));
                    let fields = if interface {
                        &["inputs", "outputs"][..]
                    } else {
                        &["parameters"][..]
                    };
                    let slice_count = |v: &Value| {
                        fields
                            .iter()
                            .filter(|f| !entries(&v[**f]).is_empty())
                            .count()
                    };
                    let port_count =
                        |v: &Value| fields.iter().map(|f| entries(&v[*f]).len()).sum::<usize>();
                    let old_ports = port_count(old);
                    let new_ports = port_count(new);
                    let old_slices = slice_count(old);
                    let new_slices = slice_count(new);
                    paths!(PortId, (K, usize, bool), new_ports, old_ports);
                    paths!(
                        blueprint_definition::SignatureSliceKey,
                        blueprint_definition::SignatureSliceMeasure,
                        new_slices,
                        old_slices
                    );
                    // The source lease is a two-variant enum with an Arc. Each
                    // independently retained slice owner holds a lease and flag.
                    paths!(
                        K,
                        (usize, Arc<InterfaceDeclaration>),
                        usize::from(after.is_some()),
                        usize::from(before.is_some())
                    );
                    add(mul(
                        node_budget::caller_arc_shallow::<(usize, Arc<InterfaceDeclaration>, bool)>(
                        )?,
                        new_slices,
                    )?)?;
                    if interface {
                        ordered!(Some(&self.interfaces.values));
                        if old["name"] != new["name"] {
                            paths!(
                                Arc<str>,
                                ExportId,
                                usize::from(after.is_some()),
                                usize::from(before.is_some())
                            );
                            add(arc_text(&new["name"])?)?;
                        }
                        if after.is_some() {
                            add(node_budget::caller_arc_shallow::<InterfaceDeclaration>()?)?;
                        }
                    } else {
                        use blueprint_definition::EventId;
                        ordered!(Some(self.current_members.event_members()));
                        // Each parameter ID has its own outer summary and
                        // nested event association. Old membership can remove
                        // the bucket or replace a non-empty bucket.
                        paths!(
                            PortId,
                            (
                                PersistentAuthorMap<EventId, ()>,
                                current_members::SourceLookupSummary
                            ),
                            new_ports + old_ports,
                            old_ports
                        );
                        paths!(EventId, (), new_ports, old_ports);
                        paths!(
                            EventId,
                            current_members::RowMetrics,
                            usize::from(after.is_some()),
                            usize::from(before.is_some())
                        );
                        let old_entry = old["entry"].as_str();
                        let new_entry = new["entry"].as_str();
                        let old_ref = usize::from(old_entry.is_some());
                        let new_ref = usize::from(new_entry.is_some());
                        paths!(NodeKey, usize, old_ref + new_ref, 0);
                        if old_entry != new_entry {
                            node_ref_add += new_ref;
                            node_ref_remove += old_ref;
                        }
                        if after.is_some() {
                            aux_metric_puts += 1;
                            add(node_budget::caller_arc_shallow::<EventDeclaration>()?)?;
                            add(string(&new["host_event"])?)?;
                        }
                    }
                    if after.is_some() {
                        add(string(&new["name"])?)?;
                        for f in fields {
                            add(ports(new, f)?)?;
                        }
                    }
                }
                K::Handler(_) => {
                    use blueprint_definition::EventId;
                    ordered!(Some(self.current_members.handler_members()));
                    let old_count = usize::from(before.is_some());
                    let new_count = usize::from(after.is_some());
                    paths!(NodeKey, usize, old_count + new_count, 0);
                    paths!((GraphId, EventId), u64, old_count + new_count, old_count);
                    node_ref_add += new_count;
                    node_ref_remove += old_count;
                    if after.is_some() {
                        aux_metric_puts += 1;
                        add(node_budget::caller_arc_shallow::<
                            blueprint_definition::EventHandlerDeclaration,
                        >()?)?;
                        add(string(&new["host_event"])?)?;
                    }
                }
                K::Node(..) => {
                    node_count += 1;
                    witness_rows = witness_rows
                        .checked_add(1)
                        .ok_or_else(|| invalid("declaration witness row count overflow"))?;
                    for src in [old, new] {
                        node_pin_count = node_pin_count
                            .checked_add(entries(&src["node"]["pins"]).len())
                            .ok_or_else(|| invalid("declaration node pin count overflow"))?;
                        node_sources = node_sources
                            .checked_add(json_profile(src, 0)?.0)
                            .ok_or_else(|| invalid("declaration node source count overflow"))?;
                    }
                    if after.is_some() {
                        add(node_payload(new)?)?;
                    }
                    continue;
                }
                K::Wire(..) => {
                    wire_count += 1;
                    removed_wires += usize::from(retire);
                    continue;
                }
            }
            headers = true;
            let ports = entries(&new["inputs"]).len()
                + entries(&new["outputs"]).len()
                + entries(&new["parameters"]).len();
            // Identities remain reserved when a row retires. Use an enum with
            // an explicit discriminant and the largest owner payload as upper.
            paths!(
                cell_id::CellId,
                (u64, K),
                usize::from(after.is_some()) + ports,
                0
            );
            paths!(
                K,
                (u64, u64),
                usize::from(after.is_some()),
                usize::from(retire)
            );
            if matches!(key, K::Graph(_) | K::Binding(_) | K::Local(..)) {
                paths!(
                    K,
                    u64,
                    usize::from(after.is_some()),
                    usize::from(retire || !birth)
                );
            }
            let links = |v: &Value| -> Result<usize> {
                let direct = match key {
                    K::Interface(_) => ["graph", "event", "variable"]
                        .into_iter()
                        .filter(|k| v.get(k).is_some_and(|n| !n.is_null()))
                        .count(),
                    K::Handler(_) if !v.is_null() => {
                        3 + usize::from(v.get("target").is_some_and(|n| !n.is_null()))
                    }
                    K::Variable(_) => usize::from(v["default"]["kind"].as_str() == Some("binding")),
                    _ => 0,
                };
                direct
                    .checked_add(json_profile(v, 0)?.0)
                    .ok_or_else(|| invalid("declaration consumer count overflow"))
            };
            let add_links = links(new)?;
            let remove_links = links(old)?;
            paths!(K, PersistentAuthorMap<K, ()>, add_links + remove_links, remove_links);
            paths!(K, (), add_links, remove_links);
        }
        if headers {
            result = node_budget::sum(&[result, node_budget::caller_arc_shallow::<Headers>()?])?;
        }
        if node_ref_add != 0 || node_ref_remove != 0 {
            let growth = prior
                .checked_add(node_ref_add)
                .ok_or_else(|| invalid("declaration reverse reference growth overflow"))?;
            // Count-only cached maxima include all existing presentation and
            // other attachment sources, which need not be declaration rows.
            let refs = &self.current_members.references;
            result = node_budget::sum(&[
                result,
                refs.node_mutation_paths_after_growth(node_ref_add, node_ref_remove, growth)?,
            ])?;
        }
        if aux_metric_puts != 0 {
            result = node_budget::sum(&[
                result,
                self.current_members
                    .event_handler_metric_paths_after_growth(aux_metric_puts, prior)?,
            ])?;
        }
        if node_count != 0 || wire_count != 0 {
            // Reuse the existing conservative node/wire path bound, with
            // declaration slots excluded. Include additional local nominal
            // edges and the replacement of function-role and metric records.
            let growth = prior
                .checked_add(growth)
                .ok_or_else(|| invalid("declaration sequence member growth overflow"))?;
            let (_, paths) = self.sequence_member_paths_after_growth(
                growth,
                0,
                node_pin_count,
                node_count,
                wire_count,
            )?;
            let sources = self
                .indexes()
                .declaration_users
                .as_ref()
                .map(|u| u.change_cost_after_growth(node_sources, growth))
                .transpose()?
                .unwrap_or(0);
            result = node_budget::sum(&[
                result,
                paths,
                sources,
                graph_maps.upper::<GraphId, bool>(node_count, 0)?,
                maps.upper::<NodeKey, node_insert::NodeRecordMetrics>(node_count, 0)?,
                maps.upper::<NodeKey, usize>(0, removed_wires * 2)?,
            ])?;
        }
        let shape = self
            .witness_shapes
            .as_ref()
            .ok_or_else(|| invalid("missing Definition witness shape index"))?;
        let cache = shape.refresh_upper(witness_rows)?;
        let grown_cache = if prior == 0 {
            cache.retained_shallow_bytes
        } else {
            maps.upper::<crate::BlueprintDefinitionRecordKey,
                crate::BlueprintDefinitionWitnessShape>(witness_rows, witness_rows)?
        };
        Ok(Some(node_budget::sum(&[
            result,
            node_budget::caller_arc_shallow::<definition_record_witness::WitnessRowShapes>()?,
            grown_cache,
        ])?))
    }
}

impl BlueprintWorkingDefinition {
    pub(crate) fn sequence_insert_retained_upper(
        &self,
        graph: GraphId,
        step: &Value,
        prior_steps: usize,
        prior_pins: usize,
        reverse: bool,
    ) -> Result<u64> {
        let insert = &step["node_insert"];
        let node = &insert["node"];
        let pins = node["pins"]
            .as_array()
            .ok_or_else(|| invalid("sequence retained insert Pins missing"))?;
        let property = &node["property"];
        let parameter = if property["kind"] == "parameter" && !property["value"].is_null() {
            Some(
                property["value"]
                    .as_str()
                    .and_then(|raw| raw.parse().ok())
                    .ok_or_else(|| invalid("sequence retained parameter ID differs"))?,
            )
        } else {
            None
        };
        let state = &self.state;
        let raw_paths = state.sequence_insert_paths_upper(
            graph,
            prior_steps,
            prior_pins,
            pins.len(),
            !insert["presentation"].is_null(),
            parameter,
            reverse,
        )?;
        let library = &state.headers()?.library_imports;
        // No step in this lane can publish or retire imports. Each prior
        // inserted row can add at most three direct sources, and one nominal
        // edge per current import. Only the selected node writes edges here.
        let direct_and_nominal = library
            .len()
            .checked_add(3)
            .ok_or_else(|| invalid("sequence nominal source count overflow"))?;
        let source_growth = prior_steps
            .checked_mul(direct_and_nominal)
            .ok_or_else(|| invalid("sequence nominal retained extent overflow"))?;
        let sources = json_profile(node, 0)?
            .0
            .min(library.len())
            .checked_add(1)
            .ok_or_else(|| invalid("sequence nominal source count overflow"))?;
        let references = state
            .indexes()
            .declaration_users
            .as_ref()
            .map(|users| users.change_cost_after_growth(sources, source_growth))
            .transpose()?
            .unwrap_or(0);
        let witness = state
            .witness_shapes
            .as_ref()
            .ok_or_else(|| invalid("missing Definition witness shape index"))?;
        let rows = 1 + usize::from(!insert["presentation"].is_null());
        let growth = prior_steps
            .checked_mul(2)
            .ok_or_else(|| invalid("sequence witness growth overflow"))?;
        node_budget::sum(&[
            raw_paths,
            if reverse { 0 } else { node_payload(insert)? },
            references,
            node_budget::caller_arc_shallow::<definition_record_witness::WitnessRowShapes>()?,
            witness.refresh_upper(rows)?.retained_shallow_bytes,
            self.sequence_witness_growth_extra(growth, rows)?,
        ])
    }

    pub(crate) fn sequence_retained_step_extra(&self, value: &Value, prior: usize) -> Result<u64> {
        let state = &self.state;
        if prior == 0 {
            return Ok(state.sparse_reference_upper(value)?.resident_bytes);
        }
        if value.get("node_insert").is_none()
            && value.get("pin_shape").is_none()
            && value["edit"]["field"].as_str() != Some("Property")
        {
            return Ok(0);
        }
        let extra_sources = state
            .indexes()
            .declaration_users
            .as_ref()
            .map(|users| {
                let imports = state.headers()?.library_imports.slot_count();
                let sources = imports
                    .checked_add(prior)
                    .and_then(|n| n.checked_add(1))
                    .ok_or_else(|| invalid("sequence nominal retained extent overflow"))?;
                users.change_cost_after_growth(sources, prior)
            })
            .transpose()?
            .unwrap_or(0);
        let insertions = if value.get("node_insert").is_some() {
            let rows = state
                .indexes()
                .known_count()
                .checked_add(prior)
                .ok_or_else(|| invalid("sequence insertion retained extent overflow"))?;
            let paths = MapExtent {
                height: 2 * (usize::BITS - rows.max(1).leading_zeros()) as usize + 2,
                len: rows,
            };
            paths.upper::<NodeKey, db::BlobId>(1, 0)?
        } else {
            0
        };
        let count = state
            .indexes()
            .parameter_consumer_paths_upper(2)?
            .retained_shallow_bytes;
        node_budget::sum(&[extra_sources, insertions, count])
    }

    pub(crate) fn sequence_scalar_retained_upper(
        &self,
        graph: GraphId,
        growth: usize,
        row: crate::BlueprintDefinitionWitnessShape,
        edit: &Value,
        reverse: bool,
    ) -> Result<Option<u64>> {
        if row.records == 0 {
            return Ok(None);
        }
        let value = &edit[if reverse { "before" } else { "after" }];
        let text = match edit["field"].as_str() {
            Some("Title") if value.is_string() => string(value)?,
            Some("Enabled") if value.is_boolean() => 0,
            _ => return Ok(None),
        };
        Ok(Some(node_budget::sum(&[
            self.state.sequence_scalar_paths_upper(graph, growth)?,
            node_budget::sequence_shape_native(row)?,
            text,
        ])?))
    }

    pub(crate) fn sequence_installed_payload_upper(
        shape: crate::BlueprintDefinitionWitnessShape,
    ) -> Result<u64> {
        node_budget::sequence_shape_native(shape)
    }
}
