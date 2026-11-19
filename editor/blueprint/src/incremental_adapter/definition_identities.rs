//! Stable raw declaration identities and the Definition-wide cardinality
//! and UTF-8 limits. Node/Pin identities are already indexed by NodeIndexes.
use super::*;
use definition_declarations::{DeclKey as K, DeclValue as V};

#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Static,
    Row(K),
    Port(K),
}
#[derive(Clone, Default)]
pub(super) struct Identities {
    known: PersistentAuthorMap<cell_id::CellId, Owner>,
    declarations: usize,
    pub(super) text: usize,
    pub(super) event_host_names: usize,
    pub(super) import_text_growth: i128,
    ports: usize,
    original_names: usize,
    original_labels: usize,
    names: usize,
    labels: usize,
    max_event_ports: usize,
    max_event_option_text: usize,
}
impl Identities {
    pub(super) fn port_count(&self) -> usize {
        self.ports
    }
    fn remember(&mut self, id: cell_id::CellId, owner: Owner) -> Result<(), ProjectCommandError> {
        if self.known.get(&id).is_some_and(|old| *old != owner) {
            return Err(invalid("Definition raw identity belongs to another object"));
        }
        if self.known.get(&id).is_none() {
            self.known = self.known.inserted(id, owner).0;
        }
        Ok(())
    }
    pub(super) fn contains(&self, id: &cell_id::CellId) -> bool {
        self.known.get(id).is_some()
    }
    pub(super) fn count(&self) -> usize {
        self.known.len()
    }
    pub(super) fn cost(count: u64) -> Result<definition_headers::OpeningCost, ProjectCommandError> {
        let n = usize::try_from(count)
            .map_err(|_| invalid("declaration ID count exceeds target width"))?;
        let map = PersistentAuthorMap::<cell_id::CellId, Owner>::default();
        let paths = map
            .operations_upper(n, 0, 0)
            .map_err(|_| invalid("declaration identity paths overflow"))?;
        let unit = map
            .insert_value_upper()
            .map_err(|_| invalid("declaration identity slot overflow"))?;
        Ok(definition_headers::OpeningCost {
            stage: paths.staged_shallow_bytes,
            retained: unit
                .retained_shallow_bytes
                .checked_mul(count)
                .ok_or_else(|| invalid("declaration ID retained overflow"))?,
        })
    }
    fn options(
        &mut self,
        name: &str,
        more: &[PortDeclaration],
        out: &[PortDeclaration],
        adding: bool,
    ) -> Result<(), ProjectCommandError> {
        let count = 1 + more.len() + out.len();
        let bytes = name.len()
            + more
                .iter()
                .chain(out)
                .map(|p| name.len() + p.name.len() + 3)
                .sum::<usize>();
        let change = |n: usize, v| {
            if adding {
                n.checked_add(v)
            } else {
                n.checked_sub(v)
            }
        };
        self.names =
            change(self.names, count).ok_or_else(|| invalid("selector row count overflow"))?;
        self.labels =
            change(self.labels, bytes).ok_or_else(|| invalid("selector labels overflow"))?;
        Ok(())
    }
    fn event_options(
        &mut self,
        e: &EventDeclaration,
        adding: bool,
    ) -> Result<(), ProjectCommandError> {
        if adding {
            self.max_event_ports = self.max_event_ports.max(e.parameters.len());
            self.max_event_option_text = self.max_event_option_text.max(
                e.parameters
                    .iter()
                    .map(|p| e.name.len() + p.name.len() + 3)
                    .sum(),
            );
        }
        self.options(&e.name, &e.parameters, &[], adding)
    }
    pub(super) fn selector_growth(&self, handlers: usize) -> (u64, u64) {
        let count =
            self.names
                .saturating_sub(self.original_names)
                .saturating_add(handlers.saturating_mul(self.max_event_ports)) as u64;
        let labels = self
            .labels
            .saturating_sub(self.original_labels)
            .saturating_add(handlers.saturating_mul(self.max_event_option_text))
            as u64;
        (
            count
                .saturating_mul(signature_metrics::choice_native_unit())
                .saturating_add(labels.saturating_mul(4)),
            count
                .saturating_mul(4096)
                .saturating_add(labels.saturating_mul(8)),
        )
    }
    pub(super) fn cold(def: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut state = Self::default();
        state.remember(*def.id.as_raw(), Owner::Static)?;
        for ty in &def.types {
            state.remember(*ty.id.as_raw(), Owner::Static)?;
            match &ty.body {
                blueprint_definition::TypeDeclarationKind::Array { .. } => {}
                blueprint_definition::TypeDeclarationKind::Struct { fields } => {
                    for f in fields {
                        state.remember(*f.id.as_raw(), Owner::Static)?;
                    }
                }
                blueprint_definition::TypeDeclarationKind::Enum { variants } => {
                    for v in variants {
                        state.remember(*v.id.as_raw(), Owner::Static)?;
                    }
                }
            }
        }
        for row in &def.imports {
            state.remember(*row.id.as_raw(), Owner::Static)?;
        }
        for row in &def.library_imports {
            state.remember(*row.id.as_raw(), Owner::Row(K::LibraryImport(row.id)))?;
        }
        state.declarations = def.imports.len()
            + def.library_imports.len()
            + def.types.len()
            + def
                .library_imports
                .iter()
                .map(|i| i.library.functions.len())
                .sum::<usize>();
        for graph in &def.graphs {
            state.remember(*graph.id.as_raw(), Owner::Row(K::Graph(graph.id)))?;
            for row in &graph.locals {
                state.remember(*row.id.as_raw(), Owner::Row(K::Local(graph.id, row.id)))?;
                state.declarations += 1;
                state.text += row.name.len() + row.default.text_bytes();
            }
        }
        for row in &def.variables {
            state.remember(*row.id.as_raw(), Owner::Row(K::Variable(row.id)))?;
            state.declarations += 1;
            state.text += row.name.len() + row.default.text_bytes();
        }
        for row in &def.events {
            state.remember(*row.id.as_raw(), Owner::Row(K::Event(row.id)))?;
            for p in &row.parameters {
                state.remember(*p.id.as_raw(), Owner::Port(K::Event(row.id)))?;
                state.ports += 1;
                state.text += p.name.len();
            }
            state.declarations += 1;
            let host = row.host_event.as_ref().map_or(0, String::len);
            state.text += row.name.len() + host;
            state.event_host_names += host;
        }
        for row in &def.interfaces {
            state.remember(*row.id.as_raw(), Owner::Row(K::Interface(row.id)))?;
            for p in row.inputs.iter().chain(&row.outputs) {
                state.remember(*p.id.as_raw(), Owner::Port(K::Interface(row.id)))?;
                state.ports += 1;
                state.text += p.name.len();
            }
            state.declarations += 1;
            state.text += row.name.len();
        }
        for row in &def.bindings {
            state.remember(*row.id.as_raw(), Owner::Row(K::Binding(row.id)))?;
            state.declarations += 1;
            state.text += row.name.len();
        }
        for row in &def.handlers {
            state.remember(*row.id.as_raw(), Owner::Row(K::Handler(row.id)))?;
            state.declarations += 1;
            state.text += row.host_event.len();
        }
        for g in &def.graphs {
            for r in &g.locals {
                state.options(&r.name, &[], &[], true)?;
            }
        }
        for r in &def.variables {
            state.options(&r.name, &[], &[], true)?;
        }
        for r in &def.bindings {
            state.options(&r.name, &[], &[], true)?;
        }
        for r in &def.events {
            state.event_options(r, true)?;
        }
        for r in &def.interfaces {
            state.options(&r.name, &r.inputs, &r.outputs, true)?;
        }
        state.original_names = state.names;
        state.original_labels = state.labels;
        Ok(state)
    }
    pub(super) fn replace(
        &mut self,
        key: K,
        a: Option<&V>,
        b: Option<&V>,
        indexes: &node_insert::NodeIndexes,
    ) -> Result<(), ProjectCommandError> {
        fn stats(v: Option<&V>) -> (usize, usize, usize) {
            match v {
                Some(V::LibraryImport(row)) => (1 + row.library.functions.len(), 0, 0),
                Some(V::Variable(v)) => (1, 0, v.name.len() + v.default.text_bytes()),
                Some(V::Local(v)) => (1, 0, v.name.len() + v.default.text_bytes()),
                Some(V::Binding(v)) => (1, 0, v.name.len()),
                Some(V::Handler(h)) => (1, 0, h.host_event.len()),
                Some(V::Event(e)) => (
                    1,
                    e.parameters.len(),
                    e.name.len()
                        + e.host_event.as_ref().map_or(0, String::len)
                        + e.parameters.iter().map(|p| p.name.len()).sum::<usize>(),
                ),
                Some(V::Interface(e)) => (
                    1,
                    e.inputs.len() + e.outputs.len(),
                    e.name.len()
                        + e.inputs
                            .iter()
                            .chain(&e.outputs)
                            .map(|p| p.name.len())
                            .sum::<usize>(),
                ),
                _ => (0, 0, 0),
            }
        }
        if let Some(v) = b {
            let row = match key {
                K::LibraryImport(id) => Some(*id.as_raw()),
                K::Graph(id) => Some(*id.as_raw()),
                K::Local(_, id) => Some(*id.as_raw()),
                K::Variable(id) => Some(*id.as_raw()),
                K::Handler(id) => Some(*id.as_raw()),
                K::Event(id) => Some(*id.as_raw()),
                K::Binding(id) => Some(*id.as_raw()),
                K::Interface(id) => Some(*id.as_raw()),
                _ => None,
            };
            let mut remember = |id: cell_id::CellId, role| {
                if indexes.has_known_row(id) {
                    return Err(invalid(
                        "claimed declaration identity is a known node or Pin",
                    ));
                }
                self.remember(id, role)
            };
            if let Some(id) = row {
                remember(id, Owner::Row(key))?;
            }
            let mut ports = BTreeSet::new();
            let mut check_ports = |values: &[PortDeclaration]| -> Result<(), ProjectCommandError> {
                if values.len() > 256 {
                    return Err(invalid("declared port count exceeds limit"));
                }
                let mut names = BTreeSet::new();
                for p in values {
                    if p.name.trim().is_empty()
                        || p.name.len() > 1024
                        || p.data_type == PinType::Flow
                        || !names.insert(&p.name)
                        || !ports.insert(p.id)
                    {
                        return Err(invalid("invalid or repeated declared port"));
                    }
                    remember(*p.id.as_raw(), Owner::Port(key))?;
                }
                Ok(())
            };
            match v {
                V::Event(e) => check_ports(&e.parameters)?,
                V::Interface(i) => {
                    check_ports(&i.inputs)?;
                    check_ports(&i.outputs)?;
                }
                _ => {}
            }
        }
        for (row, add) in [(a, false), (b, true)] {
            match row {
                Some(V::Variable(v)) => self.options(&v.name, &[], &[], add)?,
                Some(V::Local(v)) => self.options(&v.name, &[], &[], add)?,
                Some(V::Binding(v)) => self.options(&v.name, &[], &[], add)?,
                Some(V::Interface(i)) => self.options(&i.name, &i.inputs, &i.outputs, add)?,
                Some(V::Event(e)) => self.event_options(e, add)?,
                _ => {}
            }
        }
        let library_text = |v: Option<&V>| match v {
            Some(V::LibraryImport(r)) => r.text_bytes() as i128,
            _ => 0,
        };
        self.import_text_growth += library_text(b) - library_text(a);
        let old = stats(a);
        let new = stats(b);
        let change = |current: usize, old: usize, new: usize| {
            current
                .checked_sub(old)
                .and_then(|n| n.checked_add(new))
                .ok_or_else(|| invalid("declaration aggregate overflow"))
        };
        self.declarations = change(self.declarations, old.0, new.0)?;
        self.ports = change(self.ports, old.1, new.1)?;
        self.text = change(self.text, old.2, new.2)?;
        let host = |v: Option<&V>| match v {
            Some(V::Event(e)) => e.host_event.as_ref().map_or(0, String::len),
            _ => 0,
        };
        self.event_host_names = change(self.event_host_names, host(a), host(b))?;
        Ok(())
    }
    pub(super) fn check(&self, graph_node_text: usize) -> Result<(), ProjectCommandError> {
        let limits = DefinitionLimits::default();
        if self.declarations > limits.declarations
            || self.ports > limits.ports
            || self
                .text
                .checked_add(graph_node_text)
                .is_none_or(|n| n > limits.text_bytes)
        {
            return Err(invalid(
                "current declaration aggregate exceeds Definition limits",
            ));
        }
        Ok(())
    }
}
