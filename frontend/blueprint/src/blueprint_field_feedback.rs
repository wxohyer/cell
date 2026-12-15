//! 已提交属性文字只形成有界展示覆盖，不成为作者图。
use super::*;

/// 原字段租约、编辑意图和已提交文字的临时反馈，保留到作者交付或终态拒绝。
pub(super) struct PendingField {
    pub lease: FieldLease,
    pub kind: BlueprintEditKind,
    pub value: String,
    pub accepted: bool,
    pub terminal_accepted: bool,
    pub view_generation: u64,
    pub draft_generation: u64,
    pub submission: Option<(cell_semantics::SemanticRequestId, u64, u64)>,
}

pub(super) fn pending_size_override(node: &BlueprintNode, pending: &PendingField) -> Option<Vec2> {
    let BlueprintEditKind::SetProperty {
        node: target,
        name,
        value: cell_semantics::SemanticValue::Number(value),
    } = &pending.kind
    else {
        return None;
    };
    if *target != node.id || !value.is_finite() {
        return None;
    }
    match (pending.lease.field, name.as_str()) {
        (Field::Width, "blueprint.width") => Some(Vec2::new(*value as f32, node.size.y)),
        (Field::Height, "blueprint.height") => Some(Vec2::new(node.size.x, *value as f32)),
        _ => None,
    }
}

pub(super) fn painted_node(node: &BlueprintNode, pending: &PendingField) -> Option<BlueprintNode> {
    let BlueprintEditKind::SetProperty {
        node: target,
        name,
        value,
    } = &pending.kind
    else {
        return None;
    };
    if *target != node.id {
        return None;
    }
    let mut shown = node.clone();
    match (pending.lease.field, name.as_str(), value) {
        (
            Field::MathExpression,
            "blueprint.math_expression",
            cell_semantics::SemanticValue::Text(source),
        ) => {
            shown.property = blueprint_editor::NodeProperty::Text(source.clone());
        }
        (Field::Value, "blueprint.value", cell_semantics::SemanticValue::List(values)) => {
            use blueprint_editor::NodeProperty;
            use cell_semantics::SemanticValue::Number;
            shown.property = match (&node.property, values.as_slice()) {
                (NodeProperty::Vector(_), [Number(x), Number(y), Number(z)]) => {
                    NodeProperty::Vector([*x, *y, *z])
                }
                (NodeProperty::Color(_), [Number(r), Number(g), Number(b), Number(a)]) => {
                    NodeProperty::Color([*r as f32, *g as f32, *b as f32, *a as f32])
                }
                _ => return None,
            };
        }
        (Field::Title, "blueprint.title", cell_semantics::SemanticValue::Text(title)) => {
            shown.title = title.clone();
        }
        (Field::Enabled, "blueprint.enabled", cell_semantics::SemanticValue::Bool(enabled)) => {
            shown.enabled = *enabled;
        }
        (Field::Width, "blueprint.width", cell_semantics::SemanticValue::Number(width))
            if width.is_finite() =>
        {
            shown.size.x = *width as f32;
        }
        (Field::Height, "blueprint.height", cell_semantics::SemanticValue::Number(height))
            if height.is_finite() =>
        {
            shown.size.y = *height as f32;
        }
        _ => return None,
    }
    Some(shown)
}

pub(super) fn unchanged(node: &BlueprintNode, field: Field, kind: &BlueprintEditKind) -> bool {
    blueprint_editor::inspector_schema::field(node, field)
        .and_then(|spec| parse_field(node, field, &spec.value).ok())
        .is_some_and(|original| same_field_edit(&original, kind))
}

/// 普通常量保留浮点符号位；不能把 -0 的实际作者修改当成数值相等的空操作。
/// 比较仅遍历这个字段的参数，不编码或复制整份作者文档。
pub(super) fn same_field_edit(left: &BlueprintEditKind, right: &BlueprintEditKind) -> bool {
    match (left, right) {
        (
            BlueprintEditKind::SetProperty {
                node: a,
                name: an,
                value: av,
            },
            BlueprintEditKind::SetProperty {
                node: b,
                name: bn,
                value: bv,
            },
        ) => {
            a == b
                && an == bn
                && if matches!(
                    an.as_str(),
                    "blueprint.library_input" | "blueprint.library_parameter"
                ) {
                    // 库覆盖的既有合同把负零归一为正零；不套用普通 Float 的持久字节区别。
                    av == bv
                } else {
                    same_field_value(av, bv)
                }
        }
        _ => left == right,
    }
}

fn same_field_value(
    left: &cell_semantics::SemanticValue,
    right: &cell_semantics::SemanticValue,
) -> bool {
    use cell_semantics::SemanticValue as V;
    match (left, right) {
        (V::Number(a), V::Number(b)) => a.to_bits() == b.to_bits(),
        (V::List(a), V::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_field_value(a, b))
        }
        (V::Object(a), V::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((ak, av), (bk, bv))| ak == bk && same_field_value(av, bv))
        }
        _ => left == right,
    }
}

