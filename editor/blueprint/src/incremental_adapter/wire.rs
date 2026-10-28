//! 冻结完整端点，冷重放只能执行同一连接／断开规则，不能借边更新改其它图内容。
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WireAction {
    source: SemanticRef,
    target: Option<SemanticRef>,
}

impl WireAction {
    pub(super) fn from_request(
        request: &SemanticActionRequest,
    ) -> Result<Option<Self>, ProjectCommandError> {
        let target = match request.operation.as_str() {
            "blueprint.pin_connect" => {
                let Some(SemanticValue::Reference(target)) =
                    request.arguments.get(&name("blueprint.target_pin"))
                else {
                    return Err(invalid("connect requires complete target pin Ref"));
                };
                Some(target.as_ref().clone())
            }
            "blueprint.pin_disconnect" => None,
            _ => return Ok(None),
        };
        Ok(Some(Self {
            source: request.target.clone(),
            target,
        }))
    }

    fn resolve<'a>(
        reference: &SemanticRef,
        image: &'a TopologyImage,
        asset: AssetId,
        graph: GraphTarget,
    ) -> Result<(NodeId, BlueprintPinId, &'a PinDefinition), ProjectCommandError> {
        let (owner, target, node, pin) =
            parse_pin_target(reference).ok_or_else(|| invalid("wire requires complete pin Ref"))?;
        if owner != asset.into_raw() || target != graph {
            return Err(invalid("wire owner/definition/graph differs"));
        }
        let data = image
            .data
            .nodes
            .iter()
            .find(|n| n.id == node)
            .ok_or_else(|| invalid("wire node missing"))?;
        let pin = data
            .pin_index(pin)
            .and_then(|i| data.pin(i))
            .ok_or_else(|| invalid("wire pin missing"))?;
        let (_, _, _, id) = parse_pin_target(reference).expect("checked pin Ref");
        Ok((node, id, pin))
    }

    pub(super) fn apply_expected(
        &self,
        image: &mut TopologyImage,
        asset: AssetId,
        graph: GraphTarget,
        operation: &str,
    ) -> Result<(), ProjectCommandError> {
        let (node, pin, source) = Self::resolve(&self.source, image, asset, graph)?;
        let direction = source.direction;
        let flow = source.data_type == PinType::Flow;
        match operation {
            "pin_connect" => {
                let target = self
                    .target
                    .as_ref()
                    .ok_or_else(|| invalid("connect target missing"))?;
                let (to_node, to_pin, destination) = Self::resolve(target, image, asset, graph)?;
                if node == to_node
                    || direction != PinDirection::Output
                    || destination.direction != PinDirection::Input
                {
                    return Err(invalid("wire direction/self connection differs"));
                }
                let new = ConnectionData {
                    from_node: node,
                    from_pin: pin,
                    to_node,
                    to_pin,
                };
                // 类型兼容性由带 owning Definition 的完整 reducer/codec 验证；此处仅核结构。
                if !image.data.connections.contains(&new) {
                    image.data.connections.retain(|edge| {
                        if flow {
                            edge.from_node != node || edge.from_pin != pin
                        } else {
                            edge.to_node != to_node || edge.to_pin != to_pin
                        }
                    });
                    image.data.connections.push(new);
                }
            }
            "pin_disconnect" => {
                if self.target.is_some() {
                    return Err(invalid("disconnect cannot carry a target"));
                }
                image.data.connections.retain(|edge| match direction {
                    PinDirection::Input => edge.to_node != node || edge.to_pin != pin,
                    PinDirection::Output => edge.from_node != node || edge.from_pin != pin,
                });
            }
            _ => return Err(invalid("unknown wire operation")),
        }
        image
            .data
            .presentation
            .routes
            .retain(|_, route| image.data.connections.contains(&route.connection));
        Ok(())
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
