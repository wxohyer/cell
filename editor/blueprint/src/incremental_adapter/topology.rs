//! 普通独立蓝图节点拓扑的可逆前后像。结构编辑有界重建索引；移动仍使用稀疏快路。
use super::*;
#[path = "wire.rs"]
mod wire;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TopologyImage {
    data: GraphData,
    events: Vec<EventDeclaration>,
    handlers: Vec<EventHandlerDeclaration>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TopologyDelta {
    schema_version: u32,
    asset: AssetId,
    graph: SemanticRef,
    /// 独立分支判别，旧字段／移动 delta 的格式保持不变。
    topology: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wire: Option<wire::WireAction>,
    /// 普通节点参数冻结完整请求；旧拓扑载荷省略此字段，保持原字节。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    property: Option<SemanticActionRequest>,
    before: TopologyImage,
    after: TopologyImage,
}
// 冷载荷没有完整 owning Definition，故这里只验证结构；类型来源兼容性由正式重放的完整 codec 校验。
fn validate_graph_shape(
    data: &GraphData,
    limits: DefinitionLimits,
) -> Result<(), ProjectCommandError> {
    if data.nodes.len() > limits.nodes || data.connections.len() > limits.connections {
        return Err(invalid("topology graph budget exceeded"));
    }
    data.presentation
        .validate(data, limits)
        .map_err(|e| invalid(e.to_string()))?;
    let mut nodes = BTreeMap::new();
    let mut pins = BTreeSet::new();
    let mut text = 0usize;
    for node in &data.nodes {
        node.validate().map_err(|e| invalid(e.to_string()))?;
        text = text.saturating_add(node_text(node));
        if nodes.insert(node.id, node).is_some() || node.pins.iter().any(|pin| !pins.insert(*pin)) {
            return Err(invalid("topology duplicate node/pin identity"));
        }
        if text > limits.text_bytes || pins.len() > limits.ports {
            return Err(invalid("topology node budget exceeded"));
        }
    }
    let mut edges = BTreeSet::new();
    let mut flow_sources = BTreeSet::new();
    let mut data_targets = BTreeSet::new();
    for edge in &data.connections {
        let from = nodes
            .get(&edge.from_node)
            .and_then(|n| n.pin_index(edge.from_pin).and_then(|i| n.pin(i)))
            .ok_or_else(|| invalid("topology source pin missing"))?;
        let to = nodes
            .get(&edge.to_node)
            .and_then(|n| n.pin_index(edge.to_pin).and_then(|i| n.pin(i)))
            .ok_or_else(|| invalid("topology target pin missing"))?;
        if edge.from_node == edge.to_node
            || from.direction != PinDirection::Output
            || to.direction != PinDirection::Input
            || !edges.insert((edge.from_node, edge.from_pin, edge.to_node, edge.to_pin))
            || if from.data_type == PinType::Flow {
                !flow_sources.insert((edge.from_node, edge.from_pin))
            } else {
                !data_targets.insert((edge.to_node, edge.to_pin))
            }
        {
            return Err(invalid("topology invalid connection structure"));
        }
    }
    Ok(())
}
impl TopologyDelta {
    fn graph_target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (owner, target) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("topology requires complete graph Ref"))?;
        if owner != self.asset.into_raw() {
            return Err(invalid("topology graph owner differs"));
        }
        Ok(target)
    }
    /// 冷验证与提交使用同一结构规则，不接受借节点编辑改写无关字段的载荷。
    pub(super) fn validate(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        if json_len(self) > MAX_MOVE_DELTA_BYTES {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "topology delta exceeds 4MiB",
            ));
        }
        if self.schema_version != 1 || self.asset != asset {
            return Err(invalid("topology identity/version differs"));
        }
        let GraphTarget::Definition { graph, .. } = self.graph_target()?;
        let limits = DefinitionLimits::default();
        for image in [&self.before, &self.after] {
            validate_graph_shape(&image.data, limits)?;
            if image.events.len() > limits.declarations
                || image.handlers.len() > limits.declarations
            {
                return Err(invalid("topology declaration budget exceeded"));
            }
        }
        let before_ids: BTreeSet<_> = self.before.data.nodes.iter().map(|n| n.id).collect();
        let after_ids: BTreeSet<_> = self.after.data.nodes.iter().map(|n| n.id).collect();
        if !matches!(self.topology.as_str(), "pin_connect" | "pin_disconnect")
            && self.wire.is_some()
        {
            return Err(invalid("node topology cannot carry wire arguments"));
        }
        if (self.topology == "property_set") != self.property.is_some() {
            return Err(invalid("property topology request differs"));
        }
        let mut expected = self.before.clone();
        match self.topology.as_str() {
            "node_create" => {
                if !before_ids.is_subset(&after_ids) || after_ids.len() != before_ids.len() + 1 {
                    return Err(invalid("topology create must append one fresh node"));
                }
                let node = self
                    .after
                    .data
                    .nodes
                    .last()
                    .ok_or_else(|| invalid("created node missing"))?;
                if before_ids.contains(&node.id)
                    || matches!(
                        node.template,
                        NodeTemplate::FunctionEntry | NodeTemplate::Return
                    )
                    || (matches!(
                        node.template,
                        NodeTemplate::BeginPlay | NodeTemplate::EventParameter
                    ) && self
                        .before
                        .data
                        .nodes
                        .iter()
                        .any(|n| n.template == NodeTemplate::FunctionEntry))
                {
                    return Err(invalid("invalid topology create template/identity"));
                }
                // 创建命令仅接受节点种类与位置；字段和签名必须为该种类的正式初始值。
                let default = NodeData::new(node.id, node.template);
                if !exact_json_eq(&default, node) {
                    return Err(invalid("created node differs from template defaults"));
                }
                expected.data.nodes.push(node.clone());
                if let Some(layout) = self.after.data.presentation.nodes.get(&node.id) {
                    if layout
                        .position
                        .iter()
                        .any(|v| !v.is_finite() || v.abs() > 10_000_000.)
                        || layout.size != NodePresentation::for_node(node, layout.position).size
                    {
                        return Err(invalid("created node presentation differs"));
                    }
                    expected
                        .data
                        .presentation
                        .nodes
                        .insert(node.id, layout.clone());
                }
            }
            "nodes_delete" => {
                if !after_ids.is_subset(&before_ids) || after_ids.len() == before_ids.len() {
                    return Err(invalid("topology delete requires existing nodes"));
                }
                let removed: BTreeSet<_> = before_ids.difference(&after_ids).copied().collect();
                if self.before.data.nodes.iter().any(|node| {
                    removed.contains(&node.id)
                        && matches!(
                            node.template,
                            NodeTemplate::FunctionEntry | NodeTemplate::Return
                        )
                }) {
                    return Err(invalid(
                        "function endpoints cannot be deleted independently",
                    ));
                }
                expected.data.nodes.retain(|n| !removed.contains(&n.id));
                expected.data.connections.retain(|edge| {
                    !removed.contains(&edge.from_node) && !removed.contains(&edge.to_node)
                });
                expected
                    .data
                    .presentation
                    .retain_graph(&expected.data.nodes, &expected.data.connections);
                expected
                    .handlers
                    .retain(|h| h.graph != graph || !removed.contains(&h.entry));
                for event in &mut expected.events {
                    if event.entry.is_some_and(|entry| removed.contains(&entry)) {
                        event.entry = None;
                    }
                }
            }
            "pin_connect" | "pin_disconnect" => {
                self.wire
                    .as_ref()
                    .ok_or_else(|| invalid("wire topology arguments missing"))?
                    .apply_expected(
                        &mut expected,
                        self.asset,
                        self.graph_target()?,
                        &self.topology,
                    )?;
            }
            "property_set" => {
                let request = self.property.as_ref().expect("checked property request");
                validate_property_request(request, self.asset, self.graph_target()?)?;
                let (_, _, id) = parse_node_target(&request.target).expect("checked node target");
                let before = self
                    .before
                    .data
                    .nodes
                    .iter()
                    .find(|node| node.id == id)
                    .ok_or_else(|| invalid("property node missing"))?;
                let after = self
                    .after
                    .data
                    .nodes
                    .iter()
                    .find(|node| node.id == id)
                    .ok_or_else(|| invalid("property node disappeared"))?;
                if before.template != after.template || before.id != after.id {
                    return Err(invalid("property cannot replace a node"));
                }
                *expected
                    .data
                    .nodes
                    .iter_mut()
                    .find(|node| node.id == id)
                    .expect("checked node") = after.clone();
                match self.after.data.presentation.nodes.get(&id) {
                    Some(layout) => {
                        expected.data.presentation.nodes.insert(id, layout.clone());
                    }
                    None => {
                        expected.data.presentation.nodes.remove(&id);
                    }
                }
                // 参数缩减可以去掉退休 Pin 的关联边；不能生成或改写其它连接。
                expected
                    .data
                    .connections
                    .retain(|edge| self.after.data.connections.contains(edge));
                if self.before.data.connections.iter().any(|edge| {
                    !self.after.data.connections.contains(edge)
                        && edge.from_node != id
                        && edge.to_node != id
                }) {
                    return Err(invalid("property removes unrelated connections"));
                }
                expected
                    .data
                    .presentation
                    .retain_graph(&expected.data.nodes, &expected.data.connections);
            }
            _ => return Err(invalid("unknown topology operation")),
        }
        if !exact_json_eq(&expected, &self.after) {
            return Err(invalid(
                "topology changes unrelated nodes/edges/declarations/presentation",
            ));
        }
        Ok(())
    }
}

