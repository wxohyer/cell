//! The UI owns the attachment, its source and local target relations. The
//! Blueprint component owns graph/declaration records and their exact order.
use super::*;
use blueprint_editor::attachment_working::SlotEffect;
type Slot = SlotEffect<crate::behavior::UiBehaviorTarget>;
type Attachment = blueprint_definition::BehaviorAttachment<
    crate::behavior::UiBehaviorResource,
    crate::behavior::UiBehaviorTarget,
>;

/// Exists only in this prepare call. Project receives its persisted delta and
/// paired Diff; history always verifies a fresh independent transition.
pub(super) enum PreparedChild {
    /// The child producer verified the request's no-op witness and returned
    /// the very same source root, with no changes in either direction.
    VerifiedNoop,
    Definition(blueprint_editor::BlueprintWorkingDefinition),
    Attachment(AttachmentRoot),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum BehaviorEdit {
    Ensure {
        created: Option<Attachment>,
    },
    FirstHandler {
        created: Attachment,
    },
    Slot {
        effect: Slot,
    },
    Definition {
        owner: AssetId,
        slot: blueprint_definition::BehaviorSlotId,
        definition: blueprint_definition::DefinitionId,
        delta: Value,
        slot_effect: Option<Slot>,
    },
}
pub(super) fn handles(op: &str) -> bool {
    (op.starts_with("behavior.") || op.starts_with("blueprint.")) && OPERATIONS.contains(&op)
}
impl BehaviorEdit {
    pub(super) fn prepare(
        root: &UiOwningWorking,
        r: &SemanticActionRequest,
        birth: &Birth,
        candidate: &mut Option<PreparedChild>,
    ) -> Result<Self, ProjectCommandError> {
        let revision = r
            .expected_revision
            .ok_or_else(|| invalid("missing revision"))?;
        let host = crate::behavior::UiBehaviorHost {
            asset: Some(root.asset),
            document: root,
        };
        if r.operation.as_str() == "behavior.ensure" {
            if !r.arguments.is_empty()
                || r.target != blueprint_editor::behavior::behavior_owner_ref(root.asset.into_raw())
            {
                return Err(invalid(
                    "behavior.ensure requires the owning UI and no arguments",
                ));
            }
            if root.attachment.is_some() && root.definition().is_none() {
                return Err(invalid("Shared behavior code is edited at its library"));
            }
            let created = if root.attachment.is_some() {
                None
            } else {
                let behavior = blueprint_editor::behavior::fresh_author_behavior();
                let slot =
                    blueprint_editor::behavior::author_identity::confirmed_fresh("attachment")?;
                Some(Attachment::from_inline(slot, behavior))
            };
            return Ok(Self::Ensure { created });
        }
        if root.attachment.is_none() && r.operation.as_str() == "behavior.event_handler_ensure" {
            let created =
                blueprint_editor::attachment_authoring::mutate_attachment_request_with_sources(
                    root.asset.into_raw(),
                    revision,
                    None,
                    r,
                    &Default::default(),
                    &host,
                    Clone::clone,
                )?
                .ok_or_else(|| invalid("first handler must create an attachment"))?;
            return Ok(Self::FirstHandler { created });
        }
        let attachment = root
            .attachment
            .as_ref()
            .ok_or_else(|| invalid("missing UI behavior attachment"))?;
        if let Some(effect) = attachment.prepare_slot(revision, r, &birth.context(), &host)? {
            return Ok(Self::Slot { effect });
        }
        let definition = root
            .definition()
            .ok_or_else(|| invalid("local authoring requires Inline behavior"))?;
        let (delta, slot_effect) = if let Some((delta, slot, after)) =
            blueprint_editor::behavior::graph_actions::prepare_indexed(
                attachment,
                revision,
                r,
                &birth.context(),
                &host,
                &Default::default(),
                root,
            )? {
            *candidate = Some(PreparedChild::Attachment(after));
            (delta, (!slot.records().is_empty()).then_some(slot))
        } else if let Some((delta, slot, after)) = definition.prepare_handler_with_candidate(
            attachment,
            revision,
            r,
            &birth.context(),
            &host,
        )? {
            *candidate = Some(PreparedChild::Definition(after));
            (delta, (!slot.records().is_empty()).then_some(slot))
        } else if let Some((delta, slot, after)) =
            definition.prepare_declaration_mutation(attachment, revision, r, &birth.context())?
        {
            *candidate = Some(PreparedChild::Definition(after));
            (delta, (!slot.records().is_empty()).then_some(slot))
        } else if let Some((delta, slot, after, _)) = definition.prepare_node_host_records(
            attachment,
            revision,
            r,
            &birth.context(),
            &host,
        )? {
            *candidate = Some(PreparedChild::Definition(after));
            (delta, (!slot.records().is_empty()).then_some(slot))
        } else if let Some((delta, after, _)) =
            definition.prepare_builtin_call_install(revision, r, &birth.context())?
        {
            *candidate = Some(PreparedChild::Definition(after));
            (delta, None)
        } else if let Some((delta, after)) =
            definition.prepare_declaration_with_candidate(revision, r, &birth.context())?
        {
            *candidate = Some(PreparedChild::Definition(after));
            (delta, None)
        } else {
            let change = definition
                .prepare_with_candidate(revision, r, Some(&birth.context()))?
                .ok_or_else(|| invalid("Definition action lacks indexed preparation"))?;
            let unchanged = change.is_verified_noop(definition);
            let (prepared, after) = change.into_parts();
            *candidate = Some(if unchanged {
                PreparedChild::VerifiedNoop
            } else {
                PreparedChild::Definition(after)
            });
            (prepared.delta, None)
        };
        Ok(Self::Definition {
            owner: root.asset,
            slot: attachment.slot_id(),
            definition: definition.id(),
            delta,
            slot_effect,
        })
    }
    pub(super) fn apply(
        &self,
        root: &UiOwningWorking,
        reverse: bool,
        prepared: Option<PreparedChild>,
        phase: ApplyPhase,
    ) -> Result<UiOwningWorking, ProjectCommandError> {
        let mut next = root.clone();
        let host = crate::behavior::UiBehaviorHost {
            asset: Some(root.asset),
            document: root,
        };
        match self {
            Self::Ensure { created: None } => return Ok(next),
            Self::FirstHandler { created }
            | Self::Ensure {
                created: Some(created),
            } => {
                let first_handler = matches!(self, Self::FirstHandler { .. });
                let original = created
                    .inline_definition()
                    .ok_or_else(|| invalid("behavior birth must be inline"))?;
                if !created.slot.initial_values.is_empty()
                    || (!first_handler && !created.slot.targets.is_empty())
                    || created.slot.targets.len() > 1
                    || !created.slot.resources.is_empty()
                {
                    return Err(invalid("initial attachment Slot must be empty"));
                }
                if reverse {
                    let current = root
                        .attachment
                        .as_ref()
                        .ok_or_else(|| invalid("attachment birth missing"))?;
                    if current.slot_id() != created.slot_id
                        || root.definition().is_none_or(|d| d.id() != original.id)
                        || !root.curves.is_empty()
                        || !root.bindings.is_empty()
                    {
                        return Err(invalid("attachment birth source differs"));
                    }
                    let exact = if first_handler {
                        current.matches_first_handler_birth(created)?
                    } else {
                        current
                            .working_definition()
                            .ok_or_else(|| invalid("missing inline seed"))?
                            .matches_fresh_behavior(original)?
                            && current.slot_exact_bytes()
                                == crate::author_codec::empty_slot_bytes()?
                    };
                    if !exact {
                        return Err(invalid("only the original attachment birth may be retired"));
                    }
                    next.attachment = None;
                } else {
                    if root.attachment.is_some() {
                        return Err(invalid("UI already has an attachment"));
                    }
                    let seed = first_handler
                        .then(|| blueprint_editor::attachment_working::first_handler_seed(created))
                        .transpose()?;
                    let d = seed
                        .as_ref()
                        .and_then(|s| s.inline_definition())
                        .unwrap_or(original);
                    let raw = serde_json::to_vec(d).map_err(invalid)?;
                    let empty = AttachmentRoot::from_inline(
                        created.slot_id,
                        root.environment.open(root.asset, &raw)?,
                        Default::default(),
                        |t| t.node().into_raw(),
                    )?;
                    next.attachment = Some(if first_handler {
                        empty.install_first_handler_on_seed(created, &host)?
                    } else {
                        empty
                    });
                }
                // The dynamic byte count already includes the Slot and Definition;
                // maintain the fixed shell emitted on attachment membership changes.
                let complete =
                    crate::author_codec::attachment_member_bytes(created).map_err(invalid)?;
                let dynamic = if reverse {
                    root.attachment.as_ref()
                } else {
                    next.attachment.as_ref()
                }
                .map_or(0, UiOwningWorking::attachment_dynamic_bytes);
                next.ui_bytes = if reverse {
                    next.ui_bytes
                        .checked_add(dynamic)
                        .and_then(|v| v.checked_sub(complete))
                } else {
                    next.ui_bytes
                        .checked_add(complete)
                        .and_then(|v| v.checked_sub(dynamic))
                }
                .ok_or_else(|| budget("UI attachment shell size overflow"))?;
            }
            Self::Slot { effect } => {
                let a = root
                    .attachment
                    .as_ref()
                    .ok_or_else(|| invalid("Slot edit lacks owning attachment"))?;
                let candidate = a.apply_slot_effect(effect, reverse)?;
                for e in effect.records() {
                    if let blueprint_editor::attachment_working::SlotEdit::Target { id, .. } = e
                        && let Some(target) = candidate.target(*id)
                    {
                        blueprint_editor::behavior::BehaviorHost::validate_local(&host, target)?;
                    }
                }
                next.attachment = Some(candidate);
            }
            Self::Definition {
                owner,
                slot,
                definition,
                delta,
                slot_effect,
            } => {
                let a = root
                    .attachment
                    .as_ref()
                    .ok_or_else(|| invalid("Definition source missing"))?;
                let d = root
                    .definition()
                    .ok_or_else(|| invalid("inline Definition missing"))?;
                if *owner != root.asset || *slot != a.slot_id() || *definition != d.id() {
                    return Err(invalid("Definition history full source identity differs"));
                }
                let candidate = match prepared {
                    Some(_) if reverse => {
                        return Err(invalid("prepared Definition cannot authorize inverse"));
                    }
                    Some(PreparedChild::Attachment(candidate)) => {
                        if candidate.asset() != root.asset
                            || candidate.slot_id() != a.slot_id()
                            || candidate.definition_id() != d.id()
                        {
                            return Err(invalid("prepared attachment source differs"));
                        }
                        candidate
                    }
                    code => {
                        let mut updated = match code {
                            Some(PreparedChild::Definition(after)) => a.with_definition(after)?,
                            Some(PreparedChild::Attachment(_)) => unreachable!(),
                            Some(PreparedChild::VerifiedNoop) => {
                                return Err(invalid(
                                    "verified no-op cannot be installed in UI history",
                                ));
                            }
                            None => {
                                let empty = delta
                                    .field_path("/definition_declarations/edits")
                                    .or_else(|| delta.field_path("/definition_sequence/steps"))
                                    .and_then(Value::as_array)
                                    .is_some_and(Vec::is_empty);
                                if empty {
                                    a.clone()
                                } else {
                                    let child = if delta.get("definition_sequence").is_some() {
                                        blueprint_editor::behavior::graph_actions::transition_sequence(d,delta,reverse)?
                                    } else if delta.get("definition_declarations").is_some() {
                                        d.transition_declaration_record(delta, reverse)?
                                    } else {
                                        d.transition(delta, reverse)?
                                    };
                                    a.with_definition(child)?
                                }
                            }
                        };
                        if let Some(slot) = slot_effect {
                            updated = updated.apply_slot_effect(slot, reverse)?;
                        }
                        updated
                    }
                };
                next.attachment = Some(candidate);
                // During prepare the very same candidate is checked while building
                // its record Diff. Transitions have no Diff pass.
                if matches!(phase, ApplyPhase::Transition(_))
                    && delta.get("definition_sequence").is_none()
                {
                    next.validate_affected_curves(delta)?;
                    next.validate_affected_bindings(delta)?;
                }
            }
        }
        if let Some(a) = &next.attachment {
            let slot = match self {
                Self::Slot { effect } => Some(effect),
                Self::Definition { slot_effect, .. } => slot_effect.as_ref(),
                _ => None,
            };
            let delta = if let Self::Definition { delta, .. } = self {
                Some(delta)
            } else {
                None
            };
            let host = crate::behavior::UiBehaviorHost {
                asset: Some(next.asset),
                document: &next,
            };
            if let Some(delta) = delta.filter(|d| d.get("definition_sequence").is_some()) {
                let source = root
                    .attachment
                    .as_ref()
                    .ok_or_else(|| invalid("sequence source attachment missing"))?;
                a.validate_sequence_final_host(
                    source,
                    delta,
                    slot,
                    reverse,
                    &host,
                    phase.sequence_final_cap()?,
                    |id, checks| root.host_callback_upper(id, checks),
                )?;
            } else {
                a.validate_affected_host(&host, std::iter::empty(), slot, delta)?;
            }
        }
        next.refresh_shell_metadata();
        next.total_bytes()?;
        Ok(next)
    }
    pub(super) fn changes(
        &self,
        root: &UiOwningWorking,
        next: &UiOwningWorking,
    ) -> Result<Vec<Patch>, ProjectCommandError> {
        match self {
            Self::Ensure { created: None } => Ok(vec![]),
            Self::FirstHandler { created: row } | Self::Ensure { created: Some(row) } => {
                Ok(vec![Patch {
                    path: vec![Segment::Key("attachment".into())],
                    before: Record::Missing,
                    after: Record::Present {
                        value: serde_json::to_value(row).map_err(invalid)?,
                    },
                }])
            }
            Self::Slot { effect } => effect
                .records()
                .iter()
                .map(|e| {
                    let w = e.witness()?;
                    Ok(Patch {
                        path: w.path.into_iter().map(Segment::Key).collect(),
                        before: Record::from(w.before.as_ref()),
                        after: Record::from(w.after.as_ref()),
                    })
                })
                .collect(),
            Self::Definition {
                delta, slot_effect, ..
            } => {
                let d = root
                    .definition()
                    .ok_or_else(|| invalid("missing Definition before"))?;
                let candidate = next
                    .definition()
                    .ok_or_else(|| invalid("missing Definition after"))?;
                let mut changes = d
                    .record_changes(candidate, delta)?
                    .into_iter()
                    .map(|c| {
                        next.validate_curve_consumers(c.record)?;
                        next.validate_binding_consumers(c.record)?;
                        Ok(Patch {
                            path: vec![
                                Segment::Key("attachment".into()),
                                Segment::Key("source".into()),
                                Segment::Key("definition".into()),
                                Segment::Blueprint(c.record),
                            ],
                            before: Record::from(c.before.as_ref()),
                            after: Record::from(c.after.as_ref()),
                        })
                    })
                    .collect::<Result<Vec<_>, ProjectCommandError>>()?;
                if let Some(effect) = slot_effect {
                    for edit in effect.records() {
                        let w = edit.witness()?;
                        changes.push(Patch {
                            path: w.path.into_iter().map(Segment::Key).collect(),
                            before: Record::from(w.before.as_ref()),
                            after: Record::from(w.after.as_ref()),
                        });
                    }
                }
                Ok(changes)
            }
        }
    }
    pub(super) fn shape(
        &self,
        asset: AssetId,
        request: &SemanticActionRequest,
        birth: &Birth,
    ) -> Result<(), ProjectCommandError> {
        match self {
            Self::FirstHandler { created }
                if request.operation.as_str() == "behavior.event_handler_ensure" =>
            {
                let d = created
                    .inline_definition()
                    .ok_or_else(|| invalid("first handler requires Inline Definition"))?;
                if d.graphs.len() != 1
                    || d.events.len() != 1
                    || d.handlers.len() != 1
                    || d.bindings.len() > 1
                    || d.graphs[0].data.nodes.len() != 1
                    || !created.slot.initial_values.is_empty()
                    || created.slot.targets.len() > 1
                    || !created.slot.resources.is_empty()
                {
                    return Err(invalid("invalid first handler birth shape"));
                }
                Ok(())
            }
            Self::Ensure { created } if request.operation.as_str() == "behavior.ensure" => {
                if let Some(row) = created {
                    let exact =
                        blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                            asset,
                            request
                                .expected_revision
                                .ok_or_else(|| invalid("missing behavior birth revision"))?,
                            request,
                            &birth.context(),
                            || {
                                let body = blueprint_editor::behavior::fresh_author_behavior();
                                Ok(Attachment::from_inline(
                                    blueprint_editor::behavior::author_identity::confirmed_fresh(
                                        "attachment",
                                    )?,
                                    body,
                                ))
                            },
                        )?;
                    if row != &exact {
                        return Err(invalid(
                            "behavior birth fields or identity differ from original command",
                        ));
                    }
                }
                Ok(())
            }
            Self::Slot { effect }
                if matches!(
                    request.operation.as_str(),
                    "behavior.local_bind" | "behavior.slot_initial_set"
                ) =>
            {
                if effect.records().len() > 1 {
                    return Err(invalid("ordinary Slot mutation must address one member"));
                }
                Ok(())
            }
            Self::Definition { owner, delta, .. }
                if *owner == asset && handles(request.operation.as_str()) =>
            {
                let sequence = delta.get("definition_sequence").is_some();
                if sequence
                    != (request.operation.as_str()
                        == blueprint_editor::behavior::graph_actions::OPERATION)
                {
                    return Err(invalid("graph sequence and original operation differ"));
                }
                if sequence {
                    if delta
                        .field_path("/definition_sequence/steps")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty)
                    {
                        Ok(())
                    } else {
                        blueprint_editor::behavior::graph_actions::validate_sequence(asset, delta)
                    }
                } else {
                    blueprint_editor::validate_definition_record_delta(asset, delta)
                }
            }
            _ => Err(invalid("behavior mutation does not match its source")),
        }
    }
}
