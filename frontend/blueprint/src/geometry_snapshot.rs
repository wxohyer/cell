//! 可丢弃、有界的几何一致性证明，独立于作者或展示 Arc 生命周期。
//! 字段有意与 organization_view::same_geometry 对齐；不保留作者值、历史、声明正文或图强引用。
use crate::blueprint_paint::BlueprintPaint;
use blueprint_editor::{
    BlueprintConnection, BlueprintEditor, BlueprintNode, ConnectionData, GroupPin, NodeId,
    NodeTemplate, PinDefinition, PresentationId,
};
use math::Vec2;
use std::collections::BTreeMap;

/// 不保留图强引用的有界几何证明，用于连线、平移和命中缓存复用。
pub(crate) struct GeometrySnapshot {
    nodes: Vec<NodeGeometry>,
    connections: Vec<BlueprintConnection>,
    group_pins: BTreeMap<PresentationId, Vec<GroupPin>>,
    groups: BTreeMap<PresentationId, GroupGeometry>,
    routes: BTreeMap<PresentationId, RouteGeometry>,
}
/// 节点位置、尺寸、模板及影响几何的 Pin 签名快照，不保存作者标量内容。
struct NodeGeometry {
    id: NodeId,
    template: NodeTemplate,
    position: Vec2,
    size: Vec2,
    projected_size: Vec2,
    headerless_formula: bool,
    constant_size: Option<Vec2>,
    format_text_arguments: usize,
    dynamic_pins: Vec<PinDefinition>,
}
/// 折叠组成员、父组及矩形快照，用于检测组织几何变化。
struct GroupGeometry {
    members: Vec<NodeId>,
    parent: Option<PresentationId>,
    position: [f32; 2],
    size: [f32; 2],
}
/// 作者连线、路由点和命名模式的局部几何快照。
struct RouteGeometry {
    connection: ConnectionData,
    points: Vec<[f32; 2]>,
    named: bool,
}
impl GeometrySnapshot {
    pub(crate) fn capture(document: &BlueprintEditor) -> Option<Self> {
        // 范围最广的消费者是现有命中缓存；克隆可变长字段前先限制自有几何数量，超限安全放弃记忆。
        if document.nodes.len() > 4096 || document.connections.len() > 16384 {
            return None;
        }
        const MAX_BYTES: usize = 16 * 1024 * 1024;
        let mut bytes = 0usize;
        let mut add = |count: usize, width: usize| -> Option<()> {
            bytes = bytes.checked_add(count.checked_mul(width)?)?;
            (bytes <= MAX_BYTES).then_some(())
        };
        add(document.nodes.len(), std::mem::size_of::<NodeGeometry>())?;
        add(
            document.connections.len(),
            std::mem::size_of::<BlueprintConnection>(),
        )?;
        for node in &document.nodes {
            add(
                node.dynamic_pins.len(),
                std::mem::size_of::<PinDefinition>(),
            )?;
            for pin in &node.dynamic_pins {
                add(pin.id.len(), 1)?;
                add(pin.label.len(), 1)?;
            }
        }
        // 除可变载荷外，也计入保守的 BTree 条目开销。
        add(
            document.presentation.groups.len(),
            std::mem::size_of::<GroupGeometry>() + 128,
        )?;
        add(document.presentation.group_pins.len(), 160)?;
        add(
            document.presentation.routes.len(),
            std::mem::size_of::<RouteGeometry>() + 128,
        )?;
        for group in document.presentation.groups.values() {
            add(group.members.len(), std::mem::size_of::<NodeId>())?;
        }
        for pins in document.presentation.group_pins.values() {
            add(pins.len(), std::mem::size_of::<GroupPin>())?;
        }
        for route in document.presentation.routes.values() {
            add(route.points.len(), std::mem::size_of::<[f32; 2]>())?;
        }
        Some(Self {
            nodes: document
                .nodes
                .iter()
                .map(|node| NodeGeometry {
                    id: node.id,
                    template: node.template,
                    position: node.position,
                    size: node.size,
                    projected_size: BlueprintPaint::projected_size(node),
                    headerless_formula: BlueprintPaint::headerless_formula(node),
                    constant_size: BlueprintPaint::constant_size(node),
                    format_text_arguments: node.format_text_arguments,
                    dynamic_pins: node.dynamic_pins.clone(),
                })
                .collect(),
            connections: document.connections.clone(),
            group_pins: document.presentation.group_pins.clone(),
            groups: document
                .presentation
                .groups
                .iter()
                .map(|(id, group)| {
                    (
                        *id,
                        GroupGeometry {
                            members: group.members.clone(),
                            parent: group.parent,
                            position: group.position,
                            size: group.size,
                        },
                    )
                })
                .collect(),
            routes: document
                .presentation
                .routes
                .iter()
                .map(|(id, route)| {
                    (
                        *id,
                        RouteGeometry {
                            connection: route.connection.clone(),
                            points: route.points.clone(),
                            named: route.name.is_some(),
                        },
                    )
                })
                .collect(),
        })
    }
    pub(crate) fn matches(&self, document: &BlueprintEditor) -> bool {
        self.nodes.len() == document.nodes.len()
            && self
                .nodes
                .iter()
                .zip(&document.nodes)
                .all(|(a, b)| a.matches(b))
            && self.connections == document.connections
            && self.group_pins == document.presentation.group_pins
            && self.groups.len() == document.presentation.groups.len()
            && self.groups.iter().all(|(id, a)| {
                document.presentation.groups.get(id).is_some_and(|b| {
                    a.members == b.members
                        && a.parent == b.parent
                        && a.position == b.position
                        && a.size == b.size
                })
            })
            && self.routes.len() == document.presentation.routes.len()
            && self.routes.iter().all(|(id, a)| {
                document.presentation.routes.get(id).is_some_and(|b| {
                    a.connection == b.connection
                        && a.points == b.points
                        && a.named == b.name.is_some()
                })
            })
    }
}
impl NodeGeometry {
    fn matches(&self, other: &BlueprintNode) -> bool {
        self.id == other.id
            && self.template == other.template
            && self.position == other.position
            && self.size == other.size
            && self.headerless_formula == BlueprintPaint::headerless_formula(other)
            && self.projected_size == BlueprintPaint::projected_size(other)
            && self.constant_size == BlueprintPaint::constant_size(other)
            && self.format_text_arguments == other.format_text_arguments
            && self.dynamic_pins == other.dynamic_pins
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::{CollapsedGroup, GroupPin, NodeProperty, WireRoute};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn math_expression_width_invalidates_wire_geometry_without_changing_pins() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::ZERO);
        let snapshot = GeometrySnapshot::capture(&graph).unwrap();
        let mut next = graph.clone();
        let node = next.node_mut(id).unwrap();
        node.property = NodeProperty::Text("y=a+b+a+b+a+b+a+b+a+b".into());
        let size = BlueprintPaint::projected_size(node);
        assert!(size.x > node.size.x);
        assert_eq!(
            size.y,
            BlueprintPaint::projected_size(graph.node(id).unwrap()).y
        );
        assert_eq!(BlueprintPaint::pin_offset(node, 2).unwrap().x, size.x);
        assert!(!snapshot.matches(&next));
        assert!(!crate::organization_view::same_geometry(&graph, &next));
        next.node_mut(id).unwrap().property = NodeProperty::Text("y=b+a".into());
        assert!(snapshot.matches(&next));
    }

    #[test]
    fn math_expression_height_and_title_move_cached_endpoints_even_at_fixed_width() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::MathExpression, Vec2::ZERO);
        graph.node_mut(id).unwrap().size.x = 600.;
        let snapshot = GeometrySnapshot::capture(&graph).unwrap();
        for title in [true, false] {
            let mut next = graph.clone();
            let node = next.node_mut(id).unwrap();
            if title {
                node.title = "有标题的公式".into();
            } else {
                node.property = NodeProperty::Text(r"y=\frac{a}{\sqrt{b}}".into());
            }
            let size = BlueprintPaint::projected_size(node);
            let previous = BlueprintPaint::projected_size(graph.node(id).unwrap());
            assert_eq!(size.x, previous.x);
            assert!(size.y > previous.y);
            assert!(!snapshot.matches(&next));
            assert!(!crate::organization_view::same_geometry(&graph, &next));
        }
    }

    #[test]
    fn exact_geometry_proof_matches_original_predicate_for_nodes_groups_routes_and_pins() {
        let mut graph = BlueprintEditor::new();
        let a = graph.add_node(NodeTemplate::Float, Vec2::ZERO);
        let b = graph.add_node(NodeTemplate::PrintString, Vec2::new(400., 50.));
        graph.connect(a, 0, b, 1).unwrap();
        let mut ids = SequenceIdGenerator::new(994_500_000);
        let group = ids.generate();
        graph.presentation.groups.insert(
            group,
            CollapsedGroup {
                id: group,
                title: "group".into(),
                members: vec![a],
                parent: None,
                position: [10., 20.],
                size: [300., 200.],
            },
        );
        graph.presentation.group_pins.insert(
            group,
            vec![GroupPin {
                node: a,
                pin: graph.node(a).unwrap().pin_id(0).unwrap(),
            }],
        );
        let route = ids.generate();
        graph.presentation.routes.insert(
            route,
            WireRoute {
                id: route,
                connection: graph.to_graph_data().unwrap().connections[0].clone(),
                points: vec![[200., 80.]],
                name: Some("wire".into()),
            },
        );
        let snapshot = GeometrySnapshot::capture(&graph).unwrap();
        for mode in 0..13 {
            let mut next = graph.clone();
            match mode {
                0 => {
                    next.nodes[0].property = NodeProperty::Float(42.);
                    next.nodes[0].title = "scalar".into();
                    next.nodes[0].enabled = false;
                }
                1 => next.nodes[0].position.x += 1.,
                2 => next.nodes[0].size.x += 1.,
                3 => next.nodes[0].format_text_arguments += 1,
                4 => {
                    next.nodes[0].dynamic_pins = vec![PinDefinition::new(
                        "out",
                        "changed",
                        blueprint_editor::PinType::Number,
                        blueprint_editor::PinDirection::Output,
                    )]
                }
                5 => next.connections.clear(),
                6 => next.presentation.groups.get_mut(&group).unwrap().position[0] += 1.,
                7 => next
                    .presentation
                    .groups
                    .get_mut(&group)
                    .unwrap()
                    .members
                    .push(b),
                8 => {
                    next.presentation.group_pins.clear();
                }
                9 => next
                    .presentation
                    .routes
                    .get_mut(&route)
                    .unwrap()
                    .points
                    .push([2., 3.]),
                10 => next.presentation.routes.get_mut(&route).unwrap().name = None,
                11 => {
                    next.presentation.routes.get_mut(&route).unwrap().name =
                        Some("rename has identical geometry".into())
                }
                _ => next.presentation.groups.get_mut(&group).unwrap().title = "renamed".into(),
            }
            assert_eq!(
                snapshot.matches(&next),
                crate::organization_view::same_geometry(&graph, &next),
                "mode={mode}"
            );
        }
    }
    #[test]
    fn geometry_proof_refuses_oversized_variable_payload_before_copying() {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(NodeTemplate::Float, Vec2::ZERO);
        let mut pin = PinDefinition::new(
            "out",
            "x",
            blueprint_editor::PinType::Number,
            blueprint_editor::PinDirection::Output,
        );
        pin.label = std::borrow::Cow::Owned("x".repeat(16 * 1024 * 1024));
        graph.node_mut(node).unwrap().dynamic_pins.push(pin);
        assert!(GeometrySnapshot::capture(&graph).is_none());
    }
}
