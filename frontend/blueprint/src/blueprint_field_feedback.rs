//! Submitted property text is a bounded presentation overlay, never an author graph.
use super::*;

pub(super) struct PendingField {
    pub lease: FieldLease,
    pub kind: BlueprintEditKind,
    pub value: String,
    pub accepted: bool,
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
    fields(node)
        .into_iter()
        .find(|(f, _, _)| *f == field)
        .and_then(|(_, _, value)| parse_field(node, field, &value).ok())
        .is_some_and(|original| original == *kind)
}

impl State {
    pub(super) fn queue_field(
        &mut self,
        lease: FieldLease,
        value: String,
        kind: BlueprintEditKind,
    ) {
        // At most one submitted edit, correlated by original identity + typed parameters.
        // There is no implicit rebase, retry, parallel write or private author copy here.
        if let Some(pending) = PendingMove::from_kind(lease.context, &kind) {
            self.pending_move = Some(pending);
        }
        self.pending_field = Some(PendingField {
            lease,
            kind: kind.clone(),
            value,
            accepted: false,
        });
        self.edits.push(BlueprintEditAction {
            context: lease.context,
            kind,
        });
        self.epoch = self.epoch.wrapping_add(1);
    }
}
impl View {
    /// Preserve the actual focused TextInput across a successful author handoff. Busy
    /// invalidates admission, not already-submitted display. A failed command rolls back once.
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
            .filter(|c| {
                c.project == field.context.project && c.asset == field.context.asset && !s.busy
            })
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
