//! Actual host/local constructors over the current graph and owning Slot.
use super::*;
use crate::attachment_working::{AttachmentWorking, SlotEdit, SlotEffect};
use crate::behavior::{BehaviorHost, author_identity::confirmed_fresh};
use cell_project::ProjectDomainAssetReference as Resource;
type Result<T> = std::result::Result<T, ProjectCommandError>;

impl Builder<'_> {
    fn placed_node(
        &self,
        g: GraphId,
        node: NodeData,
        pos: [f32; 2],
        property: NodeProperty,
        host: &[blueprint::HostOperationSpec],
    ) -> Result<(NodeData, Option<NodePresentation>)> {
        let lookup = self.working.current_node_signature_lookup(g, &node)?;
        let mut view = blueprint_definition::SignatureNodeView::from(&node);
        view.property = &property;
        let sig = match &property {
            NodeProperty::HostCall(h) if h.operation.is_some() => {
                crate::program_compiler::host_signature_for_operation(
                    self.working.schema_source(),
                    h.operation.unwrap(),
                    host,
                )
                .map_err(|e| invalid(e.to_string()))?
            }
            _ => vec![],
        };
        let expected = blueprint_definition::node_signature_recipe_from_resolved(
            &lookup,
            g,
            view,
            sig.as_slice(),
        )
        .and_then(|r| r.emit())
        .map_err(|e| invalid(e.to_string()))?;
        crate::author_signature::configured_target(
            &node,
            Some(&NodePresentation::for_node(&node, pos)),
            property,
            expected,
            None,
            &|_, _| false,
            &mut |_| confirmed_fresh("signature-pin"),
        )
    }
    fn append_placed(
        &mut self,
        g: GraphId,
        node: NodeData,
        pos: [f32; 2],
        property: NodeProperty,
        specs: &[blueprint::HostOperationSpec],
    ) -> Result<()> {
        let (node, presentation) = self.placed_node(g, node, pos, property, specs)?;
        self.append(
            DeclKey::Node(g, node.id),
            DeclValue::Node { node, presentation },
        )
    }
    fn y(&self, g: GraphId, gap: f32) -> Result<f32> {
        Ok(self
            .working
            .node_tables
            .get(&g)
            .ok_or_else(|| invalid("target graph missing"))?
            .iter()
            .filter_map(|(_, n)| n.presentation.as_ref())
            .map(|p| p.position[1] + p.size[1] + gap)
            .fold(0_f32, f32::max))
    }
}
impl BlueprintWorkingDefinition {
    /// Returns the actual primary node for this controlled constructor, so a
    /// graph-actions alias never guesses from ordering or scans other nodes.
    pub fn prepare_node_host_records<L: Clone + PartialEq + Serialize>(
        &self,
        attachment: &AttachmentWorking<L>,
        revision: u64,
        r: &SemanticActionRequest,
        ctx: &cell_project::ProjectDomainPrepareContext,
        host: &impl BehaviorHost<Resource, L>,
    ) -> Result<Option<(serde_json::Value, SlotEffect<L>, Self, NodeId)>> {
        self.prepare_node_host_records_in(attachment, revision, r, ctx, host, None)
    }
    pub(super) fn prepare_node_host_records_in<L: Clone + PartialEq + Serialize>(
        &self,
        attachment: &AttachmentWorking<L>,
        revision: u64,
        r: &SemanticActionRequest,
        ctx: &cell_project::ProjectDomainPrepareContext,
        host: &impl BehaviorHost<Resource, L>,
        original: Option<&[DeclEdit]>,
    ) -> Result<Option<(serde_json::Value, SlotEffect<L>, Self, NodeId)>> {
        let op = r.operation.as_str();
        if !matches!(
            op,
            "behavior.local_reference_create" | "behavior.host_node_create"
        ) {
            return Ok(None);
        }
        let Some((
            owner,
            GraphTarget::Definition {
                definition,
                graph: g,
            },
        )) = crate::parse_graph_target(&r.target)
        else {
            return Err(invalid("complete host graph required"));
        };
        if attachment
            .working_definition()
            .is_none_or(|d| !Arc::ptr_eq(&d.state, &self.state))
            || ctx.asset() != self.asset()
            || r.dry_run
            || r.expected_revision != Some(revision)
            || crate::behavior::author_identity::current_context().as_ref() != Some(ctx)
            || owner != self.asset().into_raw()
            || definition != self.id()
            || self
                .state
                .headers
                .as_ref()
                .is_none_or(|h| h.graphs.get(&g).is_none())
        {
            return Err(invalid("host node original graph/owner/source differs"));
        }
        cell_project::validate_domain_request(crate::behavior::behavior_operation_schema_ref(), r)?;
        let mut b = Builder {
            working: self.state.as_ref().clone(),
            original,
            edits: vec![],
        };
        let mut slots = Vec::new();
        let mut binding = |b: &mut Builder, label: &str, target: L| -> Result<BindingId> {
            let id = confirmed_fresh("behavior")?;
            b.append(
                DeclKey::Binding(id),
                DeclValue::Binding(BindingDeclaration {
                    id,
                    name: label.to_owned(),
                    kind: BindingKind::LocalTarget,
                }),
            )?;
            slots.push(SlotEdit::Target {
                id,
                before: None,
                after: Some(target),
            });
            Ok(id)
        };
        let primary = if op == "behavior.local_reference_create" {
            let rtarget = crate::behavior::reference_argument(r, "behavior.target")?
                .ok_or_else(|| invalid("explicit local target required"))?;
            let local = host.local_from_reference(rtarget)?;
            host.validate_local(&local)?;
            let label = crate::behavior::required_text(r, "behavior.name")?;
            let coordinate = |k| {
                let f = match crate::behavior::argument(r, k)? {
                    SemanticValue::Number(v) => *v,
                    SemanticValue::Integer(v) => *v as f64,
                    _ => return Err(invalid("numeric local reference position required")),
                };
                if f.is_finite() && f.abs() <= 1e7 {
                    Ok(f as f32)
                } else {
                    Err(invalid("local reference position out of bounds"))
                }
            };
            let at = [
                coordinate("blueprint.position_x")?,
                coordinate("blueprint.position_y")?,
            ];
            let id = binding(&mut b, label, local)?;
            let n = confirmed_fresh("behavior")?;
            let mut node = NodeData::new(n, NodeTemplate::GetBinding);
            node.title = label.into();
            b.append_placed(g, node, at, NodeProperty::Binding(Some(id)), &[])?;
            n
        } else {
            let operation = crate::behavior::required_text(r, "behavior.operation")?;
            let specs = host.host_operation_specs();
            let spec = specs
                .iter()
                .find(|s| s.operation.identifier() == operation)
                .ok_or_else(|| invalid("operation absent from current host"))?;
            crate::author_signature::validate_new_host_operation(spec.operation)?;
            let p = NodeProperty::HostCall(HostCallProperty {
                operation: Some(spec.operation),
                version: spec.version,
            });
            let position = crate::behavior::optional_node_position(r)?;
            let br = crate::behavior::reference_argument(r, "behavior.binding")?;
            let sr = crate::behavior::reference_argument(r, "behavior.source_node")?;
            if sr.is_some() && br.is_none() {
                return Err(invalid("source node requires a binding"));
            }
            let tr = crate::behavior::reference_argument(r, "behavior.target")?;
            if r.arguments.contains_key("behavior.transform_component") {
                return Err(invalid(
                    "partial transform requires an actual Scene author host",
                ));
            }
            if br.is_some() || tr.is_some() {
                if !matches!(
                    spec.operation,
                    HostOperation::UiGetText
                        | HostOperation::UiGetValue
                        | HostOperation::UiPlotGetViewport
                ) {
                    return Err(invalid("bound UI target requires a getter operation"));
                }
                let y = b.y(g, 60.)?;
                let (target, raw) = if let Some(br) = br {
                    let id = crate::behavior::member_id(br, owner, definition, "bindings")?;
                    if self.binding_kind(id)? != Some(BindingKind::LocalTarget) {
                        return Err(invalid("current binding kind differs"));
                    }
                    let local = attachment
                        .target(id)
                        .ok_or_else(|| invalid("current local binding is empty"))?;
                    host.validate_local(local)?;
                    if host.local_object_kind(local)? != ObjectKind::UiWidget {
                        return Err(invalid("getter needs widget local"));
                    }
                    if let Some(target) = tr
                        && !host.local_matches_reference(local, target)?
                    {
                        return Err(invalid("getter explicit target mismatch"));
                    }
                    host.validate_local_query(local, spec.operation)?;
                    let nodes = self.state.node_tables.get(&g).expect("checked graph");
                    let n = if let Some(sr) = sr {
                        let Some((o, gt, n)) = crate::parse_node_target(sr) else {
                            return Err(invalid("explicit GetBinding node reference required"));
                        };
                        if o != owner
                            || gt
                                != (GraphTarget::Definition {
                                    definition,
                                    graph: g,
                                })
                        {
                            return Err(invalid(
                                "GetBinding reference belongs to a different graph",
                            ));
                        }
                        n
                    } else {
                        nodes
                            .iter()
                            .find_map(|(n, v)| {
                                (v.node.template == NodeTemplate::GetBinding
                                    && v.node.property == NodeProperty::Binding(Some(id)))
                                .then_some(*n)
                            })
                            .ok_or_else(|| invalid("matching GetBinding source absent"))?
                    };
                    if nodes.get(&n).is_none_or(|v| {
                        v.node.template != NodeTemplate::GetBinding
                            || v.node.property != NodeProperty::Binding(Some(id))
                    }) {
                        return Err(invalid("GetBinding source does not read actual binding"));
                    }
                    (n, None)
                } else {
                    let local = host.local_from_reference(tr.unwrap())?;
                    host.validate_local(&local)?;
                    if host.local_object_kind(&local)? != ObjectKind::UiWidget {
                        return Err(invalid("getter needs widget local"));
                    }
                    host.validate_local_query(&local, spec.operation)?;
                    let id = binding(&mut b, "宿主控件", local)?;
                    let n = confirmed_fresh("behavior")?;
                    let mut source = NodeData::new(n, NodeTemplate::GetBinding);
                    source.title = "获取控件".into();
                    (n, Some((id, source)))
                };
                // The ordinary constructor allocates query identity before
                // configuring either node, including any new signature pins.
                let id = confirmed_fresh("behavior")?;
                if let Some((bid, node)) = raw {
                    b.append_placed(g, node, [0., y], NodeProperty::Binding(Some(bid)), &specs)?;
                }
                let mut node = NodeData::new(id, NodeTemplate::HostQuery);
                node.title = match spec.operation {
                    HostOperation::UiGetText => "获取文本",
                    HostOperation::UiPlotGetViewport => "获取绘图视图",
                    _ => "获取值",
                }
                .into();
                b.append_placed(g, node, position.unwrap_or([280., y]), p, &specs)?;
                let pin = |id: NodeId, name: &str| -> Result<BlueprintPinId> {
                    let node = &b
                        .working
                        .node_tables
                        .get(&g)
                        .and_then(|m| m.get(&id))
                        .ok_or_else(|| invalid("getter endpoint absent"))?
                        .node;
                    (0..node.pin_count())
                        .find(|i| node.pin(*i).is_some_and(|p| p.id == name))
                        .and_then(|i| node.pins.get(i).copied())
                        .ok_or_else(|| invalid("getter pin absent"))
                };
                let w = ConnectionData {
                    from_node: target,
                    from_pin: pin(target, "out")?,
                    to_node: id,
                    to_pin: pin(id, "target")?,
                };
                b.append(
                    DeclKey::Wire(g, w.from_node, w.from_pin, w.to_node, w.to_pin),
                    DeclValue::Wire(w),
                )?;
                id
            } else {
                let n = confirmed_fresh("behavior")?;
                let template = match spec.kind {
                    blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
                    blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
                    blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
                };
                let position = match position {
                    Some(p) => p,
                    None => [240., b.y(g, 60.)?],
                };
                b.append_placed(g, NodeData::new(n, template), position, p, &specs)?;
                n
            }
        };
        b.working.finish_declaration_batch(&b.edits, false)?;
        let next = Self {
            state: Arc::new(b.working),
        };
        next.validate_changed_members(&b.edits, false)?;
        let p = Payload {
            owner: self.asset(),
            definition: self.id(),
            edits: b.edits,
        };
        p.shape(self.asset())?;
        Ok(Some((
            serde_json::to_value(Envelope {
                definition_declarations: p,
            })
            .map_err(|e| invalid(e.to_string()))?,
            attachment.slot_effect(slots),
            next,
            primary,
        )))
    }
}
