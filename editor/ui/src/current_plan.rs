//! Original command planning for local UI mutations. History carries only
//! changed records. The exact source and birth scope are checked again on replay.
use super::super::current_tree::TreePlan;
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Mutation {
    Tree {
        records: TreePlan,
        retired_curves: Vec<current_curves::CurveEdit>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        retired_bindings: Vec<current_bindings::BindingEdit>,
        unbind: Option<
            blueprint_editor::attachment_working::SlotEffect<crate::behavior::UiBehaviorTarget>,
        >,
    },
    Curve {
        edit: current_curves::CurveEdit,
    },
    PropertyBinding {
        edit: current_bindings::BindingEdit,
    },
    Behavior {
        edit: current_behavior::BehaviorEdit,
    },
    Stylesheet {
        before: String,
        after: String,
    },
}
pub(super) fn handles(operation: &str) -> bool {
    current_behavior::handles(operation)
        || is_structure_operation(operation)
        || matches!(
            operation,
            "ui.stylesheet_set"
                | "ui.plot_curve_create"
                | "ui.plot_curve_set"
                | "ui.plot_curve_remove"
                | "ui.property_binding_set"
                | "ui.property_binding_remove"
        )
}
impl Mutation {
    pub(super) fn prepare(
        root: &UiOwningWorking,
        request: &SemanticActionRequest,
        birth: &Birth,
        candidate: &mut Option<current_behavior::PreparedChild>,
    ) -> Result<Self, ProjectCommandError> {
        blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
            root.asset,
            request
                .expected_revision
                .ok_or_else(|| invalid("missing author revision"))?,
            request,
            &birth.context(),
            || {
                if current_behavior::handles(request.operation.as_str()) {
                    return Ok(Self::Behavior {
                        edit: current_behavior::BehaviorEdit::prepare(
                            root, request, birth, candidate,
                        )?,
                    });
                }
                if is_structure_operation(request.operation.as_str()) {
                    let records = TreePlan::prepare(root, request)?;
                    let removed = records.removed_nodes();
                    if removed.iter().any(|id| {
                        root.raw_node(*id)
                            .is_some_and(|n| n.resource_instance.is_some())
                    }) {
                        return Err(ProjectCommandError::new(
                            cell_project::ProjectErrorCode::Unsupported,
                            "retiring a referenced UI instance requires the Project resource transaction",
                        ));
                    }
                    let retired_curves = root.curves.retire_targets(&removed)?;
                    let retired_bindings = root.bindings.retire_targets(&removed)?;
                    let unbind = Self::retired_bindings(root, &removed)?;
                    return Ok(Self::Tree {
                        records,
                        retired_curves,
                        retired_bindings,
                        unbind,
                    });
                }
                if request.operation.as_str().starts_with("ui.plot_curve_") {
                    return Ok(Self::Curve {
                        edit: current_curves::CurveEdit::prepare(root, request, false)?,
                    });
                }
                if request.operation.as_str().starts_with("ui.property_binding_") {
                    return Ok(Self::PropertyBinding {
                        edit: current_bindings::BindingEdit::prepare(root, request, false)?,
                    });
                }
                if request.operation.as_str() != "ui.stylesheet_set"
                    || request.target != crate::widget_ref(root.asset, root.root())
                    || request.arguments.len() != 1
                {
                    return Err(invalid(
                        "stylesheet_set requires the root and only ui.stylesheet",
                    ));
                }
                let Some(SemanticValue::Text(css)) = request.arguments.get("ui.stylesheet") else {
                    return Err(invalid("stylesheet_set requires Text"));
                };
                validate_local_stylesheet(css)?;
                Ok(Self::Stylesheet {
                    before: root.stylesheet().into(),
                    after: css.clone(),
                })
            },
        )
    }
    fn retired_bindings(
        root: &UiOwningWorking,
        removed: &BTreeSet<UiNodeId>,
    ) -> Result<
        Option<blueprint_editor::attachment_working::SlotEffect<crate::behavior::UiBehaviorTarget>>,
        ProjectCommandError,
    > {
        let Some(attachment) = root.attachment.as_ref() else {
            return Ok(None);
        };
        let edits = attachment.retire_targets(removed.iter().map(|id| id.into_raw()))?;
        Ok((!edits.is_empty()).then(|| attachment.slot_effect(edits)))
    }
    pub(super) fn sequence_window<'a>(
        &'a self,
        root: &'a UiOwningWorking,
        request: &'a SemanticActionRequest,
        reverse: bool,
    ) -> Result<
        Option<blueprint_editor::behavior::graph_actions::VerificationWindow<'a>>,
        ProjectCommandError,
    > {
        if let Self::Behavior {
            edit: current_behavior::BehaviorEdit::Definition { delta, .. },
        } = self
            && delta.get("definition_sequence").is_some()
        {
            let d = root
                .definition()
                .ok_or_else(|| invalid("missing sequence source"))?;
            let bytes =
                blueprint_editor::BlueprintDefinitionWitnessShape::from_value(delta)?.compact_bytes;
            return blueprint_editor::behavior::graph_actions::verification_window(
                d, delta, reverse, bytes, request,
            )
            .and_then(|window| {
                window.with_host_pricing(
                    root.attachment
                        .as_ref()
                        .ok_or_else(|| invalid("missing sequence attachment"))?,
                    root,
                )
            })
            .map(Some);
        }
        Ok(None)
    }
    pub(super) fn verify_cause(
        &self,
        root: &UiOwningWorking,
        request: &SemanticActionRequest,
        birth: &Birth,
        window: Option<blueprint_editor::behavior::graph_actions::VerificationWindow<'_>>,
    ) -> Result<Option<current_behavior::PreparedChild>, ProjectCommandError> {
        if let Self::Curve { edit } = self {
            let actual = blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                root.asset,
                request
                    .expected_revision
                    .ok_or_else(|| invalid("missing Plot replay revision"))?,
                request,
                &birth.context(),
                || current_curves::CurveEdit::prepare(root, request, true),
            )?;
            if !same(
                &serde_json::to_value(actual).map_err(invalid)?,
                &serde_json::to_value(edit).map_err(invalid)?,
            )? {
                return Err(invalid("Plot mutation differs from original intent"));
            }
            return Ok(None);
        }
        if let Self::PropertyBinding { edit } = self {
            let actual = blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                root.asset,
                request
                    .expected_revision
                    .ok_or_else(|| invalid("missing UI property binding replay revision"))?,
                request,
                &birth.context(),
                || current_bindings::BindingEdit::prepare(root, request, true),
            )?;
            if !same(
                &serde_json::to_value(actual).map_err(invalid)?,
                &serde_json::to_value(edit).map_err(invalid)?,
            )? {
                return Err(invalid(
                    "UI property binding mutation differs from original intent",
                ));
            }
            return Ok(None);
        }
        if let Self::Behavior {
            edit:
                current_behavior::BehaviorEdit::Definition {
                    owner,
                    slot,
                    definition,
                    delta,
                    slot_effect,
                },
        } = self
            && delta.get("definition_sequence").is_some()
        {
            let a = root
                .attachment
                .as_ref()
                .ok_or_else(|| invalid("sequence requires an attachment"))?;
            if *owner != root.asset || a.slot_id() != *slot || a.definition_id() != *definition {
                return Err(invalid("foreign graph sequence source"));
            }
            let rev = request
                .expected_revision
                .ok_or_else(|| invalid("missing sequence revision"))?;
            let ctx = birth.context();
            let candidate =
                blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                    root.asset,
                    rev,
                    request,
                    &ctx,
                    || {
                        blueprint_editor::behavior::graph_actions::verifies_replayed_intent_in_window(
                            a,
                            rev,
                            request,
                            &ctx,
                            &crate::behavior::UiBehaviorHost {
                                asset: Some(root.asset),
                                document: root,
                            },
                            &Default::default(),
                            delta,
                            slot_effect.as_ref(),
                            window.ok_or_else(||invalid("missing pre-restoration verification window"))?,
                            root,
                        )
                    },
                )?
                .ok_or_else(|| invalid("sequence differs from original request"))?;
            return Ok(Some(current_behavior::PreparedChild::Attachment(candidate)));
        }
        if let Self::Behavior {
            edit:
                current_behavior::BehaviorEdit::Definition {
                    owner,
                    slot,
                    definition,
                    delta,
                    slot_effect: None,
                },
        } = self
            && let Some(a) = &root.attachment
            && let Some(d) = a.working_definition()
            && *owner == root.asset
            && *slot == a.slot_id()
            && *definition == d.id()
            && d.verifies_replayed_record_intent(
                request
                    .expected_revision
                    .ok_or_else(|| invalid("missing replay revision"))?,
                request,
                &birth.context(),
                delta,
            )?
        {
            // The immutable Blueprint reducer in this same job authenticates the
            // complete birth/old row and both stable anchors in either direction.
            return Ok(None);
        }
        if let Self::Behavior {
            edit:
                current_behavior::BehaviorEdit::Definition {
                    owner,
                    slot,
                    definition,
                    delta,
                    slot_effect,
                },
        } = self
            && delta.get("definition_declarations").is_some()
        {
            let a = root
                .attachment
                .as_ref()
                .ok_or_else(|| invalid("missing compound attachment"))?;
            let d = root
                .definition()
                .ok_or_else(|| invalid("missing compound definition"))?;
            if *owner != root.asset || *slot != a.slot_id() || *definition != d.id() {
                return Err(invalid("foreign compound history source"));
            }
            let revision = request
                .expected_revision
                .ok_or_else(|| invalid("missing compound revision"))?;
            let ctx = birth.context();
            let after = blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                root.asset,
                revision,
                request,
                &ctx,
                || {
                    d.replay_compound_records(
                        a,
                        revision,
                        request,
                        &ctx,
                        &crate::behavior::UiBehaviorHost {
                            asset: Some(root.asset),
                            document: root,
                        },
                        delta,
                        slot_effect.as_ref(),
                    )
                },
            )?
            .ok_or_else(|| invalid("compound record has no original producer"))?
            .0;
            return Ok(Some(current_behavior::PreparedChild::Definition(after)));
        }
        if let Self::Tree {
            records,
            retired_curves,
            retired_bindings,
            unbind,
        } = self
        {
            let bindings = Self::retired_bindings(root, &records.removed_nodes())?;
            if bindings.as_ref() != unbind.as_ref() {
                return Err(invalid("tree source binding retirement differs"));
            }
            let expected = root.curves.retire_targets(&records.removed_nodes())?;
            if !same(
                &serde_json::to_value(expected).map_err(invalid)?,
                &serde_json::to_value(retired_curves).map_err(invalid)?,
            )? {
                return Err(invalid("tree Plot retirement closure differs"));
            }
            let expected_bindings = root.bindings.retire_targets(&records.removed_nodes())?;
            if !same(
                &serde_json::to_value(expected_bindings).map_err(invalid)?,
                &serde_json::to_value(retired_bindings).map_err(invalid)?,
            )? {
                return Err(invalid(
                    "tree UI property binding retirement closure differs",
                ));
            }
            return blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                root.asset,
                request
                    .expected_revision
                    .ok_or_else(|| invalid("missing author revision"))?,
                request,
                &birth.context(),
                || records.verify_cause(root, request).map(|()| None),
            );
        }
        let mut candidate = None;
        let expected = Self::prepare(root, request, birth, &mut candidate)?;
        if !same(
            &serde_json::to_value(self).map_err(invalid)?,
            &serde_json::to_value(expected).map_err(invalid)?,
        )? {
            return Err(invalid("mutation differs from original UI request"));
        }
        Ok(candidate)
    }
    pub(super) fn persistent_arity(&self) -> usize {
        match self {
            Self::Tree {
                records,
                unbind,
                retired_curves,
                retired_bindings,
            } => {
                records.len()
                    + unbind.as_ref().map_or(0, |v| v.records().len())
                    + retired_curves.len()
                    + retired_bindings.len()
            }
            _ => 1,
        }
    }
    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Behavior { edit } => {
                matches!(
                    edit,
                    current_behavior::BehaviorEdit::Ensure { created: None }
                ) || matches!(edit,current_behavior::BehaviorEdit::Slot{effect} if effect.records().is_empty())
                    || matches!(edit,current_behavior::BehaviorEdit::Definition{delta,slot_effect,..} if slot_effect.as_ref().is_none_or(|s|s.records().is_empty()) && delta.field_path("/definition_sequence/steps").or_else(||delta.field_path("/definition_declarations/edits")).and_then(Value::as_array).is_some_and(Vec::is_empty))
            }
            Self::Curve { edit } => edit.unchanged(),
            Self::PropertyBinding { edit } => edit.unchanged(),
            Self::Tree { records, .. } => records.is_empty(),
            Self::Stylesheet { before, after } => before == after,
        }
    }
    pub(super) fn validate_shape(&self, operation: &str) -> Result<(), ProjectCommandError> {
        match self {
            Self::Behavior { .. } if current_behavior::handles(operation) => Ok(()),
            Self::Curve { edit } => edit.validate_shape(operation),
            Self::PropertyBinding { edit } => edit.validate_shape(operation),
            Self::Tree {
                records,
                retired_curves,
                retired_bindings,
                unbind,
            } if is_structure_operation(operation) => {
                records.validate_shape()?;
                if matches!(operation, "ui.widget_paste" | "ui.widget_duplicate") {
                    if unbind.is_some()
                        || !retired_curves.is_empty()
                        || !retired_bindings.is_empty()
                    {
                        return Err(invalid("copy cannot retire UI bindings or curves"));
                    }
                    return records.validate_copy_shape();
                }
                if unbind.as_ref().is_some_and(|e| {
                    e.records().iter().any(|r| {
                        !matches!(
                            r,
                            blueprint_editor::attachment_working::SlotEdit::Target {
                                before: Some(_),
                                after: None,
                                ..
                            }
                        )
                    })
                }) {
                    return Err(invalid("tree can only retire actual target bindings"));
                }
                for edit in retired_curves {
                    edit.validate_shape("ui.plot_curve_remove")?
                }
                for edit in retired_bindings {
                    edit.validate_shape("ui.property_binding_remove")?
                }
                Ok(())
            }
            Self::Stylesheet { after, .. } if operation == "ui.stylesheet_set" => {
                validate_local_stylesheet(after)
            }
            _ => Err(invalid("UI mutation variant does not match operation")),
        }
    }
    pub(super) fn diff(
        &self,
        root: &UiOwningWorking,
        next: &UiOwningWorking,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let asset = root.asset;
        match self {
            Self::Behavior { edit } => record_diff(asset, &edit.changes(root, next)?),
            Self::Curve { edit } => edit.diff(asset),
            Self::PropertyBinding { edit } => edit.diff(asset),
            Self::Tree {
                records,
                retired_curves,
                retired_bindings,
                unbind,
            } => {
                let (mut forward, tree_reverse) = records.diff(asset)?;
                let mut reverse_parts =
                    Vec::with_capacity(retired_curves.len() + retired_bindings.len() + 2);
                reverse_parts.push(tree_reverse.changes);
                for edit in retired_curves {
                    let (f, r) = edit.diff(asset)?;
                    forward.changes.extend(f.changes);
                    reverse_parts.push(r.changes);
                }
                for edit in retired_bindings {
                    let (f, r) = edit.diff(asset)?;
                    forward.changes.extend(f.changes);
                    reverse_parts.push(r.changes);
                }
                if let Some(unbind) = unbind {
                    let (f, r) = slot_diff(asset, unbind)?;
                    forward.changes.extend(f.changes);
                    reverse_parts.push(r.changes);
                }
                let mut reverse = SemanticDiff {
                    changes: Vec::with_capacity(forward.changes.len()),
                };
                for part in reverse_parts.into_iter().rev() {
                    reverse.changes.extend(part);
                }
                Ok((forward, reverse))
            }
            Self::Stylesheet { before, after } if before == after => {
                Ok((SemanticDiff::default(), SemanticDiff::default()))
            }
            Self::Stylesheet { before, after } => record_diff(
                asset,
                &[Patch {
                    path: vec![Segment::Key("stylesheet".into())],
                    before: Record::Present {
                        value: Value::String(before.clone()),
                    },
                    after: Record::Present {
                        value: Value::String(after.clone()),
                    },
                }],
            ),
        }
    }
    pub(super) fn apply(
        &self,
        root: &UiOwningWorking,
        reverse: bool,
        candidate: Option<current_behavior::PreparedChild>,
        phase: ApplyPhase,
    ) -> Result<UiOwningWorking, ProjectCommandError> {
        match self {
            Self::Behavior { edit } => edit.apply(root, reverse, candidate, phase),
            Self::Curve { edit } => edit.apply(root, reverse),
            Self::PropertyBinding { edit } => edit.apply(root, reverse),
            Self::Tree {
                records,
                retired_curves,
                retired_bindings,
                unbind,
            } => {
                let mut next = records.apply(root, reverse)?;
                for i in 0..retired_curves.len() {
                    let index = if reverse {
                        retired_curves.len() - 1 - i
                    } else {
                        i
                    };
                    next = retired_curves[index].apply(&next, reverse)?;
                }
                for i in 0..retired_bindings.len() {
                    let index = if reverse {
                        retired_bindings.len() - 1 - i
                    } else {
                        i
                    };
                    next = retired_bindings[index].apply(&next, reverse)?;
                }
                if let Some(unbind) = unbind {
                    next.attachment = Some(
                        next.attachment
                            .as_ref()
                            .ok_or_else(|| invalid("missing Slot source"))?
                            .apply_slot_effect(unbind, reverse)?,
                    );
                }
                for parent in records.changed_parents() {
                    if next.single_public_parents.contains(&parent) {
                        for link in next.tree.children(parent) {
                            next.validate_public_default(link.child)?;
                        }
                    }
                    next.validate_public_default(parent)?;
                }
                if let Some(a) = &next.attachment {
                    a.validate_affected_host(
                        &crate::behavior::UiBehaviorHost {
                            asset: Some(next.asset),
                            document: &next,
                        },
                        records.changed_nodes().into_iter().map(|id| id.into_raw()),
                        unbind.as_ref(),
                        None,
                    )?;
                }
                next.total_bytes()?;
                Ok(next)
            }
            Self::Stylesheet { before, after } => {
                let (old, new) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                if root.stylesheet() != old {
                    return Err(invalid("UI stylesheet exact previous source differs"));
                }
                let mut next = root.clone();
                next.text_bytes = next
                    .text_bytes
                    .checked_sub(old.len())
                    .and_then(|n| n.checked_add(new.len()))
                    .ok_or_else(|| budget("UI stylesheet text size overflow"))?;
                if next.text_bytes > LayoutBudget::default().max_text_bytes {
                    return Err(budget("UI cumulative text budget exceeded"));
                }
                next.ui_bytes =
                    crate::author_codec::replace_json_string_len(next.ui_bytes, old, new)
                        .map_err(invalid)?;
                next.stylesheet = Some(Arc::from(new.as_str()));
                next.styles = Arc::new(eui::StyleSheet::parse(new).map_err(validation_error)?);
                next.style_shape = next.styles.authoring_shape().map_err(invalid)?;
                next.full_metadata.replace_stylesheet(new)?;
                root.validate_stylesheet_candidate(&next)?;
                next.total_bytes()?;
                Ok(next)
            }
        }
    }
}

fn slot_diff(
    asset: AssetId,
    e: &blueprint_editor::attachment_working::SlotEffect<crate::behavior::UiBehaviorTarget>,
) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
    let mut patches = Vec::new();
    for edit in e.records() {
        let w = edit.witness()?;
        patches.push(Patch {
            path: w.path.into_iter().map(Segment::Key).collect(),
            before: Record::from(w.before.as_ref()),
            after: Record::from(w.after.as_ref()),
        });
    }
    record_diff(asset, &patches)
}
