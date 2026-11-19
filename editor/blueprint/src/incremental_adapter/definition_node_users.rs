//! References from live graph nodes to Definition declarations and to the
//! attachment binding consumed by a selected library context.
use super::*;
use definition_declarations::DeclKey;
type Nodes = PersistentAuthorMap<NodeKey, ()>;
#[derive(Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
enum Source {
    Declaration(DeclKey),
    LibraryBinding(BindingId),
    Nominal(LibraryImportId),
    GraphRole(GraphId, GraphRole),
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum GraphRole {
    Entry,
    Return,
    Begin,
    Parameter,
}
impl GraphRole {
    pub(super) fn of(t: NodeTemplate) -> Option<Self> {
        Some(match t {
            NodeTemplate::FunctionEntry => Self::Entry,
            NodeTemplate::Return => Self::Return,
            NodeTemplate::BeginPlay => Self::Begin,
            NodeTemplate::EventParameter => Self::Parameter,
            _ => return None,
        })
    }
}
#[derive(Clone, Default)]
pub(super) struct NodeUsers {
    users: PersistentAuthorMap<Source, Nodes>,
    imports: PersistentAuthorMap<ImportId, BindingId>,
    hosts: PersistentAuthorMap<(HostOperation, u32), usize>,
    links: usize,
    pub(super) override_bytes: usize,
    pub(super) override_nodes: usize,
    max_degree: usize,
}
impl NodeUsers {
    pub(super) fn new(d: &BlueprintDefinition) -> Self {
        let mut state = Self::default();
        for row in &d.imports {
            state.imports = state.imports.inserted(row.id, row.binding).0;
        }
        state
    }
    fn source(&self, g: GraphId, node: &NodeData) -> Option<Source> {
        let d = match node.property {
            NodeProperty::Variable(Some(v)) => DeclKey::Variable(v),
            NodeProperty::Local(Some(v)) => DeclKey::Local(g, v),
            NodeProperty::Event(Some(v)) => DeclKey::Event(v),
            NodeProperty::Binding(Some(v)) => DeclKey::Binding(v),
            NodeProperty::Export(Some(v)) => DeclKey::Interface(v),
            NodeProperty::Collection(ref v) => DeclKey::Interface(v.body?),
            NodeProperty::PublicInterface(ref v) => DeclKey::Event(v.event?),
            NodeProperty::LibraryCall(ref p) => {
                return match p.context_target? {
                    blueprint_definition::LibraryContextTarget::Binding { binding } => {
                        Some(Source::LibraryBinding(binding))
                    }
                    blueprint_definition::LibraryContextTarget::PublicInterface { import } => self
                        .imports
                        .get(&import)
                        .copied()
                        .map(Source::LibraryBinding),
                };
            }
            _ => return None,
        };
        Some(Source::Declaration(d))
    }
    fn role(g: GraphId, row: &NodeData) -> Option<Source> {
        GraphRole::of(row.template).map(|r| Source::GraphRole(g, r))
    }
    pub(super) fn graph_role(&self, g: GraphId, r: GraphRole) -> Option<&Nodes> {
        self.users.get(&Source::GraphRole(g, r))
    }
    fn library(node: &NodeData) -> Option<Source> {
        if let NodeProperty::LibraryCall(call) = &node.property {
            Some(Source::Declaration(DeclKey::LibraryImport(call.import?)))
        } else {
            None
        }
    }
    fn host(node: &NodeData) -> Option<(HostOperation, u32)> {
        if let NodeProperty::HostCall(call) = &node.property {
            Some((call.operation?, call.version))
        } else {
            None
        }
    }
    pub(super) fn validate_host_epoch(
        &self,
        original: &signature_metrics::SignatureMetrics,
        current: &signature_metrics::SignatureMetrics,
    ) -> Result<(), ProjectCommandError> {
        use blueprint_definition::HostSignatureSource;
        self.hosts.try_visit_borrowed(|(op, version), _| {
            let a = original
                .host_lease()
                .signature(*op, *version)
                .ok_or_else(|| invalid("old live host contract unresolved"))?;
            let b = current
                .host_lease()
                .signature(*op, *version)
                .ok_or_else(|| invalid("NeedsRebind: active host contract no longer resolves"))?;
            if a.inputs != b.inputs || a.outputs != b.outputs {
                return Err(invalid("NeedsRebind: active host signature changed"));
            }
            Ok(())
        })
    }
    pub(super) fn changed(
        &self,
        key: NodeKey,
        old: Option<&NodeData>,
        new: Option<&NodeData>,
    ) -> bool {
        old.and_then(|n| self.source(key.0, n)) != new.and_then(|n| self.source(key.0, n))
            || old.and_then(Self::library) != new.and_then(Self::library)
            || old.and_then(Self::host) != new.and_then(Self::host)
            || old.and_then(|n| Self::role(key.0, n)) != new.and_then(|n| Self::role(key.0, n))
    }
    pub(super) fn update(
        &mut self,
        key: NodeKey,
        before: Option<&NodeData>,
        after: Option<&NodeData>,
    ) -> Result<(), ProjectCommandError> {
        let (old_host, new_host) = (before.and_then(Self::host), after.and_then(Self::host));
        if old_host != new_host {
            for (source, add) in [(old_host, false), (new_host, true)] {
                let Some(source) = source else { continue };
                let count = self.hosts.get(&source).copied().unwrap_or(0);
                let count = (if add {
                    count.checked_add(1)
                } else {
                    count.checked_sub(1)
                })
                .ok_or_else(|| invalid("host source count differs"))?;
                self.hosts = if count == 0 {
                    self.hosts.removed(&source).0
                } else {
                    self.hosts.inserted(source, count).0
                };
            }
        }
        for (old, new) in [
            (
                before.and_then(|n| Self::role(key.0, n)),
                after.and_then(|n| Self::role(key.0, n)),
            ),
            (
                before.and_then(Self::library),
                after.and_then(Self::library),
            ),
            (
                before.and_then(|n| self.source(key.0, n)),
                after.and_then(|n| self.source(key.0, n)),
            ),
        ] {
            if old == new {
                continue;
            }
            for (kind, adding) in [(old, false), (new, true)] {
                let Some(kind) = kind else { continue };
                let members = self.users.get(&kind).cloned().unwrap_or_default();
                if members.get(&key).is_some() == adding {
                    return Err(invalid("current node declaration source differs"));
                }
                let rows = if adding {
                    members.inserted(key, ()).0
                } else {
                    members.removed(&key).0
                };
                self.links = if adding {
                    self.links.checked_add(1)
                } else {
                    self.links.checked_sub(1)
                }
                .ok_or_else(|| invalid("node reference count overflow"))?;
                self.max_degree = self.max_degree.max(rows.len());
                self.users = if rows.is_empty() {
                    self.users.removed(&kind).0
                } else {
                    self.users.inserted(kind, rows).0
                };
            }
        }
        Ok(())
    }
    pub(super) fn update_nominal(
        &mut self,
        key: NodeKey,
        a: Option<&NodeData>,
        b: Option<&NodeData>,
    ) -> Result<(), ProjectCommandError> {
        fn deps(row: Option<&NodeData>) -> BTreeSet<LibraryImportId> {
            use super::definition_library_sources::{collect_value_imports, nominal};
            let mut found = BTreeSet::new();
            if let Some(n) = row {
                found.extend(n.dynamic_pins.iter().filter_map(|p| nominal(p.data_type)));
                match &n.property {
                    NodeProperty::Type(t) => found.extend(nominal(*t)),
                    NodeProperty::Collection(p) => found.extend(p.ty.and_then(nominal)),
                    NodeProperty::LibraryCall(p) => {
                        for v in p
                            .input_overrides
                            .values()
                            .chain(p.parameter_overrides.values())
                        {
                            collect_value_imports(v, &mut found);
                        }
                    }
                    _ => {}
                }
            }
            found
        }
        let a = deps(a);
        let b = deps(b);
        for (id, add) in a
            .difference(&b)
            .map(|id| (*id, false))
            .chain(b.difference(&a).map(|id| (*id, true)))
        {
            let s = Source::Nominal(id);
            let prev = self.users.get(&s).cloned().unwrap_or_default();
            if prev.get(&key).is_some() == add {
                return Err(invalid("nominal node relation differs"));
            }
            let rows = if add {
                prev.inserted(key, ()).0
            } else {
                prev.removed(&key).0
            };
            self.max_degree = self.max_degree.max(rows.len());
            self.users = if rows.is_empty() {
                self.users.removed(&s).0
            } else {
                self.users.inserted(s, rows).0
            };
            self.links = if add {
                self.links.checked_add(1)
            } else {
                self.links.checked_sub(1)
            }
            .ok_or_else(|| invalid("nominal reference count differs"))?;
        }
        Ok(())
    }
    pub(super) fn nominal_refs(&self, id: LibraryImportId) -> Option<&Nodes> {
        self.users.get(&Source::Nominal(id))
    }
    pub(super) fn update_overrides(
        &mut self,
        a: Option<&NodeData>,
        b: Option<&NodeData>,
    ) -> Result<(), ProjectCommandError> {
        for (row, adding) in [(a, false), (b, true)] {
            let Some(NodeProperty::LibraryCall(call)) = row.map(|n| &n.property) else {
                continue;
            };
            for value in call
                .input_overrides
                .values()
                .chain(call.parameter_overrides.values())
            {
                let c = blueprint_definition::function_library::library_author_value_copy_cost(
                    value,
                    Default::default(),
                )
                .map_err(|e| invalid(e.to_string()))?;
                let change = |n: usize, v| {
                    if adding {
                        n.checked_add(v)
                    } else {
                        n.checked_sub(v)
                    }
                };
                self.override_bytes = change(self.override_bytes, c.bytes)
                    .ok_or_else(|| invalid("override byte inventory differs"))?;
                self.override_nodes = change(self.override_nodes, c.nodes)
                    .ok_or_else(|| invalid("override item inventory differs"))?;
            }
        }
        Ok(())
    }
    pub(super) fn refs(&self, key: DeclKey) -> Option<&Nodes> {
        self.users.get(&Source::Declaration(key))
    }
    pub(super) fn contexts(&self, b: BindingId) -> Option<&Nodes> {
        self.users.get(&Source::LibraryBinding(b))
    }
    pub(super) fn retained(&self) -> Result<u64, ProjectCommandError> {
        node_budget::sum(&[
            node_budget::map::<Source, Nodes>(self.users.len())?,
            node_budget::map::<NodeKey, ()>(self.links)?,
            node_budget::map::<ImportId, BindingId>(self.imports.len())?,
            node_budget::map::<(HostOperation, u32), usize>(self.hosts.len())?,
            node_budget::caller_arc_shallow::<Self>()?,
        ])
    }
    pub(super) fn opening(
        nodes: u64,
        imports: u64,
        nominal_keys: u64,
    ) -> Result<definition_headers::OpeningCost, ProjectCommandError> {
        let nodes = nodes
            .checked_mul(3)
            .and_then(|n| n.checked_add(nominal_keys))
            .ok_or_else(|| invalid("library/node source occurrence count"))?;
        let nodes = usize::try_from(nodes).map_err(|_| invalid("node reference count width"))?;
        let imports = usize::try_from(imports).map_err(|_| invalid("import count width"))?;
        let paths = PersistentAuthorMap::<Source, Nodes>::default()
            .insert_values_upper(nodes)
            .and_then(|v| {
                v.checked_add(
                    PersistentAuthorMap::<NodeKey, ()>::default().insert_values_upper(nodes)?,
                )
            })
            .and_then(|v| {
                v.checked_add(
                    PersistentAuthorMap::<ImportId, BindingId>::default()
                        .insert_values_upper(imports)?,
                )
            })
            .map_err(|_| invalid("node source opening path overflow"))?;
        let retained = node_budget::sum(&[
            node_budget::map::<Source, Nodes>(nodes)?,
            node_budget::map::<NodeKey, ()>(nodes)?,
            node_budget::map::<ImportId, BindingId>(imports)?,
            node_budget::caller_arc_shallow::<Self>()?,
        ])?;
        Ok(definition_headers::OpeningCost {
            stage: node_budget::sum(&[
                paths.staged_shallow_bytes,
                node_budget::caller_arc_shallow::<Self>()?
                    .checked_mul(nodes as u64 + 1)
                    .ok_or_else(|| invalid("node reference opening owners overflow"))?,
            ])?,
            retained,
        })
    }
    pub(super) fn change_cost(&self, n: usize) -> Result<u64, ProjectCommandError> {
        Self::change_cost_at(n, self.users.height(), self.users.len(), self.max_degree)
    }
    pub(super) fn change_cost_after_growth(
        &self,
        n: usize,
        added: usize,
    ) -> Result<u64, ProjectCommandError> {
        let height = self
            .users
            .height()
            .checked_add(added)
            .ok_or_else(|| invalid("node source height growth overflow"))?;
        let len = self
            .users
            .len()
            .checked_add(added)
            .ok_or_else(|| invalid("node source width growth overflow"))?;
        let degree = self
            .max_degree
            .checked_add(added)
            .ok_or_else(|| invalid("node reference degree growth overflow"))?;
        Self::change_cost_at(
            n,
            height.min(2 * (usize::BITS - len.max(1).leading_zeros()) as usize + 2),
            len,
            degree,
        )
    }
    pub(super) fn change_cost_at(
        n: usize,
        height: usize,
        len: usize,
        max_degree: usize,
    ) -> Result<u64, ProjectCommandError> {
        let n = n
            .checked_mul(3)
            .ok_or_else(|| invalid("library/node source changes overflow"))?;
        let paths = PersistentAuthorMap::<Source, Nodes>::operations_at_upper(height, len, n, n, n)
            .and_then(|a| {
                a.checked_add(
                    PersistentAuthorMap::<(HostOperation, u32), usize>::operations_at_upper(
                        height, len, n, n, n,
                    )?,
                )
            })
            .and_then(|p| {
                let height = (2 * (usize::BITS - max_degree.max(1).leading_zeros()) + 2) as usize;
                p.checked_add(PersistentAuthorMap::<NodeKey, ()>::operations_at_upper(
                    height, max_degree, n, 0, n,
                )?)
            })
            .map_err(|_| invalid("node declaration reference update paths overflow"))?;
        node_budget::sum(&[
            paths.staged_shallow_bytes,
            node_budget::caller_arc_shallow::<Self>()?
                .checked_mul(n as u64)
                .ok_or_else(|| invalid("node reference owners overflow"))?,
        ])
    }
}
