use super::*;
use blueprint_definition::author_collections::CollectionAllocationUpper;
type Table = PersistentAuthorMap<Key, Shape>;
#[derive(Clone, Default)]
pub(in crate::program_adapter::incremental) struct WitnessRowShapes {
    records: Table,
}
impl WitnessRowShapes {
    pub(in crate::program_adapter::incremental) fn cold(
        b: &BlueprintDefinition,
    ) -> Result<Self, ProjectCommandError> {
        let mut out = Self::default();
        macro_rules! insert {
            ($key:expr,$v:expr) => {
                out.records = out.records.inserted($key, Shape::from_value($v)?).0;
            };
        }
        for g in &b.graphs {
            let id = g.id;
            insert!(Key::Graph(id), &GraphName { id, name: &g.name });
            for row in &g.locals {
                insert!(Key::Local(id, row.id), row);
            }
            for row in &g.data.nodes {
                insert!(Key::Node(id, row.id), row);
            }
            for row in &g.data.connections {
                insert!(
                    Key::Wire(id, row.from_node, row.from_pin, row.to_node, row.to_pin),
                    row
                );
            }
            let p = &g.data.presentation;
            for (n, row) in &p.nodes {
                insert!(Key::Presentation(id, *n), row);
            }
            for (k, row) in &p.groups {
                insert!(Key::Group(id, *k), row);
            }
            for (k, row) in &p.group_pins {
                insert!(Key::GroupPins(id, *k), row);
            }
            for (k, row) in &p.comments {
                insert!(Key::Comment(id, *k), row);
            }
            for (k, row) in &p.routes {
                insert!(Key::Route(id, *k), row);
            }
        }
        for row in &b.library_imports {
            insert!(Key::LibraryImport(row.id), row);
        }
        for row in &b.variables {
            insert!(Key::Variable(row.id), row);
        }
        for row in &b.interfaces {
            insert!(Key::Interface(row.id), row);
        }
        for row in &b.bindings {
            insert!(Key::Binding(row.id), row);
        }
        for row in &b.handlers {
            insert!(Key::Handler(row.id), row);
        }
        for row in &b.events {
            insert!(Key::Event(row.id), row);
        }
        if let Some(id) = &b.main_event_graph {
            insert!(Key::MainEventGraph, id);
        }
        Ok(out)
    }
    pub(in crate::program_adapter::incremental) fn opening_upper(
        rows: usize,
    ) -> Result<CollectionAllocationUpper, ProjectCommandError> {
        Table::default()
            .insert_values_upper(rows)
            .map_err(|_| overflow())
    }
    pub(in crate::program_adapter::incremental) fn refresh_upper(
        &self,
        rows: usize,
    ) -> Result<CollectionAllocationUpper, ProjectCommandError> {
        self.records
            .operations_upper(rows, 0, rows)
            .map_err(|_| overflow())
    }
    pub(in crate::program_adapter::incremental) fn root_retained(
        &self,
    ) -> Result<u64, ProjectCommandError> {
        plus(
            times(
                self.records.len() as u64,
                Table::default()
                    .insert_value_upper()
                    .map_err(|_| overflow())?
                    .retained_shallow_bytes,
            )?,
            std::mem::size_of::<Self>() as u64 + 96,
        )
    }
    fn replace(&mut self, w: &Working, key: Key) -> Result<(), ProjectCommandError> {
        self.records = match project_row::<Shape>(w, key)? {
            Some(s) if self.records.get(&key) != Some(&s) => self.records.inserted(key, s).0,
            Some(_) => return Ok(()),
            None => self.records.removed(&key).0,
        };
        Ok(())
    }
    pub(in crate::program_adapter::incremental) fn refresh(
        &mut self,
        w: &Working,
        delta: &Value,
    ) -> Result<(), ProjectCommandError> {
        let mut keys = BTreeSet::new();
        Scope::new(w).record_keys(delta, &mut keys, 0)?;
        for k in keys {
            self.replace(w, k)?;
        }
        Ok(())
    }
    pub(in crate::program_adapter::incremental) fn refresh_declarations(
        &mut self,
        w: &Working,
        edits: &[definition_declarations::DeclEdit],
    ) -> Result<(), ProjectCommandError> {
        for edit in edits {
            let k = Key::from(edit.key);
            self.replace(w, k)?;
            if let Key::Node(g, n) = k {
                self.replace(w, Key::Presentation(g, n))?;
            }
        }
        Ok(())
    }
    pub(in crate::program_adapter::incremental) fn try_visit<E>(
        &self,
        visit: impl FnMut(&Key, &Shape) -> Result<(), E>,
    ) -> Result<(), E> {
        self.records.try_visit_borrowed(visit)
    }
    pub(in crate::program_adapter::incremental) fn len(&self) -> usize {
        self.records.len()
    }
    pub(in crate::program_adapter::incremental) fn get(&self, key: &Key) -> Option<Shape> {
        self.records.get(key).copied()
    }
}
impl BlueprintWorkingDefinition {
    pub fn record_shape(&self, key: &Key) -> Option<Shape> {
        self.state.witness_shapes.as_deref()?.get(key)
    }
}

impl BlueprintWorkingDefinition {
    /// Additional cost over the same cached table's already-paid refresh
    /// bound after earlier steps could have inserted more keys. No root or
    /// value is allocated to compute the two path bounds.
    pub(crate) fn sequence_witness_growth_extra(
        &self,
        prior: usize,
        rows: usize,
    ) -> Result<u64, ProjectCommandError> {
        if prior == 0 || rows == 0 {
            return Ok(0);
        }
        let cache = self
            .state
            .witness_shapes
            .as_ref()
            .ok_or_else(|| invalid("missing inline witness cache"))?;
        let table = &cache.records;
        let len = table.len().checked_add(prior).ok_or_else(overflow)?;
        let ceiling = 2 * (usize::BITS - len.max(1).leading_zeros()) as usize + 2;
        let height = table
            .height()
            .checked_add(prior)
            .ok_or_else(overflow)?
            .min(ceiling);
        let after =
            Table::operations_at_upper(height, len, rows, 0, rows).map_err(|_| overflow())?;
        let before = cache.refresh_upper(rows)?;
        Ok(after
            .staged_shallow_bytes
            .saturating_sub(before.staged_shallow_bytes)
            .max(
                after
                    .retained_shallow_bytes
                    .saturating_sub(before.retained_shallow_bytes),
            ))
    }
}