impl State {
    pub(super) fn queue_field(
        &mut self,
        lease: FieldLease,
        value: String,
        kind: BlueprintEditKind,
    ) {
        // 最多保留一次提交，以原身份和类型化参数关联；不隐式换基线、重试、并行写入或复制作者正文。
        if let Some(pending) = PendingMove::from_kind(lease.context, &kind) {
            self.pending.pending_move = Some(pending);
        }
        self.pending.pending_field = Some(PendingField {
            lease,
            kind: kind.clone(),
            value,
            accepted: false,
            terminal_accepted: false,
            view_generation: self.pending.field_view_generation,
            draft_generation: self.pending.field_draft_generation,
            submission: None,
        });
        self.edits.push(BlueprintEditAction {
            context: lease.context,
            kind,
        });
        self.epoch = self.epoch.wrapping_add(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    #[test]
    fn property_v4_inline_field_and_vector_comparison_preserve_signed_zero() {
        let (graph, lease) = fixture();
        let mut node = graph.node(lease.node).unwrap().clone();
        for (property, unchanged_text, changed_text) in [
            (blueprint_editor::NodeProperty::Float(-0.0), "-0.0", "0"),
            (
                blueprint_editor::NodeProperty::Vector([-0.0, 1.0, 2.0]),
                "-0.0, 1, 2",
                "0, 1, 2",
            ),
        ] {
            node.property = property;
            assert!(unchanged(
                &node,
                Field::Value,
                &parse_field(&node, Field::Value, unchanged_text).unwrap()
            ));
            assert!(!unchanged(
                &node,
                Field::Value,
                &parse_field(&node, Field::Value, changed_text).unwrap()
            ));
        }
        let library_edit = |value| BlueprintEditKind::SetProperty {
            node: lease.node,
            name: "blueprint.library_input".into(),
            value: cell_semantics::SemanticValue::List(vec![
                cell_semantics::SemanticValue::Number(value),
            ]),
        };
        assert!(same_field_edit(&library_edit(-0.0), &library_edit(0.0)));
    }

    #[test]
    fn title_and_enabled_feedback_only_change_painted_node() {
        let (graph, lease) = fixture();
        let author = graph.node(lease.node).unwrap();
        for (field, name, value) in [
            (
                Field::Title,
                "blueprint.title",
                cell_semantics::SemanticValue::Text("Draft title".into()),
            ),
            (
                Field::Enabled,
                "blueprint.enabled",
                cell_semantics::SemanticValue::Bool(false),
            ),
        ] {
            let pending = PendingField {
                lease: FieldLease { field, ..lease },
                kind: BlueprintEditKind::SetProperty {
                    node: lease.node,
                    name: name.into(),
                    value,
                },
                value: "draft".into(),
                accepted: true,
                terminal_accepted: false,
                view_generation: 0,
                draft_generation: 0,
                submission: None,
            };
            let painted = painted_node(author, &pending).unwrap();
            match field {
                Field::Title => {
                    assert_eq!(painted.title, "Draft title");
                    assert_ne!(author.title, painted.title);
                }
                Field::Enabled => {
                    assert!(!painted.enabled);
                    assert!(author.enabled);
                }
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn width_and_height_pending_feedback_bridge_canvas_size_without_flash_back() {
        let (graph, lease) = fixture();
        let author = graph.node(lease.node).unwrap();
        for (field, name, value) in [
            (Field::Width, "blueprint.width", 320.0),
            (Field::Height, "blueprint.height", 190.0),
        ] {
            let pending = PendingField {
                lease: FieldLease { field, ..lease },
                kind: BlueprintEditKind::SetProperty {
                    node: lease.node,
                    name: name.into(),
                    value: cell_semantics::SemanticValue::Number(value),
                },
                value: value.to_string(),
                accepted: false,
                terminal_accepted: false,
                view_generation: 0,
                draft_generation: 0,
                submission: None,
            };
            let override_size = pending_size_override(author, &pending).unwrap();
            let painted = painted_node(author, &pending).unwrap();
            assert_eq!(painted.size, override_size);
            match field {
                Field::Width => {
                    assert_eq!(painted.size.x, 320.0);
                    assert_eq!(painted.size.y, author.size.y);
                }
                Field::Height => {
                    assert_eq!(painted.size.x, author.size.x);
                    assert_eq!(painted.size.y, 190.0);
                }
                _ => unreachable!(),
            }
        }
    }

    fn fixture() -> (BlueprintEditor, FieldLease) {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        let lease = FieldLease {
            context,
            node,
            field: Field::Value,
        };
        (graph, lease)
    }
}
