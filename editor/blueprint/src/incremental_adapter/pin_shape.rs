//! Current sparse PinShape1. Original request/birth and exact target images
//! bind one configuration; only its actual wire and group-interface closure is
//! recorded. Full graph/attachment images are not a protocol variant.
use super::*;
use crate::property_pin_birth::{PinIdentitySource, PropertyPinBirth, object};
use serde::{Deserializer, de::Visitor};
use wire_kernel::{RemovedRun, WireRemoval};
use wire_state::{EdgeKey, GraphWireState};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PinImage {
    #[serde(deserialize_with = "object")]
    pub(super) node: NodeData,
    #[serde(deserialize_with = "required_option")]
    pub(super) presentation: Option<NodePresentation>,
}
fn required_option<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GroupPinChange {
    pub(super) group: PresentationId,
    #[serde(deserialize_with = "required_option")]
    pub(super) before: Option<Vec<blueprint_definition::GroupPin>>,
    #[serde(deserialize_with = "required_option")]
    pub(super) after: Option<Vec<blueprint_definition::GroupPin>>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PinShapeDelta {
    schema_version: u32,
    asset: AssetId,
    graph: SemanticRef,
    pin_shape: Patch,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Patch {
    request: SemanticActionRequest,
    birth: Option<PropertyPinBirth>,
    before: PinImage,
    after: PinImage,
    before_pin_count: usize,
    before_group_pin_count: usize,
    removal: WireRemoval,
    group_pins: Vec<GroupPinChange>,
}
impl<'de> Deserialize<'de> for PinShapeDelta {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            schema_version: u32,
            asset: AssetId,
            #[serde(deserialize_with = "strict_ref")]
            graph: SemanticRef,
            #[serde(deserialize_with = "object")]
            pin_shape: Patch,
        }
        let f: Fields = object(d)?;
        if f.schema_version != 1 {
            return Err(serde::de::Error::custom("unsupported PinShape version"));
        }
        Ok(Self {
            schema_version: f.schema_version,
            asset: f.asset,
            graph: f.graph,
            pin_shape: f.pin_shape,
        })
    }
}
impl<'de> Deserialize<'de> for Patch {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            #[serde(deserialize_with = "strict_request")]
            request: SemanticActionRequest,
            #[serde(deserialize_with = "required_birth")]
            birth: Option<PropertyPinBirth>,
            #[serde(deserialize_with = "object")]
            before: PinImage,
            #[serde(deserialize_with = "object")]
            after: PinImage,
            before_pin_count: usize,
            before_group_pin_count: usize,
            #[serde(deserialize_with = "object")]
            removal: WireRemoval,
            group_pins: Vec<GroupPinChange>,
        }
        let f: Fields = object(d)?;
        Ok(Self {
            request: f.request,
            birth: f.birth,
            before: f.before,
            after: f.after,
            before_pin_count: f.before_pin_count,
            before_group_pin_count: f.before_group_pin_count,
            removal: f.removal,
            group_pins: f.group_pins,
        })
    }
}
fn strict_ref<'de, D: Deserializer<'de>>(decoder: D) -> Result<SemanticRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        kind: cell_semantics::SemanticName,
        #[serde(deserialize_with = "object")]
        identity: Identity,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Identity {
        identity: String,
        document: cell_id::CellId,
        path: cell_semantics::SemanticPath,
    }
    let fields: Fields = object(decoder)?;
    if fields.identity.identity != "document_path" {
        return Err(serde::de::Error::custom(
            "PinShape requires document_path identity",
        ));
    }
    Ok(SemanticRef {
        kind: fields.kind,
        identity: cell_semantics::SemanticIdentity::DocumentPath {
            document: fields.identity.document,
            path: fields.identity.path,
        },
    })
}
fn strict_request<'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<SemanticActionRequest, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        request_id: cell_semantics::SemanticRequestId,
        #[serde(deserialize_with = "strict_ref")]
        target: SemanticRef,
        operation: cell_semantics::SemanticName,
        arguments: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
        expected_revision: u64,
        dry_run: bool,
    }
    let fields: Fields = object(decoder)?;
    Ok(SemanticActionRequest {
        request_id: fields.request_id,
        target: fields.target,
        operation: fields.operation,
        arguments: fields.arguments,
        expected_revision: Some(fields.expected_revision),
        dry_run: fields.dry_run,
    })
}
fn required_birth<'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<Option<PropertyPinBirth>, D::Error> {
    struct Birth;
    impl<'de> Visitor<'de> for Birth {
        type Value = Option<PropertyPinBirth>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("null or strict property Pin birth object")
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
            PropertyPinBirth::deserialize(decoder).map(Some)
        }
    }
    decoder.deserialize_option(Birth)
}

