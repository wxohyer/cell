//! Source-backed, ordered graph, local and binding identities for an indexed
//! inline Definition. A cold locator is meaningful only within its immutable
//! Base. Live and retired rows stay in the same path-copy root.
use super::*;
use ordered_members::{MembersIter, OrderedMembers, Slot};

#[derive(Clone, PartialEq)]
pub(super) enum Row<T> {
    Source(usize),
    Authored(Arc<T>),
}
impl<T> Row<T> {
    pub(super) fn read<'a>(&'a self, source: &'a [T]) -> &'a T {
        match self {
            Self::Source(i) => &source[*i],
            Self::Authored(value) => value,
        }
    }
}

pub(super) type LocalRows = OrderedMembers<LocalVariableId, Row<LocalVariableDeclaration>>;
pub(super) type BindingRows = OrderedMembers<BindingId, Row<BindingDeclaration>>;
#[derive(Clone)]
pub(super) struct GraphHeader {
    pub(super) source: Option<usize>,
    pub(super) name: Option<Arc<str>>,
    pub(super) locals: LocalRows,
    pub(super) local_names: PersistentAuthorMap<Arc<str>, LocalVariableId>,
}
impl PartialEq for GraphHeader {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
            && self.name == other.name
            && self.locals.shares_root(&other.locals)
    }
}

