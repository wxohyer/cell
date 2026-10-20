//! Pure Agent intents mapped into original checked Project commands and receipts.
//! No Session, prepared registry, writer or recovery authority is owned here.
use super::protocol::{AuthorContext, BridgeError, Request};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectCommand, ProjectDomainProjectedView, ProjectSessionEditResult, ProjectSessionEditStatus,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use db::AssetId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentEditInput {
    pub expected_context: AuthorContext,
    pub asset: AssetId,
    pub document_revision: u64,
    #[serde(default)]
    pub target: Option<SemanticRef>,
    #[serde(default)]
    pub selector: Option<AgentSelector>,
    pub edit: AgentEdit,
    #[serde(default)]
    pub label: Option<String>,
}

/// All predicates are exact equality, over the complete authorized requested scope.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSelector {
    #[serde(default)]
    pub kind: Option<SemanticName>,
    #[serde(default)]
    pub reference_kind: Option<SemanticName>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub scope: Option<SemanticRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "intent", rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentEdit {
    SetProperty {
        property: String,
        value: SemanticValue,
    },
    Perform {
        operation: SemanticName,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSaveInput {
    pub expected_context: AuthorContext,
    pub scope: AgentSaveScope,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentSaveScope {
    Project,
}

fn invalid(message: &str) -> BridgeError {
    BridgeError::new("invalid_request", message)
}
fn name(value: &str) -> Result<SemanticName, BridgeError> {
    SemanticName::new(value).map_err(|_| invalid("invalid semantic operation or property name"))
}

pub fn validate_input(input: &AgentEditInput) -> Result<(), BridgeError> {
    if input.target.is_some() == input.selector.is_some() {
        return Err(invalid(
            "provide exactly one complete target or exact selector",
        ));
    }
    if input.expected_context.host_startup.is_empty() {
        return Err(invalid(
            "expected_context requires the original Host startup",
        ));
    }
    if input.label.as_ref().is_some_and(|label| label.len() > 1024) {
        return Err(BridgeError::new(
            "budget_exceeded",
            "label exceeds 1024 UTF-8 bytes",
        ));
    }
    if input
        .selector
        .as_ref()
        .and_then(|selector| selector.label.as_ref())
        .is_some_and(|label| label.len() > 4096)
    {
        return Err(BridgeError::new(
            "budget_exceeded",
            "selector label exceeds 4096 UTF-8 bytes",
        ));
    }
    match &input.edit {
        AgentEdit::SetProperty { property, .. } => {
            if property.is_empty() || property.len() > 256 {
                return Err(invalid("property must contain 1..=256 UTF-8 bytes"));
            }
        }
        AgentEdit::Perform { operation, .. } if operation.as_str().starts_with("ui.binding") => {
            return Err(BridgeError::unsupported(
                "UI business binding operations are unavailable",
            ));
        }
        _ => {}
    }
    super::protocol::encode_bounded(input, super::protocol::MAX_MESSAGE_BYTES)?;
    Ok(())
}

/// Callers must query this scope without additional undeclared kind filters. The
/// projected core identity/kind/label fields are always present, even with no properties.
pub fn resolve_target(
    view: &ProjectDomainProjectedView,
    selector: &AgentSelector,
) -> Result<SemanticRef, BridgeError> {
    let coverage = &view.coverage;
    if coverage.projection.schema_only
        || !coverage.nodes_complete
        || coverage.page_start != 0
        || coverage.returned_nodes != view.nodes.len()
        || coverage.matched_nodes != Some(view.nodes.len())
        || view.next_cursor.is_some()
        || view.scope != selector.scope
    {
        return Err(BridgeError::new(
            "incomplete_query",
            "unique target requires complete authorized coverage of the exact requested scope",
        ));
    }
    let mut found = None;
    for node in &view.nodes {
        if selector
            .kind
            .as_ref()
            .is_some_and(|kind| kind != &node.kind)
            || selector
                .reference_kind
                .as_ref()
                .is_some_and(|kind| kind != &node.reference.kind)
            || selector
                .label
                .as_ref()
                .is_some_and(|label| label != &node.label)
        {
            continue;
        }
        if found.is_some() {
            // Do not expose names or counts beyond this already authorized view.
            return Err(BridgeError::new(
                "ambiguous_target",
                "selector matches more than one authorized target",
            ));
        }
        found = Some(node.reference.clone());
    }
    found.ok_or_else(|| {
        BridgeError::new("target_not_found", "selector matches no authorized target")
    })
}

pub fn prepare_request(
    input: &AgentEditInput,
    target: SemanticRef,
) -> Result<Request, BridgeError> {
    validate_input(input)?;
    if input
        .target
        .as_ref()
        .is_some_and(|original| original != &target)
    {
        return Err(invalid(
            "resolved target differs from the complete supplied target",
        ));
    }
    let (operation, arguments) = match &input.edit {
        AgentEdit::Perform {
            operation,
            arguments,
        } => (operation.clone(), arguments.clone()),
        AgentEdit::SetProperty { property, value } => {
            let (operation, property_name, property_value) = match target.kind.as_str() {
                "ui.widget" => {
                    let key = property.strip_prefix("ui.").unwrap_or(property);
                    if !matches!(key, "text" | "name" | "visible") {
                        return Err(BridgeError::unsupported(
                            "UI convenience setters support text, name and visible; discover a formal operation for other properties",
                        ));
                    }
                    ("ui.property_set", "ui.property_name", Some(key.to_owned()))
                }
                "blueprint.node" => {
                    if !property.starts_with("blueprint.") {
                        return Err(BridgeError::unsupported(
                            "Blueprint property requires its formal blueprint.* name",
                        ));
                    }
                    (
                        "blueprint.property_set",
                        "blueprint.property_name",
                        Some(property.clone()),
                    )
                }
                "scene.entity" if matches!(property.as_str(), "name" | "scene.name") => {
                    ("scene.entity_rename", "scene.name", None)
                }
                _ => {
                    return Err(BridgeError::unsupported(
                        "target kind/property has no Agent convenience setter; use its discovered formal operation",
                    ));
                }
            };
            let arguments = if let Some(key) = property_value {
                let value_name = if target.kind.as_str() == "ui.widget" {
                    "ui.property_value"
                } else {
                    "blueprint.property_value"
                };
                BTreeMap::from([
                    (name(property_name)?, SemanticValue::Text(key)),
                    (name(value_name)?, value.clone()),
                ])
            } else {
                BTreeMap::from([(name(property_name)?, value.clone())])
            };
            (name(operation)?, arguments)
        }
    };
    Ok(Request::Checked {
        expected_context: input.expected_context.clone(),
        request: Box::new(Request::Prepare {
            command: ProjectCommand::ApplySemanticAction {
                asset: input.asset,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target,
                    operation,
                    arguments,
                    expected_revision: Some(input.document_revision),
                    dry_run: false,
                },
            },
            label: input
                .label
                .clone()
                .unwrap_or_else(|| "Agent 审阅作品修改".into()),
            expected_revision: input.expected_context.published_revision,
        }),
    })
}

pub fn save_request(input: AgentSaveInput) -> Request {
    match input.scope {
        AgentSaveScope::Project => Request::Checked {
            expected_context: input.expected_context.clone(),
            request: Box::new(Request::SaveAll {
                expected_revision: input.expected_context.published_revision,
            }),
        },
    }
}

/// Derive only the original operation's accepted after-state. This is a hint for
/// a subsequent strict checked request, whose Host still validates freshness.
/// It never proves current state, publication, recovery synchronization or success
/// of another operation. Author properties are never searched for receipt fields.
pub fn continuation_context(base: &AuthorContext, original: &Value) -> Option<AuthorContext> {
    let receipt = original.get("receipt")?;
    if receipt.get("state")?.as_str()? != "completed" {
        return None;
    }
    let payload = receipt.get("result")?;
    if payload
        .get("result_body_omitted")
        .is_some_and(|value| value == true)
        || payload
            .get("wire_error")
            .is_some_and(|value| value == "result_body_unavailable")
    {
        return None;
    }
    // Required typed fields prevent partial/tombstone/unknown results becoming a baseline.
    let result: ProjectSessionEditResult = serde_json::from_value(payload.clone()).ok()?;
    let from = base.author_cursor?;
    if result.status != ProjectSessionEditStatus::AcceptedInSession
        || result.published_revision != base.published_revision
        || result.from != from
        || result.to.session != from.session
        || !(result.to.seq == from.seq || from.seq.checked_add(1) == Some(result.to.seq))
        || !result.diagnostics.is_empty()
    {
        return None;
    }
    let mut next = base.clone();
    next.author_cursor = Some(result.to);
    Some(next)
}

/// Small discoverable descriptions; authoritative parameter semantics still come
/// from the original Adapter schema, with tagged SemanticValue payloads.
pub fn inputs() -> Value {
    json!({
        "agent.edit.plan":{
            "type":"object","additionalProperties":false,
            "required":["expected_context","asset","document_revision","edit"],
            "properties":{
                "expected_context":{"description":"Complete original AuthorContext; never replaced with latest"},
                "asset":{"type":"string","pattern":"^asset:"},
                "document_revision":{"type":"integer","minimum":0},
                "target":{"description":"Complete SemanticRef, exclusive with selector"},
                "selector":{"type":"object","additionalProperties":false,"properties":{
                    "kind":{"type":"string"},"reference_kind":{"type":"string"},
                    "label":{"type":"string"},"scope":{"description":"Exact authorized query scope"}
                }},
                "edit":{"oneOf":[
                    {"type":"object","additionalProperties":false,"required":["intent","property","value"],"properties":{
                        "intent":{"const":"set_property"},"property":{"type":"string"},"value":{"description":"Original tagged SemanticValue"}}},
                    {"type":"object","additionalProperties":false,"required":["intent","operation","arguments"],"properties":{
                        "intent":{"const":"perform"},"operation":{"type":"string"},"arguments":{"type":"object","description":"Formal parameter names to tagged SemanticValue"}}}
                ]},
                "label":{"type":"string","maxLength":1024}
            },
            "target_rule":"Exactly one target or selector; exact equality and complete authorized scope coverage",
            "example_edit":{"intent":"set_property","property":"ui.text","value":{"kind":"text","value":"Hello Agent"}}
        },
        "agent.edit.apply":{"description":"Original checked apply body: expected_context plus prepared, or positional prepared; no implicit save or ACK"},
        "agent.edit.cancel":{"description":"Positional original prepared UUID only, no body/context; releases ordinary unapplied candidate, never undoes a consumed edit"},
        "agent.save":{"type":"object","additionalProperties":false,"required":["expected_context","scope"],"properties":{
            "expected_context":{"description":"Original context or complete known edit's continuation hint; Host checks it again"},"scope":{"enum":["project"]}}},
        "continuation":"Only original completed AcceptedInSession receipt; a strict-request hint, never a freshness or save proof"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGenerator, SequenceIdGenerator};
    use cell_project::{
        ProjectDomainProjection, ProjectDomainProjectionCoverage, ProjectHistoryState,
        ProjectRevision,
    };
    use cell_semantics::SemanticState;

    fn context() -> AuthorContext {
        let mut ids = SequenceIdGenerator::new(840000);
        AuthorContext {
            host_startup: "original-host".into(),
            session_generation: 7,
            project: ids.generate(),
            published_revision: ProjectRevision::new(4),
            author_cursor: Some(cell_project::ProjectEditCursor {
                session: ids.generate(),
                seq: 10,
            }),
        }
    }
    fn target(kind: &str) -> SemanticRef {
        let mut ids = SequenceIdGenerator::new(850000);
        SemanticRef::persistent(kind.parse().unwrap(), ids.next_raw())
    }
    fn input(kind: &str, property: &str) -> AgentEditInput {
        AgentEditInput {
            expected_context: context(),
            asset: SequenceIdGenerator::new(860000).generate(),
            document_revision: 39,
            target: Some(target(kind)),
            selector: None,
            label: None,
            edit: AgentEdit::SetProperty {
                property: property.into(),
                value: SemanticValue::Text("after".into()),
            },
        }
    }
    fn unbox_prepare(request: Request) -> (AuthorContext, ProjectCommand, ProjectRevision) {
        let Request::Checked {
            expected_context,
            request,
        } = request
        else {
            panic!("not checked")
        };
        let Request::Prepare {
            command,
            expected_revision,
            ..
        } = *request
        else {
            panic!("not original prepare")
        };
        (expected_context, command, expected_revision)
    }
    #[test]
    fn three_domain_mapping_retains_original_context_and_document_revision() {
        for (kind, property, operation, key) in [
            (
                "ui.widget",
                "ui.text",
                "ui.property_set",
                "ui.property_name",
            ),
            (
                "blueprint.node",
                "blueprint.text",
                "blueprint.property_set",
                "blueprint.property_name",
            ),
            (
                "scene.entity",
                "scene.name",
                "scene.entity_rename",
                "scene.name",
            ),
        ] {
            let input = input(kind, property);
            let (context, command, revision) =
                unbox_prepare(prepare_request(&input, input.target.clone().unwrap()).unwrap());
            assert_eq!(context, input.expected_context);
            assert_eq!(revision, ProjectRevision::new(4));
            let ProjectCommand::ApplySemanticAction { asset, request } = command else {
                panic!("not original Command")
            };
            assert_eq!(asset, input.asset);
            assert_eq!(request.expected_revision, Some(39));
            assert_eq!(request.operation.as_str(), operation);
            assert!(!request.dry_run);
            assert!(request.arguments.contains_key(&name(key).unwrap()));
            if kind == "ui.widget" {
                assert_eq!(
                    request.arguments[&name(key).unwrap()],
                    SemanticValue::Text("text".into())
                );
            }
        }
    }
    #[test]
    fn perform_retains_typed_arguments_but_never_allows_binding_or_target_substitution() {
        let mut input = input("blueprint.pin", "unused");
        let arguments = BTreeMap::from([(
            name("blueprint.target_pin").unwrap(),
            SemanticValue::Reference(Box::new(target("blueprint.pin"))),
        )]);
        input.edit = AgentEdit::Perform {
            operation: name("blueprint.pin_connect").unwrap(),
            arguments: arguments.clone(),
        };
        let (_, command, _) =
            unbox_prepare(prepare_request(&input, input.target.clone().unwrap()).unwrap());
        let ProjectCommand::ApplySemanticAction { request, .. } = command else {
            panic!()
        };
        assert_eq!(request.arguments, arguments);
        assert!(prepare_request(&input, target("scene.entity")).is_err());
        input.edit = AgentEdit::Perform {
            operation: name("ui.binding_set").unwrap(),
            arguments: BTreeMap::new(),
        };
        assert_eq!(validate_input(&input).unwrap_err().code, "unsupported");
    }
    fn projected() -> ProjectDomainProjectedView {
        let base = context();
        let node = cell_project::ProjectDomainProjectedNode {
            reference: target("ui.widget"),
            kind: name("ui.widget.label").unwrap(),
            label: "exact".into(),
            state: SemanticState::default(),
            properties: BTreeMap::new(),
            source_omissions: BTreeMap::new(),
            description: None,
            relations: None,
            affordances: None,
            origin: None,
        };
        ProjectDomainProjectedView {
            project: base.project,
            asset: SequenceIdGenerator::new(870000).generate(),
            project_revision: base.published_revision,
            document_revision: 39,
            dirty: true,
            read_only: false,
            domain: name("cell.ui").unwrap(),
            scope: None,
            schema_ref: db::BlobId::for_bytes(b"schema"),
            schema: None,
            nodes: vec![node],
            next_cursor: None,
            coverage: ProjectDomainProjectionCoverage {
                projection: ProjectDomainProjection::default(),
                matched_nodes: Some(1),
                page_start: 0,
                returned_nodes: 1,
                nodes_complete: true,
            },
        }
    }
    #[test]
    fn unique_selector_requires_complete_scope_and_distinguishes_presentation_kind() {
        let mut view = projected();
        let selector = AgentSelector {
            kind: Some(name("ui.widget.label").unwrap()),
            reference_kind: Some(name("ui.widget").unwrap()),
            label: Some("exact".into()),
            scope: None,
        };
        assert_eq!(
            resolve_target(&view, &selector).unwrap(),
            view.nodes[0].reference
        );
        view.nodes.push(view.nodes[0].clone());
        view.coverage.returned_nodes = 2;
        view.coverage.matched_nodes = Some(2);
        assert_eq!(
            resolve_target(&view, &selector).unwrap_err().code,
            "ambiguous_target"
        );
        view.coverage.nodes_complete = false;
        assert_eq!(
            resolve_target(&view, &selector).unwrap_err().code,
            "incomplete_query"
        );
        let mut view = projected();
        view.scope = Some(target("ui.widget"));
        assert_eq!(
            resolve_target(&view, &selector).unwrap_err().code,
            "incomplete_query"
        );
        view.scope = None;
        view.nodes[0].label = "Exact".into();
        assert_eq!(
            resolve_target(&view, &selector).unwrap_err().code,
            "target_not_found"
        );
    }
    fn original(base: &AuthorContext, seq: u64) -> Value {
        let mut ids = SequenceIdGenerator::new(880000);
        let mut to = base.author_cursor.unwrap();
        to.seq = seq;
        let receipt = ProjectSessionEditResult {
            command_id: ids.generate(),
            status: ProjectSessionEditStatus::AcceptedInSession,
            published_revision: base.published_revision,
            from: base.author_cursor.unwrap(),
            to,
            changes: vec![],
            history: ProjectHistoryState {
                can_undo: true,
                can_redo: false,
                undo_len: 1,
                redo_len: 0,
            },
            diagnostics: vec![],
        };
        json!({"operation":"original-operation","receipt":{"state":"completed","result":receipt}})
    }
    #[test]
    fn continuation_accepts_only_original_complete_same_epoch_receipt_and_noop() {
        let base = context();
        for seq in [10, 11] {
            let next = continuation_context(&base, &original(&base, seq)).unwrap();
            assert_eq!(next.author_cursor.unwrap().seq, seq);
            assert_eq!(next.project, base.project);
            assert_eq!(next.published_revision, base.published_revision);
        }
        assert!(continuation_context(&base, &original(&base, 12)).is_none());
        let full = original(&base, 11);
        for state in ["unknown", "pending", "acknowledged"] {
            let mut bad = full.clone();
            bad["receipt"]["state"] = json!(state);
            assert!(continuation_context(&base, &bad).is_none());
        }
        let mut bad = full.clone();
        bad["receipt"]["result"]["result_body_omitted"] = json!(true);
        assert!(continuation_context(&base, &bad).is_none());
        let mut bad = full.clone();
        bad["receipt"]["result"]["published_revision"] = json!(9);
        assert!(continuation_context(&base, &bad).is_none());
        let mut bad = full.clone();
        bad["receipt"]["result"]["diagnostics"] = json!([{"code":"unknown","message":"unknown"}]);
        assert!(continuation_context(&base, &bad).is_none());
        assert!(continuation_context(&base, &json!({"author_property":full})).is_none());
    }
    #[test]
    fn dto_rejects_unknown_fields_and_save_uses_original_revision() {
        let input = input("ui.widget", "text");
        let mut json = serde_json::to_value(&input).unwrap();
        json["fresh_context"] = json!(true);
        assert!(serde_json::from_value::<AgentEditInput>(json).is_err());
        let request = save_request(AgentSaveInput {
            expected_context: context(),
            scope: AgentSaveScope::Project,
        });
        let Request::Checked {
            expected_context,
            request,
        } = request
        else {
            panic!()
        };
        let Request::SaveAll { expected_revision } = *request else {
            panic!()
        };
        assert_eq!(expected_context, context());
        assert_eq!(expected_revision, context().published_revision);
    }
}
