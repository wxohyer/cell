//! The same normalized row family is used for semantic comparison and for
//! fee selection. Only the authoritative mode validates the whole semantic
//! reference. The fee mode borrows strings and never materializes a DTO or set.
use super::*;
fn typed<I: cell_id::TypedCellId>(v: &Value) -> Result<I, ProjectCommandError> {
    v.as_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| invalid("typed record identity missing"))
}
fn raw_path(v: &Value) -> Result<&str, ProjectCommandError> {
    v.get("identity")
        .and_then(|i| i.get("path"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("missing fee address"))
}
fn edge_for(g: GraphId, v: &Value, numeric: bool) -> Result<Key, ProjectCommandError> {
    if !numeric {
        return edge(g, v);
    }
    Ok(Key::Wire(
        g,
        typed(field(v, "from_node")?)?,
        typed(field(v, "from_pin")?)?,
        typed(field(v, "to_node")?)?,
        typed(field(v, "to_pin")?)?,
    ))
}
fn wire_keys(
    emit: &mut dyn FnMut(Key) -> Result<(), ProjectCommandError>,
    numeric: bool,
    g: GraphId,
    runs: &[Value],
    routes: &[Value],
) -> Result<(), ProjectCommandError> {
    for run in runs {
        for e in list(run, "edges")? {
            emit(edge_for(g, e, numeric)?)?;
        }
    }
    for route in routes {
        emit(Key::Route(g, typed(field(route, "id")?)?))?;
    }
    Ok(())
}
impl Scope {
    fn address_for(
        &self,
        v: &Value,
        numeric: bool,
    ) -> Result<(GraphId, NodeId), ProjectCommandError> {
        if !numeric {
            return self.node_address(v);
        }
        node_budget::cost_key(raw_path(v)?).ok_or_else(|| invalid("invalid fee node address"))
    }
    pub(super) fn visit_keys(
        &self,
        delta: &Value,
        depth: usize,
        numeric: bool,
        emit: &mut dyn FnMut(Key) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        if depth > 1 {
            return Err(invalid("nested Definition sequence"));
        }
        if let Some(seq) = delta.get("definition_sequence") {
            if typed::<AssetId>(field(seq, "owner")?)? != self.asset
                || typed::<DefinitionId>(field(seq, "definition")?)? != self.definition
            {
                return Err(invalid("Definition sequence witness scope differs"));
            }
            for step in list(seq, "steps")? {
                self.visit_keys(step, depth + 1, numeric, emit)?;
            }
            return Ok(());
        }
        if let Some(declarations) = delta.get("definition_declarations") {
            if typed::<AssetId>(field(declarations, "owner")?)? != self.asset
                || typed::<DefinitionId>(field(declarations, "definition")?)? != self.definition
            {
                return Err(invalid("Definition declaration witness scope differs"));
            }
            for edit in list(declarations, "edits")? {
                let key = Key::from(if numeric {
                    super::super::definition_declarations::fee_key(field(edit, "key")?)?
                } else {
                    read::<DeclKey>(field(edit, "key")?)?
                });
                emit(key)?;
                if let Key::Node(g, n) = key {
                    emit(Key::Presentation(g, n))?;
                }
            }
            return Ok(());
        }
        if let Some(edit) = delta.get("edit") {
            let (g, n) = self.address_for(field(delta, "target")?, numeric)?;
            let field = field(edit, "field")?.as_str();
            if field != Some("Presentation") {
                emit(Key::Node(g, n))?;
            }
            if matches!(field, Some("Presentation" | "LibraryErrorMode")) {
                emit(Key::Presentation(g, n))?;
            }
            return Ok(());
        }
        if delta.get("member").is_some() {
            let key = if numeric {
                let p = raw_path(field(delta, "target")?)?;
                let (prefix, id) = p
                    .rsplit_once('/')
                    .ok_or_else(|| invalid("missing member address"))?;
                if prefix.ends_with("/variables") {
                    Key::Variable(id.parse().map_err(|_| invalid("variable fee locator"))?)
                } else if prefix.ends_with("/interfaces") {
                    Key::Interface(id.parse().map_err(|_| invalid("interface fee locator"))?)
                } else {
                    return Err(invalid("unknown member fee locator"));
                }
            } else {
                match declaration_target(self.asset, &read(field(delta, "target")?)?)? {
                    DeclarationTarget::Variable(d, v) if d == self.definition => Key::Variable(v),
                    DeclarationTarget::Interface(d, i) if d == self.definition => Key::Interface(i),
                    _ => return Err(invalid("member witness Definition differs")),
                }
            };
            emit(key)?;
            return Ok(());
        }
        let g = if numeric {
            node_budget::cost_graph(raw_path(field(delta, "graph")?)?)
                .ok_or_else(|| invalid("invalid graph fee address"))?
        } else {
            let (owner, GraphTarget::Definition { definition, graph }) =
                parse_graph_target(&read(field(delta, "graph")?)?)
                    .ok_or_else(|| invalid("missing Definition graph witness"))?;
            if owner != self.asset.into_raw() || definition != self.definition {
                return Err(invalid("graph witness owner differs"));
            }
            graph
        };
        if let Some(insert) = delta.get("node_insert") {
            let n = typed(field(field(insert, "node")?, "id")?)?;
            emit(Key::Node(g, n))?;
            emit(Key::Presentation(g, n))?;
        } else if let Some(del) = delta.get("node_delete") {
            for run in list(del, "node_runs")? {
                for row in list(run, "nodes")? {
                    let n = typed(field(field(row, "node")?, "id")?)?;
                    emit(Key::Node(g, n))?;
                    emit(Key::Presentation(g, n))?;
                }
            }
            for run in list(del, "handler_runs")? {
                for h in list(run, "handlers")? {
                    emit(Key::Handler(typed(field(h, "id")?)?))?;
                }
            }
            let wires = field(del, "wires")?;
            wire_keys(
                emit,
                numeric,
                g,
                list(wires, "runs")?,
                list(wires, "routes")?,
            )?;
            for c in list(del, "comments")? {
                emit(Key::Comment(g, typed(field(c, "id")?)?))?;
            }
            for c in list(del, "groups")? {
                emit(Key::Group(g, typed(field(c, "id")?)?))?;
            }
            for c in list(del, "events")? {
                emit(Key::Event(typed(field(c, "id")?)?))?;
            }
            for c in list(del, "group_pins")? {
                emit(Key::GroupPins(g, typed(field(c, "group")?)?))?;
            }
        } else if let Some(pins) = delta.get("pin_shape") {
            let n = typed(field(field(field(pins, "before")?, "node")?, "id")?)?;
            emit(Key::Node(g, n))?;
            emit(Key::Presentation(g, n))?;
            let wires = field(pins, "removal")?;
            wire_keys(
                emit,
                numeric,
                g,
                list(wires, "runs")?,
                list(wires, "routes")?,
            )?;
            for c in list(pins, "group_pins")? {
                emit(Key::GroupPins(g, typed(field(c, "group")?)?))?;
            }
        } else if let Some(w) = delta.get("wire_patch") {
            wire_keys(
                emit,
                numeric,
                g,
                list(w, "removed_runs")?,
                list(w, "removed_routes")?,
            )?;
            if let Some(insert) = w.get("inserted").filter(|v| !v.is_null()) {
                emit(edge_for(g, field(insert, "edge")?, numeric)?)?;
            }
        } else if delta.get("moves").is_some() {
            for m in list(delta, "moves")? {
                let (graph, n) = self.address_for(field(m, "target")?, numeric)?;
                if graph != g {
                    return Err(invalid("move witness graph differs"));
                }
                emit(Key::Presentation(g, n))?;
            }
            if let Some(groups) = delta.get("groups") {
                for c in groups
                    .as_array()
                    .ok_or_else(|| invalid("invalid group moves"))?
                {
                    emit(Key::Group(g, typed(field(c, "id")?)?))?;
                }
            }
        } else {
            return Err(invalid("unknown Definition witness delta"));
        }
        Ok(())
    }
}
impl BlueprintWorkingDefinition {
    /// Visit the records named by a validated transition using complete
    /// semantic-reference checks. A key may occur in more than one step.
    pub fn visit_changed_record_keys(
        &self,
        delta: &Value,
        mut visit: impl FnMut(Key) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        Scope::new(&self.state).visit_keys(delta, 0, false, &mut visit)
    }

    pub fn visit_changed_record_keys_for_quote(
        &self,
        delta: &Value,
        mut visit: impl FnMut(Key) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        Scope::new(&self.state).visit_keys(delta, 0, true, &mut visit)
    }
}