#[derive(Clone)]
pub(super) struct Headers {
    pub(super) query_static_native: u64,
    pub(super) library_imports: super::definition_library_sources::LibraryRows,
    pub(super) canonical_calls: super::definition_library_sources::CanonicalCalls,
    pub(super) original_metadata: super::definition_library_sources::PublishedMetadataSize,
    pub(super) identities: super::definition_identities::Identities,
    pub(super) metadata: super::definition_metadata::Metadata,
    pub(super) signatures: super::definition_signatures::SignatureRows,
    static_text: usize,
    pub(super) authored_native: PersistentAuthorMap<super::definition_declarations::DeclKey, u64>,
    pub(super) graphs: OrderedMembers<GraphId, GraphHeader>,
    pub(super) bindings: BindingRows,
    pub(super) retained: u64,
}
#[derive(Default)]
pub(super) struct OpeningCost {
    pub(super) stage: u64,
    pub(super) retained: u64,
}
impl Headers {
    pub(super) fn opening_cost(
        graphs: u64,
        locals: u64,
        bindings: u64,
    ) -> Result<OpeningCost, ProjectCommandError> {
        fn ordered<K, V>(count: u64) -> Result<OpeningCost, ProjectCommandError> {
            let n = usize::try_from(count).map_err(|_| invalid("header cardinality overflow"))?;
            // Append replaces at most one previous tail and inserts one slot.
            // One tree containing every local dominates the component's several
            // smaller graph-local trees of the same total cardinality.
            let tree = PersistentAuthorMap::<K, Slot<K, V>>::operations_at_upper(0, 0, n, n, 0)
                .map_err(|_| invalid("header construction paths overflow"))?;
            let owners = node_budget::caller_arc_shallow::<V>()?
                .checked_mul(count)
                .ok_or_else(|| invalid("header row owners overflow"))?;
            let unit = PersistentAuthorMap::<K, Slot<K, V>>::default()
                .insert_value_upper()
                .map_err(|_| invalid("header slot allocation overflow"))?;
            let retained = unit
                .retained_shallow_bytes
                .checked_mul(count)
                .ok_or_else(|| invalid("header resident upper overflow"))?;
            Ok(OpeningCost {
                stage: node_budget::sum(&[tree.staged_shallow_bytes, owners])?,
                retained: node_budget::sum(&[retained, owners])?,
            })
        }
        let graph = ordered::<GraphId, GraphHeader>(graphs)?;
        let local = ordered::<LocalVariableId, Row<LocalVariableDeclaration>>(locals)?;
        let binding = ordered::<BindingId, Row<BindingDeclaration>>(bindings)?;
        let owner = node_budget::caller_arc_shallow::<Self>()?;
        Ok(OpeningCost {
            stage: node_budget::sum(&[owner, graph.stage, local.stage, binding.stage])?,
            retained: node_budget::sum(&[owner, graph.retained, local.retained, binding.retained])?,
        })
    }
    pub(super) fn cold(body: &BlueprintDefinition) -> Result<Arc<Self>, ProjectCommandError> {
        let mut library_imports = super::definition_library_sources::LibraryRows::default();
        for (i, row) in body.library_imports.iter().enumerate() {
            library_imports = library_imports
                .append_new(row.id, Arc::new(Row::Source(i)), MemberBudget::UNRESTRICTED)
                .map_err(|_| invalid("duplicate import identity"))?
                .0;
        }
        let mut graphs = OrderedMembers::default();
        let mut bindings = BindingRows::default();
        let mut local_count = 0u64;
        for (i, graph) in body.graphs.iter().enumerate() {
            let mut locals = LocalRows::default();
            let mut local_names = PersistentAuthorMap::default();
            for (j, row) in graph.locals.iter().enumerate() {
                locals = locals
                    .append_new(row.id, Arc::new(Row::Source(j)), MemberBudget::UNRESTRICTED)
                    .map_err(|_| invalid("duplicate local header"))?
                    .0;
                local_names = local_names.inserted(Arc::from(row.name.as_str()), row.id).0;
                local_count += 1;
            }
            graphs = graphs
                .append_new(
                    graph.id,
                    Arc::new(GraphHeader {
                        source: Some(i),
                        name: None,
                        locals,
                        local_names,
                    }),
                    MemberBudget::UNRESTRICTED,
                )
                .map_err(|_| invalid("duplicate graph header"))?
                .0;
        }
        for (index, row) in body.bindings.iter().enumerate() {
            bindings = bindings
                .append_new(
                    row.id,
                    Arc::new(Row::Source(index)),
                    MemberBudget::UNRESTRICTED,
                )
                .map_err(|_| invalid("duplicate binding header"))?
                .0;
        }
        let retained =
            Self::opening_cost(graphs.len() as u64, local_count, bindings.len() as u64)?.retained;
        let name_bytes = body
            .graphs
            .iter()
            .flat_map(|g| &g.locals)
            .map(|r| r.name.len() as u64)
            .sum();
        let retained = node_budget::sum(&[
            retained,
            Self::local_name_cost(local_count, name_bytes)?.retained,
        ])?;
        let identities = super::definition_identities::Identities::cold(body)?;
        let retained = node_budget::sum(&[
            retained,
            super::definition_identities::Identities::cost(identities.count() as u64)?.retained,
        ])?;
        let metadata = super::definition_metadata::Metadata::cold(body)?;
        let retained = node_budget::sum(&[retained, metadata.retained()?])?;
        let signatures = super::definition_signatures::SignatureRows::cold(body);
        let retained = node_budget::sum(&[retained, signatures.retained()?])?;
        let static_text = body
            .total_text_bytes()
            .checked_sub(
                body.graphs
                    .iter()
                    .map(|g| g.name.len() + g.data.nodes.iter().map(node_text).sum::<usize>())
                    .sum(),
            )
            .and_then(|v| {
                v.checked_sub(
                    identities.text
                        - body
                            .events
                            .iter()
                            .filter_map(|e| e.host_event.as_ref())
                            .map(String::len)
                            .sum::<usize>(),
                )
            })
            .ok_or_else(|| invalid("cold Definition text contribution differs"))?;
        let retained = node_budget::sum(&[
            retained,
            Self::library_cost(body.library_imports.len())?.retained,
        ])?;
        let canonical_calls = super::definition_library_sources::CanonicalCalls::cold(body)?;
        let retained = node_budget::sum(&[retained, canonical_calls.retained()?])?;
        Ok(Arc::new(Self {
            query_static_native: node_budget::sum(&[
                node_budget::native(&body.types, true)?,
                node_budget::native(&body.imports, true)?,
                std::mem::size_of::<BlueprintDefinition>() as u64,
            ])?,
            canonical_calls,
            library_imports,
            original_metadata: super::definition_library_sources::PublishedMetadataSize::read(
                body,
            )?,
            graphs,
            bindings,
            retained,
            identities,
            metadata,
            signatures,
            static_text,
            authored_native: Default::default(),
        }))
    }