impl PinShapeDelta {
    pub(super) fn target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (owner, target) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("PinShape complete graph Ref required"))?;
        if owner != self.asset.into_raw() {
            return Err(invalid("PinShape owner differs"));
        }
        Ok(target)
    }
    fn fresh(&self) -> bool {
        self.pin_shape
            .after
            .node
            .pins
            .iter()
            .any(|p| !self.pin_shape.before.node.pins.contains(p))
    }
    fn is_noop(&self) -> bool {
        exact_json_eq(&self.pin_shape.before, &self.pin_shape.after)
            && self.pin_shape.removal.runs.is_empty()
            && self.pin_shape.group_pins.is_empty()
    }
    fn validate_scope(&self) -> Result<(), ProjectCommandError> {
        let p = &self.pin_shape;
        let a = &p.before.node;
        let b = &p.after.node;
        let property = if p.request.operation.as_str() == "blueprint.property_set" {
            Some(crate::project_adapter::argument_text(
                &p.request,
                "blueprint.property_name",
            )?)
        } else {
            None
        };
        if property != Some("blueprint.title") && a.title != b.title {
            return Err(invalid("PinShape changes unrelated node title"));
        }
        if property != Some("blueprint.enabled") && a.enabled != b.enabled {
            return Err(invalid("PinShape changes unrelated enabled state"));
        }
        if property != Some("blueprint.arguments")
            && a.format_text_arguments != b.format_text_arguments
        {
            return Err(invalid("PinShape changes unrelated format arity"));
        }
        if matches!(
            property,
            Some("blueprint.title" | "blueprint.enabled" | "blueprint.arguments")
        ) && !exact_json_eq(&a.property, &b.property)
        {
            return Err(invalid("PinShape changes unrelated node property"));
        }
        if property.is_some_and(crate::author_signature::signature_preserving_property)
            && (a.pins != b.pins
                || a.dynamic_pins != b.dynamic_pins
                || !exact_json_eq(&p.before.presentation, &p.after.presentation))
        {
            return Err(invalid(
                "PinShape preserving field changes signature/layout",
            ));
        }
        if property.is_none() {
            let (NodeProperty::LibraryCall(a), NodeProperty::LibraryCall(b)) =
                (&a.property, &b.property)
            else {
                return Err(invalid("PinShape mode property kind"));
            };
            if a.import != b.import
                || a.function_id != b.function_id
                || a.context_target != b.context_target
                || !exact_json_eq(&a.input_overrides, &b.input_overrides)
                || !exact_json_eq(&a.parameter_overrides, &b.parameter_overrides)
            {
                return Err(invalid("PinShape mode changes unrelated library fields"));
            }
        }
        Ok(())
    }
    fn validate(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        if self.schema_version != 1 || self.asset != asset {
            return Err(invalid("PinShape identity/version"));
        }
        let target = self.target()?;
        let p = &self.pin_shape;
        if parse_node_target(&p.request.target)
            != Some((asset.into_raw(), target, p.before.node.id))
            || p.before.node.id != p.after.node.id
            || p.before.node.template != p.after.node.template
            || p.request.expected_revision.is_none()
            || p.request.dry_run
            || !matches!(
                p.request.operation.as_str(),
                "blueprint.property_set" | "blueprint.library_error_mode"
            )
        {
            return Err(invalid("PinShape request/target identity differs"));
        }
        cell_project::validate_domain_request(
            behavior::behavior_operation_schema_ref(),
            &p.request,
        )?;
        for image in [&p.before, &p.after] {
            if image.presentation.as_ref().is_some_and(|p| !p.validate()) {
                return Err(invalid("PinShape target presentation geometry"));
            }
            image.node.validate().map_err(|e| invalid(e.to_string()))?;
        }
        if p.before_pin_count > DefinitionLimits::default().ports
            || p.before.node.pins.len() > p.before_pin_count
            || p.before_pin_count - p.before.node.pins.len() + p.after.node.pins.len()
                > DefinitionLimits::default().ports
            || self.fresh() != p.birth.is_some()
        {
            return Err(invalid("PinShape exact Pin counts/birth"));
        }
        if p.removal.before_edge_count > DefinitionLimits::default().connections
            || p.removal.before_route_count > p.removal.before_edge_count
        {
            return Err(invalid("PinShape wire counts"));
        }
        let retired: BTreeSet<_> = p
            .before
            .node
            .pins
            .iter()
            .filter(|id| !p.after.node.pins.contains(id))
            .copied()
            .collect();
        let mut edges = BTreeSet::new();
        for run in &p.removal.runs {
            if run.edges.is_empty() {
                return Err(invalid("PinShape empty wire run"));
            }
            for edge in &run.edges {
                if !edges.insert(EdgeKey::from(edge))
                    || !((edge.from_node == p.before.node.id && retired.contains(&edge.from_pin))
                        || (edge.to_node == p.before.node.id && retired.contains(&edge.to_pin)))
                {
                    return Err(invalid("PinShape unrelated/duplicate edge"));
                }
            }
        }
        if edges.len() > p.removal.before_edge_count {
            return Err(invalid("PinShape removed edge count"));
        }
        let mut routes = BTreeSet::new();
        for route in &p.removal.routes {
            if !routes.insert(route.id)
                || !route.validate_geometry()
                || !edges.contains(&EdgeKey::from(&route.connection))
            {
                return Err(invalid("PinShape unrelated/duplicate route"));
            }
        }
        if routes.len() > p.removal.before_route_count {
            return Err(invalid("PinShape removed route count"));
        }
        if p.before_group_pin_count > DefinitionLimits::default().connections {
            return Err(invalid("PinShape original group Pin count limit"));
        }
        let mut group_entries = 0usize;
        let mut groups = BTreeSet::new();
        for row in &p.group_pins {
            for pins in [row.before.as_ref(), row.after.as_ref()]
                .into_iter()
                .flatten()
            {
                let mut unique = BTreeSet::new();
                if pins.iter().any(|pin| !unique.insert(*pin)) {
                    return Err(invalid("PinShape duplicate exposed group Pin"));
                }
            }
            group_entries = group_entries
                .checked_add(row.before.as_ref().map_or(0, Vec::len))
                .ok_or_else(|| invalid("PinShape group entry count overflow"))?;
            if !groups.insert(row.group) || row.before.is_none() {
                return Err(invalid("PinShape group row identity"));
            }
            if row.before.as_ref().is_some_and(|pins| {
                pins.iter().any(|pin| {
                    pin.node == p.before.node.id && !p.before.node.pins.contains(&pin.pin)
                })
            }) {
                return Err(invalid("PinShape group row names unknown original Pin"));
            }
            let mut expected = row.before.clone().unwrap();
            crate::author_signature::retain_group_pin_row(
                &mut expected,
                p.before.node.id,
                &p.after.node.pins,
            );
            let expected = (!expected.is_empty()).then_some(expected);
            if row.before == row.after || expected != row.after {
                return Err(invalid("PinShape group row is not exact retirement"));
            }
        }
        if group_entries > p.before_group_pin_count {
            return Err(invalid("PinShape group row counts exceed original"));
        }
        self.validate_scope()?;
        if node_budget::compact_count(self)? > MAX_MOVE_DELTA_BYTES as u64 {
            return Err(invalid("PinShape delta budget"));
        }
        Ok(())
    }
}
fn keys(value: &serde_json::Value, expected: &[&str]) -> Result<(), ProjectCommandError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid("PinShape strict object required"))?;
    if object.len() != expected.len() || expected.iter().any(|k| !object.contains_key(*k)) {
        return Err(invalid("PinShape exact fields differ"));
    }
    Ok(())
}
pub(super) fn decode(
    asset: AssetId,
    value: &serde_json::Value,
    persistent: bool,
) -> Result<PinShapeDelta, ProjectCommandError> {
    keys(value, &["schema_version", "asset", "graph", "pin_shape"])?;
    let p = &value["pin_shape"];
    keys(
        p,
        &[
            "request",
            "birth",
            "before",
            "after",
            "before_pin_count",
            "before_group_pin_count",
            "removal",
            "group_pins",
        ],
    )?;
    for image in [&p["before"], &p["after"]] {
        keys(image, &["node", "presentation"])?;
    }
    for image in [&p["before"], &p["after"]] {
        if !image["presentation"].is_null() {
            keys(&image["presentation"], &["position", "size"])?;
        }
        if !image["node"].is_object() {
            return Err(invalid("PinShape node object required"));
        }
        if let Some(pins) = image["node"]
            .get("dynamic_pins")
            .and_then(serde_json::Value::as_array)
        {
            for pin in pins {
                let fields = pin
                    .as_object()
                    .ok_or_else(|| invalid("PinShape dynamic Pin object required"))?;
                if fields.contains_key("port") {
                    keys(pin, &["id", "label", "data_type", "direction", "port"])?;
                } else {
                    keys(pin, &["id", "label", "data_type", "direction"])?;
                }
            }
        }
    }
    keys(
        &p["removal"],
        &["before_edge_count", "before_route_count", "runs", "routes"],
    )?;
    for run in p["removal"]["runs"]
        .as_array()
        .ok_or_else(|| invalid("PinShape runs array"))?
    {
        keys(run, &["left", "right", "edges"])?;
        for edge in run["edges"]
            .as_array()
            .ok_or_else(|| invalid("PinShape edges array"))?
        {
            keys(edge, &["from_node", "from_pin", "to_node", "to_pin"])?;
        }
    }
    for route in p["removal"]["routes"]
        .as_array()
        .ok_or_else(|| invalid("PinShape routes array"))?
    {
        keys(route, &["id", "connection", "points", "name"])?;
        keys(
            &route["connection"],
            &["from_node", "from_pin", "to_node", "to_pin"],
        )?;
    }
    for row in p["group_pins"]
        .as_array()
        .ok_or_else(|| invalid("PinShape group rows array"))?
    {
        keys(row, &["group", "before", "after"])?;
        for side in ["before", "after"] {
            if !row[side].is_null() {
                for pin in row[side]
                    .as_array()
                    .ok_or_else(|| invalid("PinShape group Pins array"))?
                {
                    keys(pin, &["node", "pin"])?;
                }
            }
        }
    }
    let delta: PinShapeDelta =
        serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))?;
    delta.validate(asset)?;
    if persistent && delta.is_noop() {
        return Err(invalid("PinShape no-op cannot persist"));
    }
    Ok(delta)
}
pub(crate) fn validate_persisted(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    decode(asset, value, true).map(|_| ())
}