pub(super) fn validate_persisted(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    if json_len(value) > MAX_MOVE_DELTA_BYTES {
        return Err(invalid("topology byte budget exceeded"));
    }
    let delta: TopologyDelta =
        serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))?;
    delta.validate(asset)?;
    if (delta.wire.is_some() || delta.property.is_some())
        && exact_json_eq(&delta.before, &delta.after)
    {
        return Err(invalid("no-op proof cannot enter persistent history"));
    }
    Ok(())
}

fn validate_property_request(
    request: &SemanticActionRequest,
    asset: AssetId,
    graph: GraphTarget,
) -> Result<(), ProjectCommandError> {
    cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
    let (owner, target, _) = parse_node_target(&request.target)
        .ok_or_else(|| invalid("property requires complete node Ref"))?;
    if owner != asset.into_raw()
        || target != graph
        || request.operation.as_str() != "blueprint.property_set"
        || request.dry_run
        || request.expected_revision.is_none()
    {
        return Err(invalid("property request scope/revision differs"));
    }
    let property = crate::project_adapter::argument_text(request, "blueprint.property_name")?;
    if !matches!(
        property,
        "blueprint.title"
            | "blueprint.enabled"
            | "blueprint.value"
            | "blueprint.arguments"
            | "blueprint.print_to_screen"
            | "blueprint.print_to_log"
            | "blueprint.duration"
            | "blueprint.text_color"
            | "blueprint.key"
            | "blueprint.text"
            | "blueprint.comparison"
            | "blueprint.conversion_type"
            | "blueprint.collection_type"
            | "blueprint.collection_count"
            | "blueprint.collection_field"
            | "blueprint.collection_variant"
            | "blueprint.collection_body"
            | "blueprint.symbol"
            | "blueprint.receiver_event"
            | "blueprint.host_signature"
    ) {
        return Err(invalid("该字段尚未接入普通蓝图节点参数持久编辑"));
    }
    Ok(())
}

