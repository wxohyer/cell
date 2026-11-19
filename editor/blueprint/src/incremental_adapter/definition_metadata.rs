//! Bounded metadata for current declaration rows and their direct consumers.
use super::*;
use definition_declarations::{DeclKey as K, DeclValue as V};
pub(super) type DeclMetric = (u64, u64);
type Consumers = PersistentAuthorMap<K, ()>;
#[derive(Clone, Default)]
pub(super) struct Metadata {
    metrics: PersistentAuthorMap<K, DeclMetric>,
    consumers: PersistentAuthorMap<K, Consumers>,
    links: usize,
}
impl Metadata {
    fn measure<T: Serialize>(&mut self, k: K, v: &T) -> Result<(), ProjectCommandError> {
        self.metrics = self
            .metrics
            .inserted(
                k,
                (
                    node_budget::native(v, true)?,
                    node_budget::compact_count(v)?,
                ),
            )
            .0;
        Ok(())
    }
    fn link(&mut self, target: K, source: K, add: bool) -> Result<(), ProjectCommandError> {
        let old = self.consumers.get(&target).cloned().unwrap_or_default();
        if old.get(&source).is_some() == add {
            return Err(invalid("current declaration consumer differs"));
        }
        let next = if add {
            old.inserted(source, ()).0
        } else {
            old.removed(&source).0
        };
        self.consumers = if next.is_empty() {
            self.consumers.removed(&target).0
        } else {
            self.consumers.inserted(target, next).0
        };
        self.links = if add {
            self.links.checked_add(1)
        } else {
            self.links.checked_sub(1)
        }
        .ok_or_else(|| invalid("declaration relation count overflow"))?;
        Ok(())
    }
    pub(super) fn consumers(&self, k: K) -> Option<&Consumers> {
        self.consumers.get(&k)
    }
    pub(super) fn metric(&self, k: &K) -> Option<DeclMetric> {
        self.metrics.get(k).copied()
    }
    fn nominal_links(
        &mut self,
        k: K,
        types: impl IntoIterator<Item = PinType>,
        value: Option<&AuthorValue>,
        add: bool,
    ) -> Result<(), ProjectCommandError> {
        use super::definition_library_sources::{collect_value_imports, nominal};
        let mut sources: BTreeSet<_> = types.into_iter().filter_map(nominal).collect();
        if let Some(v) = value {
            collect_value_imports(v, &mut sources);
        }
        for id in sources {
            self.link(K::LibraryImport(id), k, add)?;
        }
        Ok(())
    }
    fn links_for(&mut self, source: K, row: &V, add: bool) -> Result<(), ProjectCommandError> {
        match row {
            V::Variable(v) => self.nominal_links(source, [v.data_type], Some(&v.default), add)?,
            V::Local(v) => self.nominal_links(source, [v.data_type], Some(&v.default), add)?,
            V::Event(v) => {
                self.nominal_links(source, v.parameters.iter().map(|p| p.data_type), None, add)?
            }
            V::Interface(v) => self.nominal_links(
                source,
                v.inputs.iter().chain(&v.outputs).map(|p| p.data_type),
                None,
                add,
            )?,
            _ => {}
        }
        match row {
            V::Handler(h) => {
                self.link(K::Graph(h.graph), source, add)?;
                self.link(K::Event(h.event), source, add)?;
                self.link(K::Node(h.graph, h.entry), source, add)?;
                if let Some(id) = h.target {
                    self.link(K::Binding(id), source, add)?;
                }
            }
            V::Interface(i) => {
                if let Some(g) = i.graph {
                    self.link(K::Graph(g), source, add)?;
                }
                if let Some(v) = i.variable {
                    self.link(K::Variable(v), source, add)?;
                }
                if let Some(e) = i.event {
                    self.link(K::Event(e), source, add)?;
                }
            }
            V::Variable(v) => {
                if let AuthorValue::Binding(b) = v.default {
                    self.link(K::Binding(b), source, add)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn replace(
        &mut self,
        k: K,
        old: Option<&V>,
        new: Option<&V>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(row) = old {
            self.links_for(k, row, false)?;
        }
        if let Some(row) = new {
            self.links_for(k, row, true)?;
        }
        match new {
            Some(V::LibraryImport(r)) => self.measure(k, r)?,
            Some(V::Graph { name }) => self.measure(k, name)?,
            Some(V::Local(v)) => self.measure(k, v)?,
            Some(V::Variable(v)) => self.measure(k, v)?,
            Some(V::Binding(v)) => self.measure(k, v)?,
            Some(V::Interface(v)) => self.measure(k, v)?,
            Some(V::Event(v)) => self.measure(k, v)?,
            Some(V::Handler(v)) => self.measure(k, v)?,
            None => {
                self.metrics = self.metrics.removed(&k).0;
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn cold(d: &BlueprintDefinition) -> Result<Self, ProjectCommandError> {
        let mut s = Self::default();
        for r in &d.library_imports {
            s.measure(K::LibraryImport(r.id), r)?;
        }
        for g in &d.graphs {
            s.measure(K::Graph(g.id), &g.name)?;
            for v in &g.locals {
                s.measure(K::Local(g.id, v.id), v)?;
                s.nominal_links(K::Local(g.id, v.id), [v.data_type], Some(&v.default), true)?;
            }
        }
        for v in &d.variables {
            let k = K::Variable(v.id);
            s.nominal_links(k, [v.data_type], Some(&v.default), true)?;
            s.measure(k, v)?;
            if let AuthorValue::Binding(b) = v.default {
                s.link(K::Binding(b), k, true)?;
            }
        }
        for v in &d.bindings {
            s.measure(K::Binding(v.id), v)?;
        }
        for v in &d.events {
            s.measure(K::Event(v.id), v)?;
            s.nominal_links(
                K::Event(v.id),
                v.parameters.iter().map(|p| p.data_type),
                None,
                true,
            )?;
        }
        for v in &d.interfaces {
            let k = K::Interface(v.id);
            s.nominal_links(
                k,
                v.inputs.iter().chain(&v.outputs).map(|p| p.data_type),
                None,
                true,
            )?;
            s.measure(k, v)?;
            if let Some(g) = v.graph {
                s.link(K::Graph(g), k, true)?;
            }
            if let Some(var) = v.variable {
                s.link(K::Variable(var), k, true)?;
            }
            if let Some(e) = v.event {
                s.link(K::Event(e), k, true)?;
            }
        }
        for v in &d.handlers {
            let k = K::Handler(v.id);
            s.measure(k, v)?;
            s.link(K::Graph(v.graph), k, true)?;
            s.link(K::Event(v.event), k, true)?;
            s.link(K::Node(v.graph, v.entry), k, true)?;
            if let Some(b) = v.target {
                s.link(K::Binding(b), k, true)?;
            }
        }
        Ok(s)
    }
    pub(super) fn retained(&self) -> Result<u64, ProjectCommandError> {
        node_budget::sum(&[
            node_budget::map::<K, DeclMetric>(self.metrics.len())?,
            node_budget::map::<K, Consumers>(self.consumers.len())?,
            node_budget::map::<K, ()>(self.links)?,
        ])
    }
    pub(super) fn opening_cost(
        rows: u64,
        links: u64,
    ) -> Result<definition_headers::OpeningCost, ProjectCommandError> {
        let rows = usize::try_from(rows).map_err(|_| invalid("metadata row width"))?;
        let links = usize::try_from(links).map_err(|_| invalid("metadata link width"))?;
        let op = |v: Result<_, _>| {
            v.map_err(
                |_: blueprint_definition::author_collections::CollectionError| {
                    invalid("metadata map paths overflow")
                },
            )
        };
        let a = op(PersistentAuthorMap::<K, DeclMetric>::default().insert_values_upper(rows))?;
        let b = op(PersistentAuthorMap::<K, Consumers>::default().insert_values_upper(links))?;
        let c = op(PersistentAuthorMap::<K, ()>::default().insert_values_upper(links))?;
        Ok(definition_headers::OpeningCost {
            stage: node_budget::sum(&[
                a.staged_shallow_bytes,
                b.staged_shallow_bytes,
                c.staged_shallow_bytes,
            ])?,
            retained: node_budget::sum(&[
                node_budget::map::<K, DeclMetric>(rows)?,
                node_budget::map::<K, Consumers>(links)?,
                node_budget::map::<K, ()>(links)?,
            ])?,
        })
    }
}
