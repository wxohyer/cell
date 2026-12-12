//! Stable addresses of changed records in one inline Definition. Live order is
//! proven by neighboring identities, independently of a vector's source index.
use super::*;
use blueprint_definition::{
    BindingDeclaration, BindingId, BlueprintPinId, ConnectionData, EventDeclaration,
    EventHandlerDeclaration, EventId, ExportId, GraphId, HandlerId, InterfaceDeclaration,
    LocalVariableDeclaration, LocalVariableId, NodeData, NodeId, NodePresentation,
    VariableDeclaration, VariableId,
};
use serde::{Deserialize, Serialize};

#[path = "program_fragments.rs"]
mod program_fragments;
#[path = "program_functions.rs"]
mod program_functions;

const MAX_DECLARATION_EDITS: usize = 16_384;
#[path = "program_members.rs"]
mod program_members;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DeclKey {
    MainEventGraph,
    LibraryImport(crate::LibraryImportId),
    Route(GraphId, PresentationId),
    Group(GraphId, PresentationId),
    Comment(GraphId, PresentationId),
    GroupPins(GraphId, PresentationId),
    Graph(GraphId),
    Local(GraphId, LocalVariableId),
    Variable(VariableId),
    Event(EventId),
    Interface(ExportId),
    Handler(HandlerId),
    Binding(BindingId),
    Node(GraphId, NodeId),
    Wire(GraphId, NodeId, BlueprintPinId, NodeId, BlueprintPinId),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DeclValue {
    LibraryImport(crate::LibraryImport),
    Route(WireRoute),
    Group(CollapsedGroup),
    Comment(CommentBox),
    GroupPins(Vec<GroupPin>),
    MainEventGraph(GraphId),
    Graph {
        name: String,
    },
    Local(LocalVariableDeclaration),
    Variable(VariableDeclaration),
    Event(EventDeclaration),
    Interface(InterfaceDeclaration),
    Handler(EventHandlerDeclaration),
    Binding(BindingDeclaration),
    Node {
        node: NodeData,
        presentation: Option<NodePresentation>,
    },
    Wire(ConnectionData),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DeclEdit {
    pub(super) key: DeclKey,
    pub(super) before: Option<DeclValue>,
    pub(super) after: Option<DeclValue>,
    pub(super) previous: Option<DeclKey>,
    pub(super) next: Option<DeclKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Payload {
    pub(super) owner: db::AssetId,
    pub(super) definition: blueprint_definition::DefinitionId,
    pub(super) edits: Vec<DeclEdit>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Envelope {
    pub(super) definition_declarations: Payload,
}

fn valid_name(s: &str) -> Result<(), ProjectCommandError> {
    if s.trim().is_empty() || s.len() > 1024 {
        Err(invalid("invalid Definition record name"))
    } else {
        Ok(())
    }
}
impl DeclValue {
    fn validate_leaf(&self, types: &BlueprintDefinition) -> Result<(), ProjectCommandError> {
        let def_err = |e: blueprint_definition::DefinitionError| invalid(e.to_string());
        let ports =
            |list: &[blueprint_definition::PortDeclaration]| -> Result<(), ProjectCommandError> {
                if list.len() > 256 {
                    return Err(invalid("too many ports"));
                }
                let mut names = BTreeSet::new();
                let mut ids = BTreeSet::new();
                for p in list {
                    valid_name(&p.name)?;
                    if p.data_type == PinType::Flow || !names.insert(&p.name) || !ids.insert(p.id) {
                        return Err(invalid("invalid or duplicate declaration port"));
                    }
                    types
                        .validate_type_reference(p.data_type)
                        .map_err(def_err)?;
                }
                Ok(())
            };
        match self {
            Self::LibraryImport(v) => {
                if v.package_source.is_some() || v.reference_owner.is_some() {
                    return Err(invalid(
                        "ordinary typed library import must have no external source or public owner",
                    ));
                }
                v.validate(Default::default()).map_err(def_err)
            }
            Self::Graph { name } => valid_name(name),
            Self::Variable(d) => {
                valid_name(&d.name)?;
                types
                    .validate_type_reference(d.data_type)
                    .map_err(def_err)?;
                types
                    .validate_author_value(&d.default, d.data_type, Default::default())
                    .map_err(def_err)
            }
            Self::Event(d) => {
                valid_name(&d.name)?;
                ports(&d.parameters)
            }
            Self::Binding(d) => valid_name(&d.name),
            Self::Local(d) => {
                valid_name(&d.name)?;
                types
                    .validate_type_reference(d.data_type)
                    .map_err(def_err)?;
                if matches!(d.default, AuthorValue::Binding(_)) {
                    return Err(invalid("local retains a host binding"));
                }
                types
                    .validate_author_value(&d.default, d.data_type, Default::default())
                    .map_err(def_err)
            }
            Self::Interface(d) => {
                valid_name(&d.name)?;
                ports(&d.inputs)?;
                ports(&d.outputs)
            }
            Self::Handler(h) => {
                if h.host_event.trim().is_empty() {
                    Err(invalid("empty handler event"))
                } else {
                    Ok(())
                }
            }
            Self::Node { node, presentation } => {
                if presentation.as_ref().is_some_and(|p| !p.validate())
                    || node.pins.iter().collect::<BTreeSet<_>>().len() != node.pins.len()
                {
                    return Err(invalid("invalid node pin or presentation"));
                }
                Ok(())
            }
            Self::Route(v) if !v.validate_geometry() => Err(invalid("invalid wire route geometry")),
            Self::Route(_)
            | Self::Group(_)
            | Self::GroupPins(_)
            | Self::Comment(_)
            | Self::Wire(_)
            | Self::MainEventGraph(_) => Ok(()),
        }
    }
}
fn key_matches(key: &DeclKey, value: &DeclValue) -> bool {
    match (key, value) {
        (DeclKey::LibraryImport(id), DeclValue::LibraryImport(v)) => *id == v.id,
        (DeclKey::Route(_, id), DeclValue::Route(v)) => *id == v.id,
        (DeclKey::Group(_, id), DeclValue::Group(v)) => *id == v.id,
        (DeclKey::Comment(_, id), DeclValue::Comment(v)) => *id == v.id,
        (DeclKey::GroupPins(..), DeclValue::GroupPins(_)) => true,
        (DeclKey::Graph(_), DeclValue::Graph { .. })
        | (DeclKey::MainEventGraph, DeclValue::MainEventGraph(_)) => true,
        (DeclKey::Variable(id), DeclValue::Variable(v)) => *id == v.id,
        (DeclKey::Local(_, id), DeclValue::Local(v)) => *id == v.id,
        (DeclKey::Binding(id), DeclValue::Binding(v)) => *id == v.id,
        (DeclKey::Event(id), DeclValue::Event(v)) => *id == v.id,
        (DeclKey::Handler(id), DeclValue::Handler(v)) => *id == v.id,
        (DeclKey::Interface(id), DeclValue::Interface(v)) => *id == v.id,
        (DeclKey::Node(_, id), DeclValue::Node { node, .. }) => *id == node.id,
        (DeclKey::Wire(_, a, b, c, d), DeclValue::Wire(v)) => {
            (*a, *b, *c, *d) == (v.from_node, v.from_pin, v.to_node, v.to_pin)
        }
        _ => false,
    }
}
fn same_collection(a: DeclKey, b: DeclKey) -> bool {
    match (a, b) {
        (DeclKey::Local(a, _), DeclKey::Local(b, _))
        | (DeclKey::Node(a, _), DeclKey::Node(b, _))
        | (DeclKey::Wire(a, ..), DeclKey::Wire(b, ..)) => a == b,
        (
            DeclKey::MainEventGraph
            | DeclKey::Route(..)
            | DeclKey::Group(..)
            | DeclKey::Comment(..)
            | DeclKey::GroupPins(..),
            _,
        ) => false,
        (a, b) => std::mem::discriminant(&a) == std::mem::discriminant(&b),
    }
}
impl Payload {
    pub(super) fn shape(&self, owner: AssetId) -> Result<(), ProjectCommandError> {
        if self.owner != owner || self.edits.len() > MAX_DECLARATION_EDITS {
            return Err(invalid("invalid Definition record owner/count"));
        }
        for e in &self.edits {
            if (e.before.is_none() && e.after.is_none())
                || e.before
                    .iter()
                    .chain(&e.after)
                    .any(|v| !key_matches(&e.key, v))
                || e.previous
                    .iter()
                    .chain(&e.next)
                    .any(|k| *k == e.key || !same_collection(e.key, *k))
                || (e.next.is_some() && e.next == e.previous)
            {
                return Err(invalid("invalid Definition record identity/order"));
            }
        }
        if self.edits.iter().any(|e| {
            e.key == DeclKey::MainEventGraph
                && !(e.before.is_none() && matches!(e.after, Some(DeclValue::MainEventGraph(_))))
        }) {
            return Err(invalid(
                "main event graph selector may only be introduced by its birth",
            ));
        }
        if self
            .edits
            .iter()
            .any(|e| matches!(e.key, DeclKey::LibraryImport(_)))
        {
            let [lib, node] = self.edits.as_slice() else {
                return Err(invalid("library install must be paired with one new node"));
            };
            let (
                DeclKey::LibraryImport(id),
                Some(DeclValue::LibraryImport(after)),
                DeclKey::Node(_, nid),
                None,
                Some(DeclValue::Node {
                    node: n,
                    presentation: Some(_),
                }),
            ) = (lib.key, &lib.after, node.key, &node.before, &node.after)
            else {
                return Err(invalid("library install row shape differs"));
            };
            let NodeProperty::LibraryCall(call) = &n.property else {
                return Err(invalid("installed node is not a library call"));
            };
            let Some(last) = after.callables.last() else {
                return Err(invalid("missing selected callable"));
            };
            if n.id != nid
                || n.template != NodeTemplate::LibraryCall
                || call.import != Some(id)
                || call.function_id != last.identity.function_id
                || after.package_source.is_some()
                || after.reference_owner.is_some()
                || !matches!(
                    last.implementation,
                    blueprint_definition::function_library::ImplementationRef::Builtin { .. }
                )
            {
                return Err(invalid("ordinary installed callable/node source differs"));
            }
            let valid = match &lib.before {
                None => {
                    after.callables.len() == 1
                        && id
                            == cell_id::NamespacedIdGenerator::new(*nid.as_raw())
                                .derive("library-import")
                }
                Some(DeclValue::LibraryImport(old)) => {
                    old.id == id
                        && old.package_source == after.package_source
                        && old.reference_owner == after.reference_owner
                        && super::exact_json_eq(&old.library, &after.library)
                        && after.callables.len() == old.callables.len() + 1
                        && after.callables.starts_with(&old.callables)
                }
                _ => false,
            };
            if !valid {
                return Err(invalid(
                    "only an exact new import or appended builtin callable is permitted",
                ));
            }
        }
        Ok(())
    }
}
impl Working {
    fn append_decl(
        &self,
        key: DeclKey,
        after: DeclValue,
        original: Option<&DeclEdit>,
    ) -> Result<DeclEdit, ProjectCommandError> {
        let edit = DeclEdit {
            key,
            before: None,
            after: Some(after),
            previous: self.declaration_tail(&key)?,
            next: None,
        };
        if self.known_declaration_identity(key)?
            && !(self.declaration(&key)?.is_none()
                && original.is_some_and(|row| super::exact_json_eq(row, &edit)))
        {
            return Err(invalid("fresh Definition member already known"));
        }
        Ok(edit)
    }
    fn replace_decl(
        &self,
        key: DeclKey,
        after: Option<DeclValue>,
    ) -> Result<DeclEdit, ProjectCommandError> {
        let before = self
            .declaration(&key)?
            .ok_or_else(|| invalid("current Definition record absent"))?;
        let (previous, next) = self.declaration_neighbors(&key)?;
        Ok(DeclEdit {
            key,
            before: Some(before),
            after,
            previous,
            next,
        })
    }
}

impl BlueprintWorkingDefinition {
    pub fn prepare_declaration_record(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<Option<serde_json::Value>, ProjectCommandError> {
        Ok(self
            .prepare_declaration_with_candidate(revision, request, context)?
            .map(|(d, _)| d))
    }
    pub fn prepare_declaration_with_candidate(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<Option<(serde_json::Value, Self)>, ProjectCommandError> {
        self.prepare_declaration_with_candidate_in(revision, request, context, None)
    }
    pub(super) fn prepare_declaration_with_candidate_in(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        original: Option<&[DeclEdit]>,
    ) -> Result<Option<(serde_json::Value, Self)>, ProjectCommandError> {
        if !matches!(
            request.operation.as_str(),
            "behavior.function_create"
                | "behavior.task_create"
                | "behavior.graph_create"
                | "behavior.variable_create"
                | "behavior.event_create"
                | "behavior.binding_create"
                | "behavior.graph_rename"
        ) {
            return Ok(None);
        }
        if crate::behavior::author_identity::current_context().as_ref() != Some(context)
            || context.asset() != self.asset()
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("confirmed Definition record source differs"));
        }
        cell_project::validate_domain_request(
            crate::behavior::behavior_operation_schema_ref(),
            request,
        )?;
        let document = self.asset().into_raw();
        let id = self.id();
        if matches!(
            request.operation.as_str(),
            "behavior.function_create" | "behavior.task_create"
        ) {
            if request.target != crate::behavior::definition_ref(document, id) {
                return Err(invalid("complete current Definition target required"));
            }
            let mut plan = Builder {
                working: self.state.as_ref().clone(),
                original,
                edits: Vec::new(),
            };
            plan.callable(request)?;
            plan.working.finish_declaration_batch(&plan.edits, false)?;
            let candidate = Self {
                state: Arc::new(plan.working),
            };
            candidate.validate_changed_members(&plan.edits, false)?;
            let p = Payload {
                owner: self.asset(),
                definition: id,
                edits: plan.edits,
            };
            p.shape(self.asset())?;
            return Ok(Some((
                serde_json::to_value(Envelope {
                    definition_declarations: p,
                })
                .map_err(|e| invalid(e.to_string()))?,
                candidate,
            )));
        }
        let types = self.state.schema_source();
        let e = if request.operation.as_str() == "behavior.graph_rename" {
            let Some((owner, GraphTarget::Definition { definition, graph })) =
                crate::parse_graph_target(&request.target)
            else {
                return Err(invalid("complete graph reference required"));
            };
            if owner != document || definition != id {
                return Err(invalid("foreign Definition graph"));
            }
            self.state.replace_decl(
                DeclKey::Graph(graph),
                Some(DeclValue::Graph {
                    name: crate::behavior::required_text(request, "behavior.name")?.into(),
                }),
            )?
        } else {
            if request.target != crate::behavior::definition_ref(document, id) {
                return Err(invalid("complete current Definition reference required"));
            }
            let (k, v) = match crate::behavior::appended_declaration(types, request)? {
                crate::behavior::AppendedDeclaration::Graph(id, name) => {
                    (DeclKey::Graph(id), DeclValue::Graph { name })
                }
                crate::behavior::AppendedDeclaration::Event(v) => {
                    (DeclKey::Event(v.id), DeclValue::Event(v))
                }
                crate::behavior::AppendedDeclaration::Variable(v) => {
                    (DeclKey::Variable(v.id), DeclValue::Variable(v))
                }
                crate::behavior::AppendedDeclaration::Binding(v) => {
                    (DeclKey::Binding(v.id), DeclValue::Binding(v))
                }
            };
            self.state
                .append_decl(k, v, original.and_then(|e| e.first()))?
        };
        let empty = super::exact_json_eq(&e.before, &e.after);
        for v in e.after.iter() {
            v.validate_leaf(types)?;
        }
        let value = Payload {
            owner: self.asset(),
            definition: id,
            edits: if empty { vec![] } else { vec![e] },
        };
        value.shape(self.asset())?;
        let mut state = self.state.as_ref().clone();
        for edit in &value.edits {
            state.install_declaration(edit, false)?;
        }
        state.finish_declaration_batch(&value.edits, false)?;
        let candidate = Self {
            state: Arc::new(state),
        };
        candidate.validate_changed_members(&value.edits, false)?;
        Ok(Some((
            serde_json::to_value(Envelope {
                definition_declarations: value,
            })
            .map_err(|e| invalid(e.to_string()))?,
            candidate,
        )))
    }
    pub fn normalize_initial_value(
        &self,
        id: VariableId,
        value: &mut AuthorValue,
    ) -> Result<(), ProjectCommandError> {
        let var = self
            .variable(id)
            .ok_or_else(|| invalid("initial variable not in current Definition"))?;
        self.state
            .schema_source()
            .normalize_author_value(value, var.data_type, Default::default())
            .map_err(|e| invalid(e.to_string()))?;
        if let AuthorValue::Binding(id) = value {
            let kind = self
                .binding_kind(*id)?
                .ok_or_else(|| invalid("initial binding absent"))?;
            if matches!(var.data_type, PinType::Handle | PinType::Resource)
                && var.data_type
                    != match kind {
                        BindingKind::Resource => PinType::Resource,
                        BindingKind::LocalTarget => PinType::Handle,
                    }
            {
                return Err(invalid("initial binding kind differs"));
            }
        }
        Ok(())
    }
    pub fn binding_kind(&self, id: BindingId) -> Result<Option<BindingKind>, ProjectCommandError> {
        let h = self
            .state
            .headers
            .as_ref()
            .ok_or_else(|| invalid("indexed Definition bindings absent"))?;
        Ok(h.bindings.get(&id).map(|row| {
            row.read(&self.state.base.document.definition().bindings)
                .kind
        }))
    }
}

pub(super) fn decode(
    owner: AssetId,
    value: &serde_json::Value,
) -> Result<Payload, ProjectCommandError> {
    let envelope: Envelope =
        serde::Deserialize::deserialize(value).map_err(|e| invalid(e.to_string()))?;
    envelope.definition_declarations.shape(owner)?;
    Ok(envelope.definition_declarations)
}
impl BlueprintWorkingDefinition {
    /// Actual immutable transition; no original request, identity allocator or
    /// body encode/decode is used. The enclosing owner checks the Slot and host
    /// on the composed result, including when replaying in reverse.
    pub fn transition_declaration_record(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        let p = decode(self.asset(), value)?;
        if p.definition != self.id() || self.state.headers.is_none() || p.edits.is_empty() {
            return Err(invalid("empty, foreign or unindexed Definition transition"));
        }
        let mut out = self.state.as_ref().clone();
        for i in 0..p.edits.len() {
            let e = &p.edits[if reverse { p.edits.len() - 1 - i } else { i }];
            out.install_declaration(e, reverse)?;
        }
        out.finish_declaration_batch(&p.edits, reverse)?;
        let root = Self {
            state: Arc::new(out),
        };
        root.validate_changed_members(&p.edits, reverse)?;
        Ok(root)
    }
    fn validate_changed_members(
        &self,
        edits: &[DeclEdit],
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        let state = self.state.as_ref();
        let base = state.schema_source();
        let keys: BTreeSet<_> = edits.iter().map(|e| e.key).collect();
        if keys.contains(&DeclKey::MainEventGraph) {
            let main = self.main_graph();
            if self.handlers().any(|h| Some(h.graph) != main)
                || self.events().any(|event| {
                    if event.host_event.is_some() && main.is_none() {
                        return true;
                    }
                    event.entry.is_some_and(|entry| {
                        main.and_then(|g| state.node_tables.get(&g))
                            .and_then(|nodes| nodes.get(&entry))
                            .is_none_or(|v| v.node.template != NodeTemplate::BeginPlay)
                    })
                })
            {
                return Err(invalid(
                    "main graph differs from retained event/handler references",
                ));
            }
        }
        for e in edits {
            if let DeclKey::Node(g, n) = e.key {
                fn node(v: &Option<DeclValue>) -> Option<&NodeData> {
                    match v {
                        Some(DeclValue::Node { node, .. }) => Some(node),
                        _ => None,
                    }
                }
                let (a, b) = (node(&e.before), node(&e.after));
                if let (Some(a), Some(b)) = (a, b)
                    && a.template == b.template
                    && a.format_text_arguments == b.format_text_arguments
                    && a.pins == b.pins
                    && a.dynamic_pins == b.dynamic_pins
                {
                    continue;
                }
                for pin in a.into_iter().chain(b).flat_map(|v| &v.pins) {
                    self.check_changed_pin_edges(g, n, *pin)?;
                }
            }
        }
        let mut roles = BTreeSet::new();
        // Only changes that can alter an owning callable invariant trigger the
        // graph check. A title/move/ordinary scalar never scans another graph.
        for e in edits {
            for v in [&e.before, &e.after].into_iter().flatten() {
                match (v, e.key) {
                    (DeclValue::Interface(i), _) if i.kind == InterfaceKind::Function => {
                        if let Some(g) = i.graph {
                            roles.insert(g);
                        }
                    }
                    (DeclValue::Node { node, .. }, DeclKey::Node(g, _))
                        if matches!(
                            node.template,
                            NodeTemplate::FunctionEntry
                                | NodeTemplate::Return
                                | NodeTemplate::BeginPlay
                                | NodeTemplate::EventParameter
                        ) =>
                    {
                        roles.insert(g);
                    }
                    _ => {}
                }
            }
        }
        for g in roles {
            let Some(members) = state.node_tables.get(&g) else {
                continue;
            };
            if !state.indexes().is_function_graph(g) && !edits.iter().any(|e|matches!(if reverse{e.before.as_ref()}else{e.after.as_ref()},Some(DeclValue::Interface(i)) if i.kind==InterfaceKind::Function && i.graph==Some(g))){continue;}
            let i = self
                .interfaces_iter()
                .find(|i| i.kind == InterfaceKind::Function && i.graph == Some(g))
                .ok_or_else(|| invalid("function entry requires its owning function"))?;
            let (mut entries, mut returns) = (0, 0);
            for (_, row) in members.iter() {
                let n = &row.node;
                if n.template == NodeTemplate::BeginPlay
                    || n.template == NodeTemplate::EventParameter
                {
                    return Err(invalid(
                        "callable graph contains an event entry or event parameter",
                    ));
                }
                if matches!(
                    n.template,
                    NodeTemplate::FunctionEntry | NodeTemplate::Return
                ) {
                    if !n.enabled || n.property != NodeProperty::Export(Some(i.id)) {
                        return Err(invalid("callable endpoint owner differs"));
                    }
                    if n.template == NodeTemplate::FunctionEntry {
                        entries += 1;
                    } else {
                        returns += 1;
                    }
                }
            }
            if entries != 1 || returns != 1 {
                return Err(invalid(
                    "function graph requires one enabled entry and return",
                ));
            }
        }
        for key in keys {
            // Compound creation may build and then configure the same new
            // node. Validate its final image once, not an intermediate shape.
            let image = state.declaration(&key)?;
            let current = image.as_ref();
            if let Some(value) = current {
                value.validate_leaf(base)?;
            }
            if current.is_none()
                && state
                    .headers
                    .as_ref()
                    .and_then(|h| h.metadata.consumers(key))
                    .is_some_and(|s| !s.is_empty())
            {
                return Err(invalid("removed Definition record is still referenced"));
            }
            if current.is_none()
                && state
                    .indexes()
                    .declaration_users
                    .as_ref()
                    .and_then(|u| u.refs(key))
                    .is_some_and(|s| !s.is_empty())
            {
                return Err(invalid("removed Definition record still has graph users"));
            }
            let binding = |value: &AuthorValue, ty: PinType| -> Result<(), ProjectCommandError> {
                if let AuthorValue::Binding(id) = value {
                    let kind = self
                        .binding_kind(*id)?
                        .ok_or_else(|| invalid("variable binding source absent"))?;
                    if matches!(ty, PinType::Resource | PinType::Handle)
                        && ty
                            != match kind {
                                BindingKind::Resource => PinType::Resource,
                                BindingKind::LocalTarget => PinType::Handle,
                            }
                    {
                        return Err(invalid("variable binding kind differs"));
                    }
                }
                Ok(())
            };
            match current {
                Some(DeclValue::Local(v)) => {
                    let DeclKey::Local(g, id) = key else {
                        unreachable!()
                    };
                    let h = state
                        .headers
                        .as_ref()
                        .expect("indexed headers")
                        .graphs
                        .get(&g)
                        .ok_or_else(|| invalid("local graph missing"))?;
                    let orig = h.source.map_or(&[][..], |i| {
                        state.base.document.definition().graphs[i].locals.as_slice()
                    });
                    if h.locals
                        .iter()
                        .any(|(other, r)| *other != id && r.read(orig).name == v.name)
                    {
                        return Err(invalid("duplicate graph-local name"));
                    }
                }
                Some(DeclValue::Variable(v)) => binding(&v.default, v.data_type)?,
                Some(DeclValue::Event(v)) => {
                    if v.host_event.as_deref().is_some_and(|h| {
                        h.trim().is_empty() || h.len() > 128 || h == "behavior.custom"
                    }) {
                        return Err(invalid("invalid retained event host provenance"));
                    }
                    if let Some(n) = v.entry {
                        let g = self
                            .main_graph()
                            .ok_or_else(|| invalid("retained event main graph absent"))?;
                        if state
                            .node_tables
                            .get(&g)
                            .and_then(|m| m.get(&n))
                            .is_none_or(|v| v.node.template != NodeTemplate::BeginPlay)
                        {
                            return Err(invalid("retained event entry absent"));
                        }
                    }
                }
                Some(DeclValue::Handler(v)) => {
                    let event = state
                        .current_members
                        .event(v.event)
                        .ok_or_else(|| invalid("handler event absent"))?;
                    if self.main_graph() != Some(v.graph)
                        || event
                            .host_event
                            .as_ref()
                            .is_some_and(|name| name != &v.host_event)
                        || event.entry.is_some_and(|n| n != v.entry)
                        || state
                            .node_tables
                            .get(&v.graph)
                            .and_then(|m| m.get(&v.entry))
                            .is_none_or(|n| n.node.template != NodeTemplate::BeginPlay)
                        || v.target.is_some_and(|b| {
                            self.binding_kind(b).ok() != Some(Some(BindingKind::LocalTarget))
                        })
                    {
                        return Err(invalid("current handler source or slot contract differs"));
                    }
                }
                Some(DeclValue::Node { node, .. }) => {
                    node.validate().map_err(|err| invalid(err.to_string()))?;
                    let DeclKey::Node(g, _) = key else {
                        unreachable!()
                    };
                    if node.template.has_dynamic_signature()
                        && (node.template != NodeTemplate::BeginPlay
                            || !node.dynamic_pins.is_empty())
                        && !matches!(node.property, NodeProperty::HostCall(_))
                    {
                        let lookup = state.current_node_signature_lookup(g, node)?;
                        let no_host: &[blueprint_definition::HostSignature] = &[];
                        let expected = blueprint_definition::node_signature_recipe_from_resolved(
                            &lookup,
                            g,
                            node.into(),
                            no_host,
                        )
                        .and_then(|r| r.emit())
                        .map_err(|err| invalid(err.to_string()))?;
                        if expected != node.dynamic_pins {
                            return Err(invalid("current declaration node signature differs"));
                        }
                    }
                }
                Some(DeclValue::Interface(v)) => {
                    if matches!(
                        v.kind,
                        InterfaceKind::Command | InterfaceKind::Function | InterfaceKind::Task
                    ) && (v.variable.is_some() || v.event.is_some())
                        || v.purity == FunctionPurity::Pure && v.kind != InterfaceKind::Function
                        || v.variable.is_some_and(|id| self.variable(id).is_none())
                        || v.event.is_some_and(|id| self.event(id).is_none())
                        || v.graph.is_some_and(|id| {
                            state
                                .headers
                                .as_ref()
                                .is_none_or(|h| h.graphs.get(&id).is_none())
                        })
                        || v.graph.is_some_and(|id| Some(id) == self.main_graph())
                            && matches!(
                                v.kind,
                                InterfaceKind::Function
                                    | InterfaceKind::Command
                                    | InterfaceKind::Task
                            )
                        || matches!(v.kind, InterfaceKind::Property)
                            && (v.graph.is_some() || v.event.is_some())
                        || matches!(v.kind, InterfaceKind::Event)
                            && (v.graph.is_some() || v.variable.is_some())
                    {
                        return Err(invalid("invalid current interface declaration"));
                    }
                    for p in v.inputs.iter().chain(&v.outputs) {
                        base.validate_type_reference(p.data_type)
                            .map_err(|e| invalid(e.to_string()))?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    pub fn validate_local_library_target<R, L>(
        &self,
        g: GraphId,
        id: NodeId,
        resources: impl Fn(BindingId) -> Option<R>,
        targets: impl Fn(BindingId) -> Option<L>,
        host: &impl crate::behavior::BehaviorHost<R, L>,
    ) -> Result<(), ProjectCommandError> {
        let node = self
            .state
            .node_tables
            .get(&g)
            .and_then(|m| m.get(&id))
            .ok_or_else(|| invalid("library context node absent"))?;
        let NodeProperty::LibraryCall(call) = &node.node.property else {
            return Err(invalid("library context consumer is not a call"));
        };
        let base = self.state.schema_source();
        let (r, t) = match &call.context_target {
            Some(blueprint_definition::LibraryContextTarget::PublicInterface { import }) => {
                let b = base
                    .imports
                    .iter()
                    .find(|d| &d.id == import)
                    .ok_or_else(|| invalid("library context import absent"))?
                    .binding;
                (resources(b).map(|v| (b, v)), None)
            }
            Some(blueprint_definition::LibraryContextTarget::Binding { binding }) => {
                (None, targets(*binding).map(|v| (*binding, v)))
            }
            _ => (None, None),
        };
        crate::behavior::validate_library_node_target(
            base,
            &node.node,
            |id| r.as_ref().filter(|(b, _)| *b == id).map(|(_, v)| v),
            |id| t.as_ref().filter(|(b, _)| *b == id).map(|(_, v)| v),
            host,
        )
    }
}

/// Original command producer scratch. Every sub-operation sees the preceding
/// staged records. Nothing here is retained by the author root or cached for a
/// later operation. The phase A quote covers these path copies independently of
/// the eventual forward/reverse transition.
struct Builder<'a> {
    original: Option<&'a [DeclEdit]>,
    working: Working,
    edits: Vec<DeclEdit>,
}
impl Builder<'_> {
    fn push(&mut self, e: DeclEdit) -> Result<(), ProjectCommandError> {
        if let Some(original) = self.original
            && !original
                .get(self.edits.len())
                .is_some_and(|expected| super::exact_json_eq(expected, &e))
        {
            return Err(invalid("replayed Definition step differs from original"));
        }
        self.working.install_declaration(&e, false)?;
        self.edits.push(e);
        Ok(())
    }
    fn append(&mut self, key: DeclKey, v: DeclValue) -> Result<(), ProjectCommandError> {
        let e = self.working.append_decl(
            key,
            v,
            self.original.and_then(|rows| rows.get(self.edits.len())),
        )?;
        self.push(e)
    }
    fn requested_signature(
        &self,
        graph: GraphId,
        node: &NodeData,
        property: &NodeProperty,
    ) -> Result<Vec<PinDefinition>, ProjectCommandError> {
        let lookup = self.working.current_node_signature_lookup(graph, node)?;
        let mut view = blueprint_definition::SignatureNodeView::from(node);
        view.property = property;
        let no_host: &[blueprint_definition::HostSignature] = &[];
        blueprint_definition::node_signature_recipe_from_resolved(&lookup, graph, view, no_host)
            .and_then(|r| r.emit())
            .map_err(|e| invalid(e.to_string()))
    }
    fn callable(&mut self, request: &SemanticActionRequest) -> Result<(), ProjectCommandError> {
        let d = crate::behavior::fresh_callable(request)?;
        let graph = d.graph.ok_or_else(|| invalid("new callable lacks graph"))?;
        self.append(
            DeclKey::Graph(graph),
            DeclValue::Graph {
                name: d.name.clone(),
            },
        )?;
        self.append(DeclKey::Interface(d.id), DeclValue::Interface(d.clone()))?;
        let (nodes, wire) = if d.kind == InterfaceKind::Function {
            crate::function_layout::new_function_body(&d, |node| {
                self.requested_signature(graph, node, &node.property)
            })?
        } else {
            let entry = NodeData::new(
                crate::behavior::author_identity::confirmed_fresh("behavior")?,
                NodeTemplate::BeginPlay,
            );
            let ret = NodeData::new(
                crate::behavior::author_identity::confirmed_fresh("behavior")?,
                NodeTemplate::Return,
            );
            let p = NodeProperty::Export(Some(d.id));
            let pins = self.requested_signature(graph, &ret, &p)?;
            let appear = NodePresentation::for_node(&ret, [400., 0.]);
            let (ret, rp) = crate::author_signature::configured_target(
                &ret,
                Some(&appear),
                p,
                pins,
                None,
                &|_, _| false,
                &mut |_| crate::behavior::author_identity::confirmed_fresh("signature-pin"),
            )?;
            let exec = ret
                .dynamic_pins
                .iter()
                .position(|p| p.id == "exec")
                .and_then(|i| ret.pins.get(i))
                .ok_or_else(|| invalid("new task return lacks execution pin"))?;
            let wire = ConnectionData {
                from_node: entry.id,
                from_pin: *entry
                    .pins
                    .first()
                    .ok_or_else(|| invalid("new task entry lacks execution pin"))?,
                to_node: ret.id,
                to_pin: *exec,
            };
            let ep = NodePresentation::for_node(&entry, [0., 0.]);
            (
                vec![
                    (entry, ep),
                    (
                        ret,
                        rp.ok_or_else(|| invalid("new task return presentation absent"))?,
                    ),
                ],
                wire,
            )
        };
        for (n, p) in nodes {
            self.append(
                DeclKey::Node(graph, n.id),
                DeclValue::Node {
                    node: n,
                    presentation: Some(p),
                },
            )?;
        }
        self.append(
            DeclKey::Wire(
                graph,
                wire.from_node,
                wire.from_pin,
                wire.to_node,
                wire.to_pin,
            ),
            DeclValue::Wire(wire),
        )
    }
}

impl BlueprintWorkingDefinition {
    pub(crate) fn validate_getters_for_binding<R, L>(
        &self,
        binding: BindingId,
        local: &L,
        host: &impl crate::behavior::BehaviorHost<R, L>,
    ) -> Result<(), ProjectCommandError> {
        let state = &self.state;
        let users = state
            .indexes()
            .declaration_users
            .as_ref()
            .ok_or_else(|| invalid("current binding reverse source absent"))?;
        let Some(users) = users.refs(DeclKey::Binding(binding)) else {
            return Ok(());
        };
        for ((g, id), _) in users.iter() {
            let nodes = state
                .node_tables
                .get(g)
                .ok_or_else(|| invalid("binding graph absent"))?;
            let source = &nodes
                .get(id)
                .ok_or_else(|| invalid("binding node absent"))?
                .node;
            if source.template != NodeTemplate::GetBinding {
                continue;
            }
            let wires = state
                .wires
                .as_ref()
                .and_then(|v| v.graph_if_present(*g))
                .ok_or_else(|| invalid("binding graph wires absent"))?;
            for (i, pin) in source.pins.iter().enumerate() {
                if !source.pin(i).is_some_and(|p| p.id == "out") {
                    continue;
                }
                for (edge, _) in wires
                    .outgoing
                    .get(&(*id, *pin))
                    .into_iter()
                    .flat_map(|a| a.edges.iter())
                {
                    let node = &nodes
                        .get(&edge.to_node)
                        .ok_or_else(|| invalid("bound query absent"))?
                        .node;
                    let NodeProperty::HostCall(property) = &node.property else {
                        continue;
                    };
                    if let Some(
                        op @ (HostOperation::UiGetText
                        | HostOperation::UiGetValue
                        | HostOperation::UiPlotGetViewport),
                    ) = property.operation
                        && node
                            .pin_index(edge.to_pin)
                            .and_then(|i| node.pin(i))
                            .is_some_and(|p| p.id == "target")
                    {
                        host.validate_local_query(local, op)?;
                    }
                }
            }
        }
        Ok(())
    }
    pub(crate) fn validate_host_row<R, L>(
        &self,
        g: GraphId,
        n: NodeId,
        host: &impl crate::behavior::BehaviorHost<R, L>,
    ) -> Result<(), ProjectCommandError> {
        let Some(image) = self.state.node_tables.get(&g).and_then(|m| m.get(&n)) else {
            return Ok(());
        };
        let node = &image.node;
        let NodeProperty::HostCall(call) = &node.property else {
            return Ok(());
        };
        let signatures = match call.operation {
            Some(op) => crate::program_compiler::host_signature_for_operation(
                self.state.schema_source(),
                op,
                &host.host_operation_specs(),
            )
            .map_err(|e| invalid(e.to_string()))?,
            None => vec![],
        };
        let lookup = self.state.current_node_signature_lookup(g, node)?;
        let expected = blueprint_definition::node_signature_recipe_from_resolved(
            &lookup,
            g,
            node.as_ref().into(),
            signatures.as_slice(),
        )
        .and_then(|r| r.emit())
        .map_err(|e| invalid(e.to_string()))?;
        if node.dynamic_pins != expected {
            return Err(invalid("current host node signature differs"));
        }
        Ok(())
    }
}
impl BlueprintWorkingDefinition {
    pub(crate) fn validate_initial_value(
        &self,
        id: VariableId,
        v: &AuthorValue,
    ) -> Result<(), ProjectCommandError> {
        let var = self
            .variable(id)
            .ok_or_else(|| invalid("Slot initial variable missing"))?;
        self.state
            .schema_source()
            .validate_author_value(v, var.data_type, Default::default())
            .map_err(|e| invalid(e.to_string()))?;
        if let AuthorValue::Binding(b) = v {
            let kind = self
                .binding_kind(*b)?
                .ok_or_else(|| invalid("Slot initial value binding missing"))?;
            if matches!(var.data_type, PinType::Handle | PinType::Resource)
                && var.data_type
                    != match kind {
                        BindingKind::Resource => PinType::Resource,
                        BindingKind::LocalTarget => PinType::Handle,
                    }
            {
                return Err(invalid("Slot initial value binding kind differs"));
            }
        }
        Ok(())
    }
    pub(crate) fn validate_event_host_users<'a, R, L: 'a>(
        &self,
        id: EventId,
        local: impl Fn(BindingId) -> Option<&'a L>,
        host: &impl crate::behavior::BehaviorHost<R, L>,
    ) -> Result<(), ProjectCommandError> {
        let Some(event) = self.event(id) else {
            return Ok(());
        };
        let h = self
            .state
            .headers
            .as_ref()
            .ok_or_else(|| invalid("event metadata missing"))?;
        for (k, _) in h
            .metadata
            .consumers(DeclKey::Event(id))
            .into_iter()
            .flat_map(|s| s.iter())
        {
            if let DeclKey::Handler(id) = *k {
                let h = self
                    .handler_row(id)
                    .ok_or_else(|| invalid("event handler missing"))?;
                crate::behavior::validate_handler_target(
                    event,
                    h,
                    h.target.and_then(&local),
                    host,
                )?;
            }
        }
        Ok(())
    }
    pub(crate) fn handler_row(&self, id: HandlerId) -> Option<&EventHandlerDeclaration> {
        self.state.current_members.handler(id)
    }
    pub(crate) fn visit_getter_bindings(
        &self,
        g: GraphId,
        n: NodeId,
        mut visit: impl FnMut(BindingId),
    ) -> Result<(), ProjectCommandError> {
        let Some(nodes) = self.state.node_tables.get(&g) else {
            return Ok(());
        };
        let Some(row) = nodes.get(&n) else {
            return Ok(());
        };
        let node = &row.node;
        let NodeProperty::HostCall(call) = &node.property else {
            return Ok(());
        };
        if !matches!(
            call.operation,
            Some(
                HostOperation::UiGetText
                    | HostOperation::UiGetValue
                    | HostOperation::UiPlotGetViewport
            )
        ) {
            return Ok(());
        }
        let w = self
            .state
            .wires
            .as_ref()
            .and_then(|w| w.graph_if_present(g))
            .ok_or_else(|| invalid("getter graph wires absent"))?;
        for (i, p) in node.pins.iter().enumerate() {
            if !node.pin(i).is_some_and(|p| p.id == "target") {
                continue;
            }
            if let Some(adj) = w.incoming.get(&(n, *p)) {
                adj.edges.try_visit_borrowed(|edge, _| {
                    let from = nodes
                        .get(&edge.from_node)
                        .ok_or_else(|| invalid("getter source node absent"))?;
                    if from.node.template == NodeTemplate::GetBinding
                        && let NodeProperty::Binding(Some(id)) = from.node.property
                    {
                        visit(id);
                    }
                    Ok::<_, ProjectCommandError>(())
                })?;
            }
        }
        Ok(())
    }
}

impl BlueprintWorkingDefinition {
    /// Paired child edits of an already present Inline Attachment. The UI must
    /// apply both halves (and validate its composed host) in one transaction.
    pub fn prepare_handler_records<L: Clone + PartialEq + Serialize>(
        &self,
        attachment: &crate::attachment_working::AttachmentWorking<L>,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        host: &impl crate::behavior::BehaviorHost<cell_project::ProjectDomainAssetReference, L>,
    ) -> Result<
        Option<(serde_json::Value, crate::attachment_working::SlotEffect<L>)>,
        ProjectCommandError,
    > {
        Ok(self
            .prepare_handler_with_candidate(attachment, revision, request, context, host)?
            .map(|(v, e, _)| (v, e)))
    }
    pub fn prepare_handler_with_candidate<L: Clone + PartialEq + Serialize>(
        &self,
        attachment: &crate::attachment_working::AttachmentWorking<L>,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        host: &impl crate::behavior::BehaviorHost<cell_project::ProjectDomainAssetReference, L>,
    ) -> Result<
        Option<(
            serde_json::Value,
            crate::attachment_working::SlotEffect<L>,
            Self,
        )>,
        ProjectCommandError,
    > {
        self.prepare_handler_with_candidate_in(attachment, revision, request, context, host, None)
    }
    pub(super) fn prepare_handler_with_candidate_in<L: Clone + PartialEq + Serialize>(
        &self,
        attachment: &crate::attachment_working::AttachmentWorking<L>,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        host: &impl crate::behavior::BehaviorHost<cell_project::ProjectDomainAssetReference, L>,
        original: Option<&[DeclEdit]>,
    ) -> Result<
        Option<(
            serde_json::Value,
            crate::attachment_working::SlotEffect<L>,
            Self,
        )>,
        ProjectCommandError,
    > {
        use crate::behavior::author_identity::confirmed_fresh;
        if !matches!(
            request.operation.as_str(),
            "behavior.event_handler_ensure" | "behavior.event_handler_bind"
        ) {
            return Ok(None);
        }
        if request.target != crate::behavior::behavior_owner_ref(self.asset().into_raw())
            || context.asset() != self.asset()
            || crate::behavior::author_identity::current_context().as_ref() != Some(context)
            || request.expected_revision != Some(revision)
            || request.dry_run
            || attachment
                .working_definition()
                .is_none_or(|d| !Arc::ptr_eq(&d.state, &self.state))
        {
            return Err(invalid(
                "compound handler source owner/definition/context differs",
            ));
        }
        cell_project::validate_domain_request(
            crate::behavior::behavior_operation_schema_ref(),
            request,
        )?;
        let mut plan = Builder {
            working: self.state.as_ref().clone(),
            original,
            edits: vec![],
        };
        let mut slot = Vec::new();
        let binding = |plan: &mut Builder, slot: &mut Vec<_>, b: BindingDeclaration, target: L| {
            let id = b.id;
            plan.append(DeclKey::Binding(id), DeclValue::Binding(b))?;
            slot.push(crate::attachment_working::SlotEdit::Target {
                id,
                before: None,
                after: Some(target),
            });
            Ok::<_, ProjectCommandError>(id)
        };
        if request.operation.as_str() == "behavior.event_handler_bind" {
            let (extra, row) = crate::behavior::bind_event_plan(
                self.asset().into_raw(),
                self.id(),
                self.main_graph(),
                request,
                host,
                self.handlers(),
                |id| self.handler_row(id),
                |id| self.event(id),
                |id| attachment.target(id),
            )?;
            if let Some((b, l)) = extra {
                binding(&mut plan, &mut slot, b, l)?;
            }
            plan.append(DeclKey::Handler(row.id), DeclValue::Handler(row))?;
        } else {
            let v = crate::behavior::ensure_input(
                self.asset().into_raw(),
                self.id(),
                request,
                host,
                |id| self.event(id),
            )?;
            let existing = self.handlers().find(|h| {
                h.host_event == v.host_event
                    && (v.custom && h.event == v.event_id
                        || v.abstract_binding.is_some() && h.target == v.abstract_binding
                        || !v.custom
                            && v.abstract_binding.is_none()
                            && h.target.and_then(|b| attachment.target(b)) == v.target.as_ref())
            });
            if let Some(h) = existing {
                if let Some(label) = crate::behavior::optional_text(request, "behavior.name")? {
                    let mut e = self
                        .event(h.event)
                        .ok_or_else(|| invalid("retained handler event absent"))?
                        .clone();
                    if e.name != label {
                        e.name = label.into();
                        plan.push(
                            plan.working
                                .replace_decl(DeclKey::Event(e.id), Some(DeclValue::Event(e)))?,
                        )?;
                    }
                }
            } else {
                let hid = confirmed_fresh("behavior")?;
                let graph = match self.main_graph() {
                    Some(g) => g,
                    None => {
                        let g = confirmed_fresh("behavior")?;
                        plan.append(
                            DeclKey::Graph(g),
                            DeclValue::Graph {
                                name: "主事件图".into(),
                            },
                        )?;
                        plan.append(DeclKey::MainEventGraph, DeclValue::MainEventGraph(g))?;
                        g
                    }
                };
                let entry: NodeId = confirmed_fresh("behavior")?;
                // Same entry geometry as the full author operation: only the
                // actual selected canvas is visited, under that operation's quote.
                let y = plan
                    .working
                    .node_tables
                    .get(&graph)
                    .ok_or_else(|| invalid("handler canvas absent"))?
                    .iter()
                    .filter_map(|(_, n)| n.presentation.as_ref())
                    .map(|p| p.position[1] + p.size[1] + 80.)
                    .fold(0_f32, f32::max);
                let mut node = NodeData::new(entry, NodeTemplate::BeginPlay);
                node.title = v.event_name.clone();
                let appearance = NodePresentation::for_node(&node, [0., y]);
                plan.append(
                    DeclKey::Node(graph, entry),
                    DeclValue::Node {
                        node: node.clone(),
                        presentation: Some(appearance.clone()),
                    },
                )?;
                if self.event(v.event_id).is_none() {
                    let ns = cell_id::NamespacedIdGenerator::new(*self.id().as_raw());
                    let parameters = v
                        .specs
                        .into_iter()
                        .map(|p| PortDeclaration {
                            id: ns.derive(format!("event-port/{}/{}", v.event_id, p.name)),
                            name: p.name,
                            data_type: p.data_type,
                        })
                        .collect();
                    plan.append(
                        DeclKey::Event(v.event_id),
                        DeclValue::Event(EventDeclaration {
                            id: v.event_id,
                            host_event: (v.host_event != "behavior.custom")
                                .then(|| v.host_event.clone()),
                            entry: Some(entry),
                            name: v.event_name.clone(),
                            parameters,
                        }),
                    )?;
                }
                let target = if let Some(b) = v.abstract_binding {
                    Some(b)
                } else if let Some(t) = v.target {
                    let b = BindingDeclaration {
                        id: confirmed_fresh("behavior")?,
                        name: format!("{} target", v.event_name),
                        kind: BindingKind::LocalTarget,
                    };
                    Some(binding(&mut plan, &mut slot, b, t)?)
                } else {
                    None
                };
                plan.append(
                    DeclKey::Handler(hid),
                    DeclValue::Handler(EventHandlerDeclaration {
                        id: hid,
                        event: v.event_id,
                        graph,
                        entry,
                        target,
                        host_event: v.host_event,
                    }),
                )?;
                if plan
                    .working
                    .current_members
                    .event(v.event_id)
                    .is_some_and(|e| !e.parameters.is_empty())
                {
                    let pins = plan.requested_signature(graph, &node, &NodeProperty::None)?;
                    let (node, presentation) = crate::author_signature::configured_target(
                        &node,
                        Some(&appearance),
                        NodeProperty::None,
                        pins,
                        None,
                        &|_, _| false,
                        &mut |_| confirmed_fresh("signature-pin"),
                    )?;
                    plan.push(plan.working.replace_decl(
                        DeclKey::Node(graph, entry),
                        Some(DeclValue::Node { node, presentation }),
                    )?)?;
                }
            }
        }
        plan.working.finish_declaration_batch(&plan.edits, false)?;
        let candidate = Self {
            state: Arc::new(plan.working),
        };
        candidate.validate_changed_members(&plan.edits, false)?;
        let p = Payload {
            owner: self.asset(),
            definition: self.id(),
            edits: plan.edits,
        };
        p.shape(self.asset())?;
        Ok(Some((
            serde_json::to_value(Envelope {
                definition_declarations: p,
            })
            .map_err(|e| invalid(e.to_string()))?,
            attachment.slot_effect(slot),
            candidate,
        )))
    }
}
impl BlueprintWorkingDefinition {
    /// Source-side exact match for reversing the first handler of a previously
    /// absent attachment. Check cardinalities before touching a payload: a
    /// later large Definition is rejected without even cloning its cold base.
    pub(crate) fn matches_first_handler(
        &self,
        expected: &BlueprintDefinition,
    ) -> Result<bool, ProjectCommandError> {
        let [g] = expected.graphs.as_slice() else {
            return Ok(false);
        };
        let [n] = g.data.nodes.as_slice() else {
            return Ok(false);
        };
        let [e] = expected.events.as_slice() else {
            return Ok(false);
        };
        let [h] = expected.handlers.as_slice() else {
            return Ok(false);
        };
        if !expected.types.is_empty()
            || !expected.variables.is_empty()
            || !expected.interfaces.is_empty()
            || !expected.imports.is_empty()
            || !expected.library_imports.is_empty()
            || expected.bindings.len() > 1
            || expected.id != self.id()
            || expected.main_event_graph != Some(g.id)
            || self.main_graph() != Some(g.id)
            || !g.locals.is_empty()
            || !g.data.connections.is_empty()
            || g.data.presentation.nodes.len() != 1
            || !g.data.presentation.comments.is_empty()
            || !g.data.presentation.groups.is_empty()
            || !g.data.presentation.group_pins.is_empty()
            || !g.data.presentation.routes.is_empty()
        {
            return Ok(false);
        }
        let state = self.state.as_ref();
        let base = state.schema_source();
        let target = GraphTarget::Definition {
            definition: self.id(),
            graph: g.id,
        };
        let Some(current) = self.graph(target) else {
            return Ok(false);
        };
        let headers = state
            .headers
            .as_ref()
            .ok_or_else(|| invalid("handler birth requires indexed headers"))?;
        if headers.graphs.len() != 1
            || headers.bindings.len() != expected.bindings.len()
            || self.variable_count() != 0
            || self.interface_count() != 0
            || !base.types.is_empty()
            || !base.imports.is_empty()
            || !base.library_imports.is_empty()
            || current.name() != g.name
            || current.locals_iter().len() != 0
            || state.indexes().live_count() != 1
            || state.indexes().presentation_count(g.id) != Some(1)
            || current.connection_count() != 0
            || !state.graph_groups(g.id).is_empty()
            || !state.current_members.comments(g.id).is_empty()
            || !state.current_members.group_pins(g.id).is_empty()
            || current.routes_iter().len() != 0
            || self.events().len() != 1
            || self.handlers().len() != 1
        {
            return Ok(false);
        }
        let Some(node) = current.node(n.id) else {
            return Ok(false);
        };
        Ok(exact_json_eq(n, node)
            && exact_json_eq(
                &g.data.presentation.nodes.get(&n.id),
                &current.node_presentation_override(n.id),
            )
            && self.event(e.id) == Some(e)
            && self.handler_row(h.id) == Some(h)
            && self.bindings_iter().eq(expected.bindings.iter()))
    }
}
#[path = "definition_declaration_budget.rs"]
mod budget;
#[path = "program_input_events.rs"]
pub(super) mod program_input_events;
impl BlueprintWorkingDefinition {
    pub(crate) fn install_first_handler_definition(
        &self,
        d: &BlueprintDefinition,
    ) -> Result<(serde_json::Value, Self), ProjectCommandError> {
        let [g] = d.graphs.as_slice() else {
            return Err(invalid("initial handler graph count"));
        };
        let [node] = g.data.nodes.as_slice() else {
            return Err(invalid("initial handler entry count"));
        };
        let [event] = d.events.as_slice() else {
            return Err(invalid("initial event count"));
        };
        let [handler] = d.handlers.as_slice() else {
            return Err(invalid("initial handler count"));
        };
        if self.id() != d.id
            || self.main_graph() != Some(g.id)
            || handler.graph != g.id
            || handler.entry != node.id
            || handler.event != event.id
            || event.entry != Some(node.id)
            || node.template != NodeTemplate::BeginPlay
            || d.bindings.len() > 1
        {
            return Err(invalid("invalid initial handler graph/entry"));
        }
        let mut plan = Builder {
            working: self.state.as_ref().clone(),
            original: None,
            edits: vec![],
        };
        // Create the source of the entry signature before measuring/installing
        // that actual populated node. All edits belong to one private candidate.
        for b in &d.bindings {
            plan.append(DeclKey::Binding(b.id), DeclValue::Binding(b.clone()))?;
        }
        plan.append(DeclKey::Event(event.id), DeclValue::Event(event.clone()))?;
        plan.append(
            DeclKey::Handler(handler.id),
            DeclValue::Handler(handler.clone()),
        )?;
        plan.append(
            DeclKey::Node(g.id, node.id),
            DeclValue::Node {
                node: node.clone(),
                presentation: g.data.presentation.nodes.get(&node.id).cloned(),
            },
        )?;
        plan.working.finish_declaration_batch(&plan.edits, false)?;
        let state = Self {
            state: Arc::new(plan.working),
        };
        state.validate_changed_members(&plan.edits, false)?;
        let value = serde_json::to_value(Envelope {
            definition_declarations: Payload {
                owner: self.asset(),
                definition: d.id,
                edits: plan.edits,
            },
        })
        .map_err(|e| invalid(e.to_string()))?;
        Ok((value, state))
    }
}
#[path = "definition_declaration_crud.rs"]
pub(super) mod crud;
#[path = "definition_host_budget.rs"]
pub(crate) mod host_budget;
#[path = "definition_host_nodes.rs"]
mod host_nodes;
#[path = "definition_library_install.rs"]
mod library_install;
impl BlueprintWorkingDefinition {
    /// A validated forward transition can restore accepted identities during
    /// history navigation. Proving fresh preparation also requires the
    /// original membership gate on the original source.
    pub(super) fn verify_forward_record_births(
        &self,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        use serde_json::Value;
        if let Some(rows) = delta.get("definition_declarations") {
            let edits = rows["edits"]
                .as_array()
                .ok_or_else(|| invalid("missing verified Definition edits"))?;
            for edit in edits {
                if edit["before"].is_null()
                    && self
                        .state
                        .known_declaration_identity(fee_key(&edit["key"])?)?
                {
                    return Err(invalid("original Definition birth identity already known"));
                }
            }
        } else if let Some(insert) = delta.get("node_insert") {
            let id =
                NodeId::deserialize(&insert["node"]["id"]).map_err(|e| invalid(e.to_string()))?;
            if self.state.indexes().has_known_node(id) {
                return Err(invalid("original node birth identity already known"));
            }
        } else if let Some(patch) = delta.get("pin_shape") {
            fn pins(row: &Value) -> Result<&[Value], ProjectCommandError> {
                row["node"]["pins"]
                    .as_array()
                    .map(Vec::as_slice)
                    .ok_or_else(|| invalid("missing verified PinShape Pins"))
            }
            let pin =
                |raw: &Value| BlueprintPinId::deserialize(raw).map_err(|e| invalid(e.to_string()));
            let old = pins(&patch["before"])?
                .iter()
                .map(pin)
                .collect::<Result<BTreeSet<_>, _>>()?;
            for id in pins(&patch["after"])? {
                let id = pin(id)?;
                if !old.contains(&id) && self.state.indexes().has_known_pin(id) {
                    return Err(invalid("original Pin birth identity already known"));
                }
            }
        }
        Ok(())
    }

    /// Re-run one *original* normalized command under its confirmed context
    /// when an inverse has left retired slots on a semantically equal source.
    /// Only the corresponding exact expected birth row+anchors can cross the
    /// fresh-known guard. Even then the original producer, every candidate
    /// invariant, entire delta and entire Slot effect must compare exactly
    /// before any result leaves this call. This pure comparison confers no
    /// authorization, history ownership or fresh-command acceptance.
    #[allow(clippy::too_many_arguments)]
    pub fn replay_compound_records<L: Clone + Serialize + PartialEq>(
        &self,
        a: &crate::attachment_working::AttachmentWorking<L>,
        revision: u64,
        r: &SemanticActionRequest,
        ctx: &cell_project::ProjectDomainPrepareContext,
        host: &impl crate::behavior::BehaviorHost<cell_project::ProjectDomainAssetReference, L>,
        expected_delta: &serde_json::Value,
        expected_slot: Option<&crate::attachment_working::SlotEffect<L>>,
    ) -> Result<
        Option<(
            Self,
            crate::attachment_working::SlotEffect<L>,
            Option<NodeId>,
        )>,
        ProjectCommandError,
    > {
        let p = decode(self.asset(), expected_delta)?;
        if self.id() != p.definition
            || a.working_definition()
                .is_none_or(|d| !Arc::ptr_eq(&d.state, &self.state))
        {
            return Err(invalid(
                "original compound verification bound to another Definition or Slot",
            ));
        }
        let expected = Some(p.edits.as_slice());
        let (delta, slot, next, primary) = if let Some((d, s, n)) =
            self.prepare_handler_with_candidate_in(a, revision, r, ctx, host, expected)?
        {
            (d, s, n, None)
        } else if let Some((d, s, n, id)) =
            self.prepare_node_host_records_in(a, revision, r, ctx, host, expected)?
        {
            (d, s, n, Some(id))
        } else if let Some((d, s, n)) =
            self.prepare_declaration_mutation_in(a, revision, r, ctx, expected)?
        {
            (d, s, n, None)
        } else if let Some((d, n)) =
            self.prepare_declaration_with_candidate_in(revision, r, ctx, expected)?
        {
            (d, a.slot_effect(Vec::new()), n, None)
        } else if let Some((d, n, id)) =
            self.prepare_builtin_call_install_in(revision, r, ctx, expected)?
        {
            (d, a.slot_effect(Vec::new()), n, Some(id))
        } else {
            return Ok(None);
        };
        if !exact_json_eq(&delta, expected_delta)
            || !match expected_slot {
                Some(s) => exact_json_eq(&slot, s),
                None => slot.records().is_empty(),
            }
        {
            return Err(invalid(
                "original compound action does not reproduce exact delta and whole Slot",
            ));
        }
        Ok(Some((next, slot, primary)))
    }
}

pub(super) fn fee_key(v: &serde_json::Value) -> Result<DeclKey, ProjectCommandError> {
    budget::json_key(v)
}
impl BlueprintWorkingDefinition {
    fn check_changed_pin_edges(
        &self,
        g: GraphId,
        n: NodeId,
        p: BlueprintPinId,
    ) -> Result<(), ProjectCommandError> {
        let state = &self.state;
        let Some(w) = state.wires.as_ref().and_then(|v| v.graph_if_present(g)) else {
            return Ok(());
        };
        for table in [&w.outgoing, &w.incoming] {
            if let Some(adj) = table.get(&(n, p)) {
                adj.edges.try_visit_borrowed(|k, _| {
                    let nodes = state
                        .node_tables
                        .get(&g)
                        .ok_or_else(|| invalid("connection owner missing after rebind"))?;
                    let get = |n, p| {
                        let row = nodes.get(&n)?;
                        let i = row.node.pin_index(p)?;
                        row.node.pin(i)
                    };
                    let a = get(k.from_node, k.from_pin)
                        .ok_or_else(|| invalid("connection source pin missing after rebind"))?;
                    let b = get(k.to_node, k.to_pin).ok_or_else(|| {
                        invalid("connection destination pin missing after rebind")
                    })?;
                    let ty =
                        crate::wire_rules::validate_connection_shape(k.from_node, k.to_node, a, b)
                            .map_err(|e| {
                                invalid(format!(
                                    "incompatible connection after declaration rebind: {e:?}"
                                ))
                            })?;
                    if !state.schema_source().pin_types_compatible(b.data_type, ty)
                        || ty == PinType::Flow
                            && w.outgoing
                                .get(&(k.from_node, k.from_pin))
                                .is_some_and(|s| s.edges.len() > 1)
                        || ty != PinType::Flow
                            && w.incoming
                                .get(&(k.to_node, k.to_pin))
                                .is_some_and(|s| s.edges.len() > 1)
                    {
                        return Err(invalid(
                            "NeedsRebind: current connection type or degree differs",
                        ));
                    }
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
}
pub use budget::SequenceLibraryGrowth;
#[path = "definition_sequence_host_reads.rs"]
mod sequence_host_reads;