impl Working {
    fn topology_image(&self, target: GraphTarget) -> Result<TopologyImage, ProjectCommandError> {
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id {
            return Err(invalid("topology definition differs"));
        }
        let mut current = self.base.document.definition().clone();
        self.write_current_members(&mut current);
        self.apply_node_images(&mut current);
        Ok(TopologyImage {
            data: current
                .graph(graph)
                .ok_or_else(|| invalid("topology graph missing"))?
                .clone(),
            events: current.events,
            handlers: current.handlers,
        })
    }
    pub(super) fn prepare_topology(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !matches!(self.base.document, Document::Program(_)) || self.schema != PROGRAM_SCHEMA {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "topology author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("topology request owner/revision/dry-run differs"));
        }
        let (_, target) = parse_graph_target(&request.target)
            .or_else(|| parse_node_target(&request.target).map(|(owner, graph, _)| (owner, graph)))
            .or_else(|| {
                parse_pin_target(&request.target).map(|(owner, graph, _, _)| (owner, graph))
            })
            .ok_or_else(|| invalid("topology requires complete target"))?;
        let before = self.topology_image(target)?;
        if request.operation.as_str() == "blueprint.property_set" {
            validate_property_request(request, asset, target)?;
        }
        let applied = crate::program_adapter::apply(
            asset,
            &self.encode(),
            revision,
            request,
            &Default::default(),
        )?;
        let document = decode_program(&applied.bytes)?;
        let definition = document
            .attachment
            .inline_definition()
            .ok_or_else(|| invalid("inline topology required"))?;
        let GraphTarget::Definition { graph, .. } = target;
        let delta = TopologyDelta {
            schema_version: 1,
            asset,
            graph: graph_semantic_ref(asset.into_raw(), target),
            topology: match request.operation.as_str() {
                "blueprint.node_create" => "node_create",
                "blueprint.pin_connect" => "pin_connect",
                "blueprint.pin_disconnect" => "pin_disconnect",
                "blueprint.property_set" => "property_set",
                _ => "nodes_delete",
            }
            .into(),
            wire: wire::WireAction::from_request(request)?,
            property: (request.operation.as_str() == "blueprint.property_set")
                .then(|| request.clone()),
            before,
            after: TopologyImage {
                data: definition
                    .graph(graph)
                    .ok_or_else(|| invalid("topology graph missing"))?
                    .clone(),
                events: definition.events.clone(),
                handlers: definition.handlers.clone(),
            },
        };
        delta.validate(asset)?;
        if json_len(&applied.diff) + json_len(&applied.reverse_diff) > MAX_MOVE_DIFF_BYTES {
            return Err(invalid("topology semantic diff budget exceeded"));
        }
        if (delta.wire.is_some() || delta.property.is_some())
            && exact_json_eq(&delta.before, &delta.after)
        {
            if !applied.diff.changes.is_empty() || !applied.reverse_diff.changes.is_empty() {
                return Err(invalid("unchanged wire image has nonempty semantic diff"));
            }
            // 仅返回临时证明；持久解码器不接受 wire_noop。
            return Ok(Some(ProjectDomainDeltaResult {
                delta: if delta.property.is_some() {
                    serde_json::json!({"property_noop": delta})
                } else {
                    serde_json::json!({"wire_noop": delta})
                },
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            }));
        }
        // 再以正式 transition 验证候选；不让新节点只存在于提交前的字节投影。
        let next = self.apply_topology(&delta, false)?;
        if next.encode() != applied.bytes {
            return Err(invalid("topology candidate changes outside target graph"));
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff: applied.diff,
            reverse_diff: applied.reverse_diff,
        }))
    }
    pub(super) fn apply_topology(
        &self,
        delta: &TopologyDelta,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if !matches!(self.base.document, Document::Program(_)) || self.schema != PROGRAM_SCHEMA {
            return Err(invalid("topology only supports standalone programs"));
        }
        delta.validate(self.base.asset)?;
        let target = delta.graph_target()?;
        let (before, after) = if reverse {
            (&delta.after, &delta.before)
        } else {
            (&delta.before, &delta.after)
        };
        if !exact_json_eq(&self.topology_image(target)?, before) {
            return Err(invalid("topology previous image differs"));
        }
        let GraphTarget::Definition { graph, .. } = target;
        if let Some(request) = &delta.property {
            // 即使在 Undo 方向，也从冻结前像重新执行同一个正式 reducer。
            // 完整 owning Definition 提供真实类型/声明；冷准入的形状检查不是语义证明。
            let original = self.base.document.with_definition(|definition| {
                self.write_current_members(definition);
                self.apply_node_images(definition);
                definition
                    .graphs
                    .iter_mut()
                    .find(|g| g.id == graph)
                    .expect("checked graph")
                    .data = delta.before.data.clone();
                definition.events.clone_from(&delta.before.events);
                definition.handlers.clone_from(&delta.before.handlers);
            });
            let replay = crate::program_adapter::apply(
                self.base.asset,
                &original,
                request
                    .expected_revision
                    .expect("checked property revision"),
                request,
                &Default::default(),
            )?;
            let expected = self.base.document.with_definition(|definition| {
                self.write_current_members(definition);
                self.apply_node_images(definition);
                definition
                    .graphs
                    .iter_mut()
                    .find(|g| g.id == graph)
                    .expect("checked graph")
                    .data = delta.after.data.clone();
                definition.events.clone_from(&delta.after.events);
                definition.handlers.clone_from(&delta.after.handlers);
            });
            if replay.bytes != expected {
                return Err(invalid("property topology differs from its formal reducer"));
            }
        }
        let bytes = self.base.document.with_definition(|definition| {
            self.write_current_members(definition);
            self.apply_node_images(definition);
            definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .expect("checked graph")
                .data = after.data.clone();
            definition.events.clone_from(&after.events);
            definition.handlers.clone_from(&after.handlers);
        });
        // 与冷重开共用完整校验；重建后的 stable-ID 索引可继续接受移动和删除。
        open_program(self.base.asset, &bytes)?
            .ok_or_else(|| invalid("topology resident state missing"))
    }
}

#[cfg(test)]
#[path = "topology_tests.rs"]
mod tests;