impl Working {
    fn pin_image(&self, reference: &SemanticRef) -> Result<PinImage, ProjectCommandError> {
        let (_, image) = self.image(reference)?;
        Ok(PinImage {
            node: image.node.as_ref().clone(),
            presentation: image.presentation,
        })
    }
    /// Replays only the actual target through the original author rule sources.
    fn configure_pin_target(
        &self,
        request: &SemanticActionRequest,
        before: &PinImage,
        birth: Option<&PropertyPinBirth>,
    ) -> Result<PinImage, ProjectCommandError> {
        let (_, target, node_id) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("PinShape complete node Ref"))?;
        let GraphTarget::Definition { graph, .. } = target;
        // The full oracle decodes/validates its original owning Definition
        // before mutation. Match that rule for an inverse's frozen target too;
        // NodeData::validate alone does not prove its resolved signature.
        crate::author_signature::validate_configured_types(self.schema_source(), &before.node)?;
        if before.node.template.has_dynamic_signature()
            && (before.node.template != NodeTemplate::BeginPlay
                || !before.node.dynamic_pins.is_empty())
            && (!matches!(&before.node.property,NodeProperty::HostCall(call) if call.operation.is_none())
                || !before.node.dynamic_pins.is_empty())
        {
            let expected = self.emit_signature_for(graph, (&before.node).into())?;
            if before.node.dynamic_pins != expected {
                return Err(invalid("PinShape original signature NeedsRebind"));
            }
        }
        if self.requires_enabled(&request.target, graph, before.node.template)
            && !before.node.enabled
        {
            return Err(invalid("PinShape original required endpoint disabled"));
        }
        let identity = PinIdentitySource::ProgramConfirmed(birth);
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("PinShape wire roots missing"))?
            .graph(graph);
        let has = |node, pin| {
            wires
                .outgoing
                .get(&(node, pin))
                .is_some_and(|a| !a.edges.is_empty())
                || wires
                    .incoming
                    .get(&(node, pin))
                    .is_some_and(|a| !a.edges.is_empty())
        };
        let mut fresh = |slot| identity.fresh_pin(request, slot);
        let (node, presentation) = if request.operation.as_str() == "blueprint.library_error_mode" {
            let mode = crate::library_error_authoring::parse_error_mode(
                crate::project_adapter::argument(request, "blueprint.error_mode")?,
            )?;
            crate::library_error_authoring::mode_candidate_with_allocator(
                self.schema_source(),
                graph,
                &before.node,
                before.presentation.as_ref(),
                mode,
                None,
                &has,
                &mut fresh,
            )?
        } else {
            let property =
                crate::project_adapter::argument_text(request, "blueprint.property_name")?;
            let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
            if matches!(
                property,
                "blueprint.library_input"
                    | "blueprint.library_parameter"
                    | "blueprint.library_context"
            ) {
                crate::author_signature::configured_library_field_target_with_bindings(
                    self.schema_source(),
                    &before.node,
                    before.presentation.as_ref(),
                    property,
                    value,
                    |id| self.current_binding_kind(id),
                )?
            } else if crate::author_signature::signature_preserving_property(property) {
                crate::author_signature::configured_scalar_target(
                    &before.node,
                    before.presentation.as_ref(),
                    self.base.asset.into_raw(),
                    target,
                    request,
                    &self.base.registry,
                )?
            } else if property == "blueprint.arguments" {
                crate::author_signature::configured_format_target(
                    &before.node,
                    before.presentation.as_ref(),
                    crate::author_signature::format_arguments(value)?,
                    &mut fresh,
                )?
            } else {
                let field = crate::author_signature::typed_signature_field(property)?;
                let editor = || {
                    self.editor(&NodeImage {
                        node: Arc::new(before.node.clone()),
                        presentation: before.presentation.clone(),
                    })
                };
                let environment = self
                    .base
                    .environment
                    .as_ref()
                    .ok_or_else(|| invalid("PinShape environment missing"))?;
                if field != crate::inspector_schema::Field::CollectionCount {
                    let matches = if self.headers.is_some() {
                        let lease = BlueprintWorkingDefinition {
                            state: Arc::new(self.clone()),
                        };
                        let graph = lease
                            .graph(target)
                            .ok_or_else(|| invalid("current signature-choice graph absent"))?;
                        if field == crate::inspector_schema::Field::Symbol
                            && let Some(crate::inspector_schema::SymbolChoiceFamily::Scoped(kind)) =
                                crate::inspector_schema::symbol_choice_family(&before.node.property)
                        {
                            crate::inspector_schema::current_scoped_symbol_matches(
                                kind,
                                before.node.template,
                                self.schema_source(),
                                &lease,
                                &graph,
                                value,
                            )
                        } else {
                            crate::inspector_schema::current_signature_choices(
                                &editor().nodes[0],
                                field,
                                self.schema_source(),
                                environment.catalog(),
                                &lease,
                                &graph,
                            )
                            .iter()
                            .any(|choice| &choice.value == value)
                        }
                    } else {
                        crate::inspector_schema::signature_choices(
                            &editor().nodes[0],
                            field,
                            self.base.asset.into_raw(),
                            target,
                            self.schema_source(),
                            environment.catalog(),
                        )
                        .iter()
                        .any(|choice| &choice.value == value)
                    };
                    if !matches {
                        return Err(invalid("typed selection stale/unavailable/foreign owner"));
                    }
                }
                let projected = crate::author_signature::project_signature_property(
                    &before.node,
                    property,
                    value,
                )?;
                let crate::author_signature::ProjectedSignatureProperty::OwnedInline(property) =
                    projected
                else {
                    return Err(invalid("PinShape requires an actual signature property"));
                };
                if !before.node.template.has_dynamic_signature() {
                    crate::author_signature::configured_static_target(
                        &before.node,
                        before.presentation.as_ref(),
                        property,
                    )?
                } else {
                    let mut view = blueprint_definition::SignatureNodeView::from(&before.node);
                    view.property = &property;
                    let expected = self.emit_signature_for(graph, view)?;
                    let owning = if self.indexes().is_function_graph(graph)
                        && matches!(
                            before.node.template,
                            NodeTemplate::FunctionEntry | NodeTemplate::Return
                        ) {
                        match before.node.property {
                            NodeProperty::Export(Some(id)) => Some(id),
                            _ => return Err(invalid("current function role invalid")),
                        }
                    } else {
                        None
                    };
                    crate::author_signature::configured_target(
                        &before.node,
                        before.presentation.as_ref(),
                        property,
                        expected,
                        owning,
                        &has,
                        &mut fresh,
                    )?
                }
            }
        };
        if node.id != node_id {
            return Err(invalid("PinShape target mismatch"));
        }
        crate::author_signature::validate_configured_types(self.schema_source(), &node)?;
        self.validate_library_context(&node.property)?;
        Ok(PinImage { node, presentation })
    }
    fn plan_pin_closure(
        &self,
        target: GraphTarget,
        before: &PinImage,
        after: &PinImage,
    ) -> Result<(WireRemoval, Vec<GroupPinChange>), ProjectCommandError> {
        let GraphTarget::Definition { graph, .. } = target;
        let node = before.node.id;
        let retired: BTreeSet<_> = before
            .node
            .pins
            .iter()
            .filter(|p| !after.node.pins.contains(p))
            .copied()
            .collect();
        let wires = self
            .wires
            .as_ref()
            .ok_or_else(|| invalid("PinShape wire source missing"))?
            .graph(graph);
        let mut remove = BTreeSet::new();
        let mut groups = BTreeSet::new();
        for pin in &retired {
            for table in [&wires.incoming, &wires.outgoing] {
                if let Some(a) = table.get(&(node, *pin)) {
                    remove.extend(a.edges.iter().map(|(k, _)| *k));
                }
            }
            if let Some(refs) = self.current_members.references.pin_refs(graph, node, *pin) {
                groups.extend(refs.iter().map(|(g, _)| *g));
            }
        }
        let removal = wire_kernel::plan_removal(wires, &remove)?;
        let mut changed = Vec::new();
        for group in groups {
            let old = self
                .current_members
                .group_pins(graph)
                .get(&group)
                .ok_or_else(|| invalid("PinShape group reverse locator missing row"))?;
            let mut new = old.clone();
            crate::author_signature::retain_group_pin_row(&mut new, node, &after.node.pins);
            changed.push(GroupPinChange {
                group,
                before: Some(old.clone()),
                after: (!new.is_empty()).then_some(new),
            });
        }
        Ok((removal, changed))
    }
}