    pub(super) fn local_name_cost(
        count: u64,
        labels: u64,
    ) -> Result<OpeningCost, ProjectCommandError> {
        let n = usize::try_from(count).map_err(|_| invalid("local name count width"))?;
        let paths = PersistentAuthorMap::<Arc<str>, LocalVariableId>::default()
            .insert_values_upper(n)
            .map_err(|_| invalid("local name paths overflow"))?;
        let strings = node_budget::sum(&[
            count
                .checked_mul(96)
                .ok_or_else(|| invalid("local name owners overflow"))?,
            labels,
        ])?;
        Ok(OpeningCost {
            stage: node_budget::sum(&[paths.staged_shallow_bytes, strings])?,
            retained: node_budget::sum(&[
                node_budget::map::<Arc<str>, LocalVariableId>(n)?,
                strings,
            ])?,
        })
    }
    pub(super) fn library_cost(n: usize) -> Result<OpeningCost, ProjectCommandError> {
        type S = ordered_members::Slot<LibraryImportId, Row<LibraryImport>>;
        let paths = PersistentAuthorMap::<LibraryImportId, S>::operations_at_upper(0, 0, n, n, 0)
            .map_err(|_| invalid("import member path overflow"))?;
        let owners = node_budget::caller_arc_shallow::<Row<LibraryImport>>()?
            .checked_mul(n as u64)
            .ok_or_else(|| invalid("import count overflow"))?;
        Ok(OpeningCost {
            stage: node_budget::sum(&[paths.staged_shallow_bytes, owners])?,
            retained: node_budget::sum(&[node_budget::map::<LibraryImportId, S>(n)?, owners])?,
        })
    }
    pub(super) fn static_text(&self) -> usize {
        self.static_text
    }
    pub(super) fn exact_original(&self, base: &BlueprintDefinition) -> bool {
        self.library_imports.len() == base.library_imports.len()
            && self
                .library_imports
                .iter()
                .zip(&base.library_imports)
                .all(|((_, r), v)| exact_json_eq(r.read(&base.library_imports), v))
            && self.bindings.len() == base.bindings.len()
            && self.graphs.len() == base.graphs.len()
            && self
                .bindings
                .iter()
                .zip(&base.bindings)
                .all(|((id, row), original)| {
                    *id == original.id && row.read(&base.bindings) == original
                })
            && self
                .graphs
                .iter()
                .zip(&base.graphs)
                .all(|((id, header), original)| {
                    if *id != original.id {
                        return false;
                    }
                    let source = header.source.map(|i| &base.graphs[i]);
                    let locals = source.map_or(&[][..], |g| g.locals.as_slice());
                    header
                        .name
                        .as_deref()
                        .or_else(|| source.map(|g| g.name.as_str()))
                        == Some(&original.name)
                        && header.locals.len() == original.locals.len()
                        && header
                            .locals
                            .iter()
                            .zip(&original.locals)
                            .all(|((k, r), v)| *k == v.id && exact_json_eq(r.read(locals), v))
                })
    }
    pub(super) fn install(&self, base: &BlueprintDefinition, output: &mut BlueprintDefinition) {
        output.library_imports = self
            .library_imports
            .iter()
            .map(|(_, r)| r.read(&base.library_imports).clone())
            .collect();
        output.graphs = self
            .graphs
            .iter()
            .map(|(id, header)| {
                let source = header.source.map(|i| &base.graphs[i]);
                let locals = source.map_or(&[][..], |g| g.locals.as_slice());
                GraphDefinition {
                    id: *id,
                    name: header
                        .name
                        .as_deref()
                        .or_else(|| source.map(|g| g.name.as_str()))
                        .expect("current graph name")
                        .to_owned(),
                    locals: header
                        .locals
                        .iter()
                        .map(|(_, v)| v.read(locals).clone())
                        .collect(),
                    // All GraphData collections are installed by install_current_graph.
                    data: GraphData::default(),
                }
            })
            .collect();
        output.bindings = self
            .bindings
            .iter()
            .map(|(_, row)| row.read(&base.bindings).clone())
            .collect();
    }
}

pub(super) enum Rows<'a, K, T> {
    Baseline(std::slice::Iter<'a, T>),
    Current {
        rows: MembersIter<'a, K, Row<T>>,
        source: &'a [T],
    },
}
impl<'a, K: Copy + Ord, T: Clone> Iterator for Rows<'a, K, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Baseline(rows) => rows.next(),
            Self::Current { rows, source } => rows.next().map(|(_, row)| row.read(source)),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Baseline(rows) => rows.size_hint(),
            Self::Current { rows, .. } => rows.size_hint(),
        }
    }
}
impl<K: Copy + Ord, T: Clone> ExactSizeIterator for Rows<'_, K, T> {}
impl<K: Copy, T> Clone for Rows<'_, K, T> {
    fn clone(&self) -> Self {
        match self {
            Self::Baseline(rows) => Self::Baseline(rows.clone()),
            Self::Current { rows, source } => Self::Current {
                rows: rows.clone(),
                source,
            },
        }
    }
}
