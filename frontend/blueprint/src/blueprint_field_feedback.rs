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
        (Field::Title, "blueprint.title", cell_semantics::SemanticValue::Text(title)) => {
            shown.title = title.clone();
        }
        (Field::Enabled, "blueprint.enabled", cell_semantics::SemanticValue::Bool(enabled)) => {
            shown.enabled = *enabled;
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
            self.pending_move = Some(pending);
        }
        self.pending_field = Some(PendingField {
            lease,
            kind: kind.clone(),
            value,
            accepted: false,
            terminal_accepted: false,
            view_generation: self.field_view_generation,
            draft_generation: self.field_draft_generation,
            submission: None,
        });
        self.edits.push(BlueprintEditAction {
            context: lease.context,
            kind,
        });
        self.epoch = self.epoch.wrapping_add(1);
    }
}
impl View {
    /// 作者成功交接时保留实际聚焦的 TextInput；Busy 使接入失效，不清除已提交展示，失败命令只回退一次。
    pub(super) fn reconcile_submitted_field(&mut self) -> bool {
        if !self.field_submitted {
            return false;
        }
        let Some(field) = self.field else {
            return false;
        };
        let s = self.state.borrow();
        if s.read_only || s.selected != Some(field.node) || s.selected_nodes != self.field_selection
        {
            return false;
        }
        if s.pending_field.as_ref().is_some_and(|p| {
            p.lease.context == field.context
                && p.lease.node == field.node
                && p.lease.field == field.field
        }) {
            return true;
        }
        let confirmed = s
            .context
            .filter(|c| c.same_graph(field.context) && !s.busy)
            .and_then(|context| {
                let node = s.document.as_ref()?.node(field.node)?;
                let kind = parse_field(node, field.field, self.field_input.text()).ok()?;
                unchanged(node, field.field, &kind).then_some(context)
            });
        drop(s);
        if let Some(context) = confirmed {
            self.field = Some(FieldLease { context, ..field });
            self.field_submitted = false;
            self.field_input.set_read_only(false);
            self.dirty = true;
            true
        } else {
            self.cancel_field();
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    #[test]
    fn property_v4_inline_field_and_vector_comparison_preserve_signed_zero() {
        let (_, _, graph, lease, _) = fixture();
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
        let (_, _, graph, lease, _) = fixture();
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

    fn fixture() -> (
        BlueprintViews,
        eui::UiRuntime,
        Arc<BlueprintEditor>,
        FieldLease,
        WidgetId,
    ) {
        let mut graph = BlueprintEditor::new();
        let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::ZERO);
        let graph = Arc::new(graph);
        let context = BlueprintEditContext {
            graph: crate::test_support::current_graph(&graph),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: cell_project::ProjectRevision::new(1),
            document_revision: 1,
        };
        let views = BlueprintViews::new();
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(graph.clone(), context, Some(node), "ready".into());
        let lease = FieldLease {
            context,
            node,
            field: Field::Value,
        };
        let mut view = View::new(Kind::Inspector, views.state.clone());
        view.bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(320., 400.));
        let input = view.activate_field(lease, "1".into(), None);
        let mut runtime = eui::UiRuntime::new(eui::UiScene::new(view));
        runtime.update(Vec2::new(320., 400.));
        runtime.focus_widget(input);
        runtime.update(Vec2::new(320., 400.));
        (views, runtime, graph, lease, input)
    }
    fn enter(runtime: &mut eui::UiRuntime, value: &str) {
        let id = runtime.scene().root().id();
        runtime.scene_mut().with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<View>()
                .unwrap()
                .field_input
                .set_text(value);
        });
        runtime.submit_text();
        runtime.update(Vec2::new(320., 400.));
    }
    #[test]
    fn submitted_field_preserves_text_and_focus_until_exact_author_handoff() {
        let (views, mut runtime, graph, lease, input) = fixture();
        enter(&mut runtime, "25");
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        views.move_submission_result(&actions[0], true);
        for context in [Some(lease.context), None] {
            views.set_edit_context(context, false, true);
            views.invalidate_changed_views(runtime.scene_mut());
            runtime.submit_text();
            runtime.update(Vec2::new(320., 400.));
            assert_eq!(runtime.scene().focused_widget(), Some(input));
            let view = runtime
                .scene()
                .root()
                .as_any()
                .downcast_ref::<View>()
                .unwrap();
            assert_eq!(view.field_input.text(), "25");
            assert!(view.field_input.is_read_only());
            assert!(views.take_edit_actions().is_empty());
            assert_eq!(
                graph.node(lease.node).unwrap().property,
                blueprint_editor::NodeProperty::Float(1.)
            );
        }
        let mut confirmed = (*graph).clone();
        confirmed.node_mut(lease.node).unwrap().property =
            blueprint_editor::NodeProperty::Float(25.);
        let context = BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(2),
            document_revision: 2,
            ..lease.context
        };
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(
            Arc::new(confirmed),
            context,
            Some(lease.node),
            "confirmed".into(),
        );
        views.invalidate_changed_views(runtime.scene_mut());
        runtime.update(Vec2::new(320., 400.));
        assert_eq!(runtime.scene().focused_widget(), Some(input));
        let view = runtime
            .scene()
            .root()
            .as_any()
            .downcast_ref::<View>()
            .unwrap();
        assert_eq!(view.field_input.text(), "25");
        assert!(!view.field_input.is_read_only());
        assert_eq!(view.field.unwrap().context, context);
        assert!(views.state.borrow().pending_field.is_none());
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn equivalent_number_is_zero_commands_and_keeps_focus() {
        let (views, mut runtime, _, _, input) = fixture();
        enter(&mut runtime, "1.0");
        assert!(views.take_edit_actions().is_empty());
        assert!(views.state.borrow().pending_field.is_none());
        assert_eq!(runtime.scene().focused_widget(), Some(input));
    }
    #[test]
    fn rejection_retires_only_the_matching_field_without_a_compensating_write() {
        let (views, mut runtime, graph, lease, _) = fixture();
        enter(&mut runtime, "25");
        let actions = views.take_edit_actions();
        views.move_submission_result(&actions[0], true);
        let unrelated = BlueprintEditAction {
            context: lease.context,
            kind: BlueprintEditKind::Delete { node: lease.node },
        };
        views.move_submission_result(&unrelated, false);
        assert!(views.state.borrow().pending_field.is_some());
        views.reject_submitted_move();
        views.invalidate_changed_views(runtime.scene_mut());
        assert!(views.state.borrow().pending_field.is_none());
        assert_eq!(
            graph.node(lease.node).unwrap().property,
            blueprint_editor::NodeProperty::Float(1.)
        );
        assert!(views.take_edit_actions().is_empty());
    }
    #[test]
    fn selection_or_permission_change_never_leaks_submitted_field_to_another_owner() {
        for readonly in [false, true] {
            let (views, mut runtime, _, lease, _) = fixture();
            enter(&mut runtime, "25");
            let action = views.take_edit_actions().remove(0);
            views.move_submission_result(&action, true);
            if readonly {
                views.set_edit_context(Some(lease.context), true, true);
            } else {
                views.set_selections(&[], None);
            }
            views.invalidate_changed_views(runtime.scene_mut());
            assert!(views.state.borrow().pending_field.is_none());
            assert!(
                runtime
                    .scene()
                    .root()
                    .as_any()
                    .downcast_ref::<View>()
                    .unwrap()
                    .field
                    .is_none()
            );
            assert!(views.take_edit_actions().is_empty());
        }
    }
}