impl Working {
    fn validate_pin_neighbors(
        &self,
        target: GraphTarget,
        before: &PinImage,
        after: &PinImage,
    ) -> Result<(), ProjectCommandError> {
        if before.node.pins == after.node.pins
            && before.node.dynamic_pins == after.node.dynamic_pins
        {
            return Ok(());
        }
        let GraphTarget::Definition { graph, .. } = target;
        let wires = self.wires.as_ref().unwrap().graph(graph);
        let mut keys = BTreeSet::new();
        for pin in &before.node.pins {
            for table in [&wires.incoming, &wires.outgoing] {
                if let Some(a) = table.get(&(before.node.id, *pin)) {
                    keys.extend(a.edges.iter().map(|(k, _)| *k));
                }
            }
        }
        for key in keys {
            let from = if key.from_node == after.node.id {
                &after.node
            } else {
                self.node_tables
                    .get(&graph)
                    .and_then(|m| m.get(&key.from_node))
                    .map(|i| i.node.as_ref())
                    .ok_or_else(|| invalid("PinShape source peer missing"))?
            };
            let to = if key.to_node == after.node.id {
                &after.node
            } else {
                self.node_tables
                    .get(&graph)
                    .and_then(|m| m.get(&key.to_node))
                    .map(|i| i.node.as_ref())
                    .ok_or_else(|| invalid("PinShape target peer missing"))?
            };
            let source = from.pin_index(key.from_pin).and_then(|i| from.pin(i));
            let destination = to.pin_index(key.to_pin).and_then(|i| to.pin(i));
            if (key.from_node == after.node.id && source.is_none())
                || (key.to_node == after.node.id && destination.is_none())
            {
                continue;
            }
            let (Some(source), Some(destination)) = (source, destination) else {
                return Err(invalid("PinShape peer Pin missing"));
            };
            let ty =
                crate::wire_rules::validate_connection_shape(from.id, to.id, source, destination)
                    .map_err(|e| invalid(format!("PinShape wire shape: {e:?}")))?;
            if !self
                .schema_source()
                .pin_types_compatible(destination.data_type, ty)
            {
                return Err(invalid("PinShape surviving wire type provenance differs"));
            }
        }
        Ok(())
    }
    pub(super) fn prepare_pin_shape(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&PropertyPinBirth>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_pin_shape_capture(asset, revision, request, birth, None)
    }
    pub(super) fn prepare_pin_shape_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&PropertyPinBirth>,
        mut candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !self.indexed_definition() {
            return Ok(None);
        }
        if asset != self.base.asset
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("PinShape source/revision differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, target, _) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("PinShape full node target"))?;
        let before = self.pin_image(&request.target)?;
        let after = self.configure_pin_target(request, &before, birth)?;
        self.validate_pin_neighbors(target, &before, &after)?;
        let (removal, group_pins) = self.plan_pin_closure(target, &before, &after)?;
        let fresh = after
            .node
            .pins
            .iter()
            .any(|pin| !before.node.pins.contains(pin));
        if after
            .node
            .pins
            .iter()
            .any(|pin| !before.node.pins.contains(pin) && self.indexes().has_known_pin(*pin))
        {
            return Err(invalid(
                "new property Pin identity already known (including retired)",
            ));
        }
        let delta = PinShapeDelta {
            schema_version: 1,
            asset,
            graph: graph_semantic_ref(asset.into_raw(), target),
            pin_shape: Patch {
                request: request.clone(),
                birth: if fresh { birth.copied() } else { None },
                before,
                after,
                before_pin_count: self.indexes().live_pin_count(),
                before_group_pin_count: self.current_members.group_pin_count(match target {
                    GraphTarget::Definition { graph, .. } => graph,
                }),
                removal,
                group_pins,
            },
        };
        delta.validate(asset)?;
        if delta.is_noop() {
            return Ok(Some(ProjectDomainDeltaResult {
                delta: serde_json::json!({"property_noop":delta}),
                diff: SemanticDiff::default(),
                reverse_diff: SemanticDiff::default(),
            }));
        }
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("author revision exhausted"))?;
        let next = self.apply_pin_shape(&delta, false)?;
        let (diff, reverse_diff) = self.pin_shape_diffs(&delta, &next, revision)?;
        if node_budget::sum(&[
            node_budget::compact_count(&diff)?,
            node_budget::compact_count(&reverse_diff)?,
        ])? > MAX_MOVE_DIFF_BYTES as u64
        {
            return Err(invalid("PinShape paired Diff budget"));
        }
        capture_definition_candidate(candidate, next);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
    pub(super) fn apply_pin_shape(
        &self,
        delta: &PinShapeDelta,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        delta.validate(self.base.asset)?;
        let target = delta.target()?;
        let GraphTarget::Definition { definition, graph } = target;
        if !self.indexed_definition() || definition != self.base.document.definition().id {
            return Err(invalid("PinShape owning source differs"));
        }
        let p = &delta.pin_shape;
        let (expected, replacement) = if reverse {
            (&p.after, &p.before)
        } else {
            (&p.before, &p.after)
        };
        if !exact_json_eq(&self.pin_image(&p.request.target)?, expected) {
            return Err(invalid("PinShape current exact target differs"));
        }
        let expected_count = if reverse {
            p.before_pin_count - p.before.node.pins.len() + p.after.node.pins.len()
        } else {
            p.before_pin_count
        };
        let group_delta = p
            .group_pins
            .iter()
            .map(|row| {
                row.before.as_ref().map_or(0, Vec::len) - row.after.as_ref().map_or(0, Vec::len)
            })
            .sum::<usize>();
        let group_count = if reverse {
            p.before_group_pin_count - group_delta
        } else {
            p.before_group_pin_count
        };
        if self.current_members.group_pin_count(graph) != group_count {
            return Err(invalid("PinShape actual group Pin count differs"));
        }
        if self.indexes().live_pin_count() != expected_count {
            return Err(invalid("PinShape actual current Pin count differs"));
        }
        if !reverse {
            let after = self.configure_pin_target(&p.request, &p.before, p.birth.as_ref())?;
            if !exact_json_eq(&after, &p.after) {
                return Err(invalid("PinShape differs from original target rules/birth"));
            }
            self.validate_pin_neighbors(target, &p.before, &p.after)?;
            let (removal, groups) = self.plan_pin_closure(target, &p.before, &p.after)?;
            if !exact_json_eq(&removal, &p.removal) || !exact_json_eq(&groups, &p.group_pins) {
                return Err(invalid("PinShape actual affected closure differs"));
            }
        }
        let old_wires = self.wires.as_ref().unwrap();
        let mut wires = old_wires.graph(graph).clone();
        wires.edit_stats = Default::default();
        let removed = p.removal.runs.iter().map(|r| r.edges.len()).sum::<usize>();
        if reverse {
            if wires.edges.len() != p.removal.before_edge_count - removed
                || wires.routes.len() != p.removal.before_route_count - p.removal.routes.len()
            {
                return Err(invalid("PinShape inverse wire counts differ"));
            }
            wire_kernel::restore_edges(&mut wires, &p.removal.runs)?;
            for route in &p.removal.routes {
                if self
                    .current_members
                    .comments(graph)
                    .get(&route.id)
                    .is_some()
                    || self
                        .groups
                        .get(&graph)
                        .is_some_and(|g| g.get(&route.id).is_some())
                {
                    return Err(invalid(
                        "PinShape restored route presentation identity collides",
                    ));
                }
                wires.insert_route(route)?;
            }
        } else {
            if wires.edges.len() != p.removal.before_edge_count
                || wires.routes.len() != p.removal.before_route_count
            {
                return Err(invalid("PinShape actual wire counts differ"));
            }
            wire_kernel::remove(&mut wires, &p.removal.runs, &p.removal.routes)?;
        }
        if wires.route_points > DefinitionLimits::default().connections.saturating_mul(4)
            || self
                .current_members
                .fixed_presentation_text(graph)
                .checked_add(wires.presentation_text_bytes as u64)
                .is_none_or(|n| n > DefinitionLimits::default().text_bytes as u64)
        {
            return Err(invalid("PinShape restored presentation budget"));
        }
        let (roots, graph_work) = if removed == 0 && p.removal.routes.is_empty() {
            (old_wires.clone(), CollectionEditStats::default())
        } else {
            old_wires.replacing(graph, wires.clone())?
        };
        let removed_edges: Vec<_> = p.removal.runs.iter().flat_map(|r| r.edges.iter()).collect();
        let mut indexes = self.indexes().wire_references(
            graph,
            &removed_edges,
            None,
            &p.removal.routes,
            reverse,
        )?;
        let mut index_work = indexes.edit_work();
        indexes = indexes.group_pin_references(
            graph,
            p.group_pins.iter().map(|r| {
                if reverse {
                    (r.after.as_deref(), r.before.as_deref())
                } else {
                    (r.before.as_deref(), r.after.as_deref())
                }
            }),
        )?;
        index_work = index_work
            .checked_add(indexes.edit_work())
            .map_err(|_| invalid("PinShape index work overflow"))?;
        let key = (graph, p.before.node.id);
        self.check_node_raw_domain(&replacement.node)?;
        indexes = indexes.replaced(key, Some(&expected.node), Some(&replacement.node), reverse)?;
        indexes.set_projection(
            key,
            node_projection_metrics::measure_body(
                self.base.asset,
                self.schema_source(),
                graph,
                &replacement.node,
                &self.base.registry,
                indexes
                    .node_compact_bytes(key)
                    .ok_or_else(|| invalid("PinShape record fee missing"))? as u64,
                self.base.environment.as_ref().unwrap().row_schema(),
                self.signature_metrics.as_ref().unwrap(),
                |_| Ok(()),
            )?,
        )?;
        indexes.update_presentation(
            graph,
            expected.presentation.is_some(),
            replacement.presentation.is_some(),
        )?;
        index_work = index_work
            .checked_add(indexes.edit_work())
            .map_err(|_| invalid("PinShape index work overflow"))?;
        let mut current = self.current_members.clone();
        let mut group_work = CollectionEditStats::default();
        for row in &p.group_pins {
            let (before, after) = if reverse {
                (row.after.as_deref(), row.before.as_deref())
            } else {
                (row.before.as_deref(), row.after.as_deref())
            };
            let _group = self
                .groups
                .get(&graph)
                .and_then(|groups| groups.get(&row.group))
                .ok_or_else(|| invalid("PinShape group row owner missing"))?;
            if let Some(pins) = after {
                for pin in pins {
                    let data = if pin.node == replacement.node.id {
                        &replacement.node
                    } else {
                        self.node_tables
                            .get(&graph)
                            .and_then(|m| m.get(&pin.node))
                            .map(|i| i.node.as_ref())
                            .ok_or_else(|| invalid("PinShape group row peer missing"))?
                    };
                    let member = self
                        .current_members
                        .references
                        .node_refs((graph, pin.node))
                        .is_some_and(|refs| {
                            refs.get(&node_indexes::AttachmentRef::Group(row.group))
                                .is_some()
                        });
                    if !member || data.pin_index(pin.pin).is_none() {
                        return Err(invalid("PinShape group row complete Pin identity missing"));
                    }
                }
            }
            let (next, work) = current.replace_group_pins(graph, row.group, before, after)?;
            current = next;
            group_work = group_work
                .checked_add(work)
                .map_err(|_| invalid("PinShape group work overflow"))?;
        }
        let old_image = NodeImage {
            node: Arc::new(expected.node.clone()),
            presentation: expected.presentation.clone(),
        };
        let new_image = NodeImage {
            node: Arc::new(replacement.node.clone()),
            presentation: replacement.presentation.clone(),
        };
        let (members, member_work) = self
            .node_tables
            .get(&graph)
            .unwrap()
            .replace_exact(
                &key.1,
                &old_image,
                Arc::new(new_image.clone()),
                MemberBudget::UNRESTRICTED,
            )
            .map_err(|_| invalid("PinShape exact current member differs"))?;
        let (node_tables, table_work) = self.node_tables.inserted(graph, members);
        let (changed_nodes, dirty_work) = if self.base_image(key) == Some(&new_image) {
            self.changed_nodes.removed(&key)
        } else {
            self.changed_nodes.inserted(key, ())
        };
        let text = self
            .text_bytes
            .checked_sub(node_text(&expected.node))
            .and_then(|n| n.checked_add(node_text(&replacement.node)))
            .filter(|n| *n <= DefinitionLimits::default().text_bytes)
            .ok_or_else(|| invalid("PinShape text budget"))?;
        let mut next = self.clone();
        next.node_tables = node_tables;
        next.changed_nodes = changed_nodes;
        next.node_indexes = Some(indexes);
        next.wires = Some(roots);
        next.current_members = current;
        next.text_bytes = text;
        next.collection_edit_stats = member_work
            .checked_add(table_work)
            .and_then(|w| w.checked_add(dirty_work))
            .and_then(|w| w.checked_add(index_work))
            .and_then(|w| w.checked_add(group_work))
            .and_then(|w| w.checked_add(graph_work))
            .and_then(|w| w.checked_add(wires.edit_stats))
            .map_err(|_| invalid("PinShape work overflow"))?;
        let change = self.pin_shape_bytes(delta, reverse)?;
        next.encoded_upper_bound = (self.encoded_upper_bound as i128)
            .checked_add(if reverse { -change } else { change })
            .filter(|n| *n >= 0 && *n <= MAX_BODY_BYTES as i128)
            .ok_or_else(|| invalid("PinShape canonical byte budget"))?
            as usize;
        next.refresh_retained_native()?;
        if reverse {
            let after = next.configure_pin_target(&p.request, &p.before, p.birth.as_ref())?;
            next.validate_pin_neighbors(target, &p.before, &p.after)?;
            let (removal, groups) = next.plan_pin_closure(target, &p.before, &p.after)?;
            if !exact_json_eq(&after, &p.after)
                || !exact_json_eq(&removal, &p.removal)
                || !exact_json_eq(&groups, &p.group_pins)
            {
                return Err(invalid("PinShape inverse original rules/closure differ"));
            }
        }
        Ok(next)
    }
}

fn map_row_bytes<T: Serialize>(
    key: PresentationId,
    before: Option<&T>,
    after: Option<&T>,
    count: usize,
) -> Result<i128, ProjectCommandError> {
    let value = |v: &T| pretty_record_contribution(v, 18) as i128;
    let fixed = serde_json::to_string(&key)
        .map_err(|e| invalid(e.to_string()))?
        .len() as i128
        + 22;
    Ok(match (before, after) {
        (Some(a), Some(b)) => value(b) - value(a),
        (None, Some(b)) => value(b) + fixed + if count == 0 { 16 } else { 0 },
        (Some(a), None) => -value(a) - fixed - if count == 1 { 16 } else { 0 },
        _ => 0,
    })
}
impl Working {
    fn pin_shape_bytes(
        &self,
        delta: &PinShapeDelta,
        reverse: bool,
    ) -> Result<i128, ProjectCommandError> {
        let p = &delta.pin_shape;
        let GraphTarget::Definition { graph, .. } = delta.target()?;
        let mut bytes = pretty_record_contribution(&p.after.node, 16) as i128
            - pretty_record_contribution(&p.before.node, 16) as i128;
        let current = self
            .indexes()
            .presentation_count(graph)
            .ok_or_else(|| invalid("PinShape presentation count source missing"))?;
        let before_count = if reverse {
            current
                .checked_add(usize::from(p.before.presentation.is_some()))
                .and_then(|n| n.checked_sub(usize::from(p.after.presentation.is_some())))
        } else {
            Some(current)
        }
        .ok_or_else(|| invalid("PinShape presentation count underflow"))?;
        // NodeId and PresentationId have distinct typed prefixes. Use the actual
        // NodeId for this node-map key rather than fabricating a presentation ID.
        let key = serde_json::to_string(&p.before.node.id)
            .map_err(|e| invalid(e.to_string()))?
            .len() as i128
            + 22;
        let pv = |v: &NodePresentation| pretty_record_contribution(v, 18) as i128;
        bytes += match (&p.before.presentation, &p.after.presentation) {
            (Some(a), Some(b)) => pv(b) - pv(a),
            (None, Some(b)) => pv(b) + key + if before_count == 0 { 16 } else { 0 },
            (Some(a), None) => -pv(a) - key - if before_count == 1 { 16 } else { 0 },
            _ => 0,
        };
        bytes += wire_kernel::removal_byte_change(
            p.removal.before_edge_count,
            p.removal.before_route_count,
            &p.removal.runs,
            &p.removal.routes,
        )?;
        let removed = p.group_pins.iter().filter(|r| r.after.is_none()).count();
        let mut count =
            self.current_members.group_pins(graph).len() + if reverse { removed } else { 0 };
        for row in &p.group_pins {
            bytes += map_row_bytes(row.group, row.before.as_ref(), row.after.as_ref(), count)?;
            if row.after.is_none() {
                count -= 1;
            }
        }
        Ok(bytes)
    }
    fn pin_shape_diffs(
        &self,
        delta: &PinShapeDelta,
        next: &Working,
        revision: u64,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let target = delta.target()?;
        let p = &delta.pin_shape;
        let GraphTarget::Definition { graph, .. } = target;
        let family = |state: &Working, image: &PinImage, rev| {
            let editor =
                crate::author_signature::target_editor(&image.node, image.presentation.as_ref());
            BlueprintSemanticAdapter::new_for_graph(
                state.base.asset.into_raw(),
                target,
                rev,
                &editor,
                &state.base.registry,
            )
            .author_node_family_snapshot(state.schema_source(), &image.node)
            .ok_or_else(|| invalid("PinShape current family row missing"))
        };
        let a = family(self, &p.before, revision)?;
        let b = family(next, &p.after, revision + 1)?;
        let mut forward =
            cell_semantics::diff_complete_snapshots(&a, &b).map_err(|e| invalid(e.to_string()))?;
        let mut backward =
            cell_semantics::diff_complete_snapshots(&b, &a).map_err(|e| invalid(e.to_string()))?;
        let node_ref = p.request.target.clone();
        let mut add =
            |target: SemanticRef, field: &str, before: Option<String>, after: Option<String>| {
                if before == after {
                    return;
                }
                forward.changes.push(SemanticChange::PropertyChanged {
                    target: target.clone(),
                    property: name(field),
                    before: before.clone().map(SemanticValue::Text),
                    after: after.clone().map(SemanticValue::Text),
                });
                backward.changes.insert(
                    0,
                    SemanticChange::PropertyChanged {
                        target,
                        property: name(field),
                        before: after.map(SemanticValue::Text),
                        after: before.map(SemanticValue::Text),
                    },
                );
            };
        add(
            node_ref.clone(),
            "behavior.node_record",
            Some(serde_json::to_string(&p.before.node).map_err(|e| invalid(e.to_string()))?),
            Some(serde_json::to_string(&p.after.node).map_err(|e| invalid(e.to_string()))?),
        );
        add(
            node_ref,
            "behavior.node_presentation",
            Some(
                serde_json::to_string(&p.before.presentation)
                    .map_err(|e| invalid(e.to_string()))?,
            ),
            Some(serde_json::to_string(&p.after.presentation).map_err(|e| invalid(e.to_string()))?),
        );
        for row in &p.group_pins {
            add(
                crate::graph_address::group_pins_record_semantic_ref(
                    self.base.asset.into_raw(),
                    target,
                    row.group,
                ),
                "behavior.group_pins_record",
                row.before
                    .as_ref()
                    .map(|v| serde_json::to_string(v).unwrap()),
                row.after
                    .as_ref()
                    .map(|v| serde_json::to_string(v).unwrap()),
            );
        }
        let keys = wire_kernel::affected_keys(&p.removal.runs);
        let before = self.wires.as_ref().unwrap().graph(graph);
        let after = next.wires.as_ref().unwrap().graph(graph);
        forward.changes.extend(
            wire_kernel::records_diff(
                self.base.asset,
                target,
                &keys,
                &p.removal.routes,
                before,
                after,
                false,
            )?
            .changes,
        );
        backward.changes.extend(
            wire_kernel::records_diff(
                self.base.asset,
                target,
                &keys,
                &p.removal.routes,
                before,
                after,
                true,
            )?
            .changes,
        );
        Ok((forward, backward))
    }
}
impl PinShapeDelta {
    pub(crate) fn graph_target(&self) -> Result<GraphTarget, ProjectCommandError> {
        self.target()
    }
    pub(crate) fn target_node(&self) -> NodeId {
        self.pin_shape.before.node.id
    }
    pub(crate) fn before_node(&self) -> &NodeData {
        &self.pin_shape.before.node
    }
    pub(crate) fn after_node(&self) -> &NodeData {
        &self.pin_shape.after.node
    }
    pub(crate) fn removed_edges(&self) -> impl Iterator<Item = &ConnectionData> {
        self.pin_shape
            .removal
            .runs
            .iter()
            .flat_map(|r| r.edges.iter())
    }
    pub(crate) fn neighbor_edges(&self) -> impl Iterator<Item = EdgeKey> + '_ {
        self.pin_shape
            .removal
            .runs
            .iter()
            .flat_map(|r| r.left.into_iter().chain(r.right))
    }
    pub(crate) fn removed_routes(&self) -> &[WireRoute] {
        &self.pin_shape.removal.routes
    }
    pub(crate) fn group_pin_changes(
        &self,
    ) -> impl Iterator<
        Item = (
            PresentationId,
            Option<&[blueprint_definition::GroupPin]>,
            Option<&[blueprint_definition::GroupPin]>,
        ),
    > {
        self.pin_shape
            .group_pins
            .iter()
            .map(|r| (r.group, r.before.as_deref(), r.after.as_deref()))
    }
}

#[cfg(test)]
#[path = "pin_shape_tests.rs"]
mod tests;
