//! Bounded Agent read orchestration over the one existing checked request facade.
use crate::{
    args::{CliArgs, Command},
    backend::{ReadRequest, Transport},
};
use cell_editor_host::automation::{
    BridgeError, Reply, Request,
    agent_discovery::{AgentQueryInput, AgentSchemaInput},
};
use cell_project::{ProjectDomainProjectedView, ProjectDomainProjection, ProjectDomainQuery};
use serde_json::{Value, json};
use std::io::Read;

/// Exact operation names constructible by this frontend; unknown Host names fail closed.
const CLOSED_FEATURES: &[&str] = &[
    "editor.state",
    "editor.capabilities",
    "agent.capabilities",
    "agent.query",
    "agent.schema",
    "project.catalog",
    "document.query",
    "capabilities.discover",
    "project.entrypoint",
    "project.settings",
    "project.settings_source",
    "project.folders_source",
    "project.asset_paths_source",
    "project.resource_archive_source",
    "command.prepare",
    "command.apply",
    "command.cancel",
    "operation.get",
    "operation.wait",
    "operation.ack",
    "project.save_all",
    "document.save",
    "history.undo",
    "history.redo",
    "project.create",
    "project.open",
    "resource.function_package.prepare",
    "resource.function_package.cancel",
    "function_package.catalog",
    "function_package.execution.grant",
    "function_package.execution.revoke",
    "resource.import3d.prepare",
    "resource.import3d.cancel",
    "resource.package.prepare",
    "resource.package.cancel",
    "resource.package.export",
    "publication.validate_saved",
    "publication.publish_saved",
    "run.start",
    "run.test_ui",
    "run.cancel_start",
    "run.pause",
    "run.resume",
    "run.stop",
    "run.observe",
    "run.diagnostics.revoke",
    "run.ui_value.revoke",
    "run.scene_animator.revoke",
    "run.public_number.revoke",
    "run.ui.observe",
    "run.ui.perform",
    "run.interfaces",
    "run.graph_trial",
    "run.debug.readback",
    "run.debug.targets",
    "run.debug.pause",
    "run.debug.continue",
    "run.debug.step_into",
    "run.debug.step_over",
    "run.debug.step_out",
    "run.debug.cancel",
    "run.debug.frames",
    "run.debug.variables",
    "run.debug.breakpoints",
];

pub fn payload(value: &Value) -> &Value {
    if value["receipt"]["state"] == "completed" {
        &value["receipt"]["result"]
    } else {
        value
    }
}

pub fn run(args: &CliArgs, stdin: &mut dyn Read, transport: &mut impl Transport) -> Reply {
    if matches!(
        args.command,
        Command::AgentEditPlan
            | Command::AgentEditApply { .. }
            | Command::AgentEditCancel { .. }
            | Command::AgentSave
    ) {
        return authoring(args, stdin, transport);
    }
    if args.command == Command::AgentCapabilities {
        let request = ReadRequest::try_from(Request::AgentCapabilities)?;
        if args.project.is_some() {
            request.require_local_read()?;
        }
        let instance = crate::select_target(args, transport)?;
        let mut value = crate::execute_request(
            args, &instance, request, false, false, transport, &mut false,
        )?;
        // This is a CLI capability projection with feature availability records,
        // not the legacy automation_capabilities shape with string features.
        if let Some(object) = value.as_object_mut() {
            object.remove("schema_id");
            if let Some(protocol) = object.remove("protocol") {
                object.insert("host_protocol".into(), protocol);
            }
        }
        return Ok(
            cell_editor_host::automation::agent_discovery::client_capabilities(
                value,
                cfg!(feature = "runtime"),
                CLOSED_FEATURES,
            ),
        );
    }
    let raw = crate::read_input(&args.input, stdin)?;
    let (mut query, projection, pagination) = if args.command == Command::AgentSchema {
        let input: AgentSchemaInput = serde_json::from_value(raw.clone()).map_err(input_error)?;
        if input
            .operation
            .as_ref()
            .is_some_and(|name| name.as_str().starts_with("ui.binding"))
        {
            return Err(BridgeError::unsupported(
                "operation is outside the public CLI domain facade",
            ));
        }
        crate::reject_unknown_keys(&raw, &serde_json::to_value(&input).map_err(input_error)?)?;
        let projection = ProjectDomainProjection {
            include_schema: true,
            schema_only: true,
            schema_operation: input.operation,
            max_bytes: input
                .max_bytes
                .unwrap_or(cell_project::DOMAIN_QUERY_MAX_BYTES as u32),
            ..Default::default()
        };
        (
            ProjectDomainQuery::new(input.asset),
            projection,
            Default::default(),
        )
    } else {
        let input: AgentQueryInput = serde_json::from_value(raw.clone()).map_err(input_error)?;
        crate::reject_unknown_keys(&raw, &serde_json::to_value(&input).map_err(input_error)?)?;
        let mut query = ProjectDomainQuery::new(input.asset);
        query.query = input.query;
        (query, input.projection, input.pagination)
    };
    pagination.validate()?;
    projection
        .validate(&query)
        .map_err(|error| BridgeError::new("invalid_request", error.to_string()))?;
    if pagination.max_pages > 1 && (args.no_wait || projection.schema_only) {
        return Err(BridgeError::new(
            "invalid_request",
            "multi-page reads require waiting and a node query",
        ));
    }
    if pagination.max_total_bytes < projection.max_bytes as usize + 8192 {
        return Err(BridgeError::new(
            "invalid_request",
            "aggregate budget must reserve one projected page plus 8192 bytes for receipt/context metadata",
        ));
    }
    let starts_at_beginning = query.query.cursor.is_none();
    let request = ReadRequest::try_from(Request::AgentQuery {
        query: query.clone(),
        projection: projection.clone(),
    })?;
    if args.project.is_some() {
        request.require_local_read()?;
    }
    let instance = crate::select_target(args, transport)?;
    let mut pages = Vec::new();
    let mut bytes = 0;
    let mut source: Option<Value> = None;
    let mut document_revision: Option<Value> = None;
    let mut complete = false;
    let mut stop_reason = "max_pages";
    let mut seen = std::collections::BTreeSet::new();
    let mut expected_offset = None;
    for index in 0..pagination.max_pages {
        // Account for the original receipt/context in addition to Project's payload budget.
        if index > 0 && bytes + projection.max_bytes as usize + 8192 > pagination.max_total_bytes {
            stop_reason = "max_total_bytes";
            break;
        }
        let request = ReadRequest::try_from(Request::AgentQuery {
            query: query.clone(),
            projection: projection.clone(),
        })?;
        let value = match crate::execute_request(
            args, &instance, request, false, false, transport, &mut false,
        ) {
            Ok(value) => value,
            Err(error) if pages.is_empty() => {
                return bounded(json!({"error":error}), pagination.max_total_bytes);
            }
            Err(error) => {
                return bounded(
                    json!({"error":error,"pages":pages,"coverage":{"complete":false,"stop_reason":"error"},"context":source}),
                    pagination.max_total_bytes,
                );
            }
        };
        let exit = crate::output::classify(&value);
        if exit != 0 {
            if pagination.max_pages == 1 {
                return bounded(value, pagination.max_total_bytes);
            }
            let operation = value
                .get("operation")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let original_error = value
                .get("error")
                .or_else(|| value.get("receipt").and_then(|r| r.get("error")));
            let pending = value["receipt"]["state"] == "pending";
            let mut error=original_error.cloned().map(serde_json::from_value::<BridgeError>).transpose().map_err(input_error)?.unwrap_or_else(||BridgeError::new(match exit {2=>"invalid_request",3=>"permission_denied",4=>"revision_conflict",5=>"unsupported",6=>"transport",7 if pending=>"pending",7=>"unknown",_=>"operation_failed"},"page did not complete; inspect its original result without restarting the query"));
            pages.push(value);
            if let Some(operation) = operation {
                error = error.with_operation(operation);
            }
            return bounded(
                json!({"error":error,"pages":pages,"coverage":{"complete":false,"stop_reason":"page_not_completed"},"context":source}),
                pagination.max_total_bytes,
            );
        }
        let data = payload(&value);
        let (view, context) = match validate_page(data, &query, &projection, &instance) {
            Ok(page) => page,
            Err(mut error) => {
                if let Some(operation) = value.get("operation").and_then(Value::as_str) {
                    error = error.with_operation(operation.into());
                }
                pages.push(value);
                return bounded(
                    json!({"error":error,"pages":pages,"coverage":{"complete":false,"stop_reason":"invalid_page"},"context":source}),
                    pagination.max_total_bytes,
                );
            }
        };
        if pagination.max_pages == 1 {
            return bounded(value, pagination.max_total_bytes);
        }
        let revision = json!(view.document_revision);
        if source.as_ref().is_some_and(|old| *old != context)
            || document_revision
                .as_ref()
                .is_some_and(|old| *old != revision)
        {
            pages.push(value);
            return bounded(
                json!({"error":BridgeError::new("revision_conflict","page source changed; partial pages remain incomplete"),"pages":pages,"coverage":{"complete":false,"stop_reason":"source_changed"},"context":source}),
                pagination.max_total_bytes,
            );
        }
        source = Some(context);
        document_revision = Some(revision);
        if expected_offset.is_some_and(|offset| offset != view.coverage.page_start)
            || view
                .nodes
                .iter()
                .any(|node| !seen.insert(node.reference.clone()))
        {
            pages.push(value);
            return bounded(
                json!({"error":BridgeError::new("revision_conflict","page offsets or target identities overlap; result remains incomplete"),"pages":pages,"coverage":{"complete":false,"stop_reason":"overlapping_pages"},"context":source}),
                pagination.max_total_bytes,
            );
        }
        expected_offset = Some(view.coverage.page_start + view.nodes.len());
        let next = view.next_cursor;
        bytes += serde_json::to_vec(&value).map_err(input_error)?.len();
        pages.push(value);
        query.query.cursor = next.clone();
        if next.is_none() {
            complete = starts_at_beginning;
            stop_reason = "exhausted";
            break;
        }
    }
    let value = json!({"pages":pages,"context":source,"document_revision":document_revision,"coverage":{"complete":complete,"stop_reason":stop_reason,"selected_query_only":true},"continuation_cursor":query.query.cursor});
    bounded(value, pagination.max_total_bytes)
}

fn validate_page(
    data: &Value,
    query: &ProjectDomainQuery,
    projection: &ProjectDomainProjection,
    instance: &cell_editor_host::automation::Instance,
) -> Result<(ProjectDomainProjectedView, Value), BridgeError> {
    let invalid = || {
        BridgeError::new(
            "unknown",
            "projected response lacks complete typed source, identity, pagination or coverage evidence",
        )
    };
    if data.get("next_cursor").is_none() {
        return Err(invalid());
    }
    let context = data.get("context").cloned().ok_or_else(invalid)?;
    let typed_context: cell_editor_host::automation::protocol::AuthorContext =
        serde_json::from_value(context.clone()).map_err(|_| invalid())?;
    let view: ProjectDomainProjectedView =
        serde_json::from_value(data.clone()).map_err(|_| invalid())?;
    if view.asset != query.asset
        || view.project != typed_context.project
        || view.project_revision != typed_context.published_revision
        || view.scope != query.query.scope
        || view.coverage.projection != *projection
    {
        return Err(BridgeError::new(
            "revision_conflict",
            "projected response does not match its requested source or projection",
        ));
    }
    if typed_context.host_startup != instance.instance {
        return Err(BridgeError::new(
            "revision_conflict",
            "page belongs to another Host startup",
        ));
    }
    if view.coverage.returned_nodes != view.nodes.len()
        || view.nodes.len() > query.query.limit.unwrap_or(256) as usize
        || view
            .next_cursor
            .as_ref()
            .is_some_and(|c| c.is_empty() || c.len() > 1024)
    {
        return Err(invalid());
    }
    if !projection.schema_only {
        let total = view.coverage.matched_nodes.ok_or_else(invalid)?;
        let end = view
            .coverage
            .page_start
            .checked_add(view.nodes.len())
            .ok_or_else(invalid)?;
        if end > total
            || view.next_cursor.is_none() && end != total
            || view.next_cursor.is_some() && (view.nodes.is_empty() || end >= total)
            || view.coverage.nodes_complete != (view.coverage.page_start == 0 && end == total)
            || query.query.cursor.is_none() && view.coverage.page_start != 0
        {
            return Err(invalid());
        }
    } else if !view.nodes.is_empty()
        || view.next_cursor.is_some()
        || view.coverage.nodes_complete
        || view.coverage.matched_nodes.is_some()
    {
        return Err(invalid());
    }
    if projection.include_schema != view.schema.is_some() {
        return Err(invalid());
    }
    if let (Some(operation), Some(schema)) = (&projection.schema_operation, &view.schema) {
        if !view.read_only
            && (schema.operations.len() != 1 || schema.operations[0].action.operation != *operation)
        {
            return Err(invalid());
        }
    }
    Ok((view, context))
}

fn bounded(value: Value, budget: usize) -> Reply {
    if serde_json::to_vec(&value).map_err(input_error)?.len() <= budget {
        return Ok(value);
    }
    let operations: Vec<_> = value
        .get("pages")
        .and_then(Value::as_array)
        .map(|pages| {
            pages
                .iter()
                .filter_map(|page| page.get("operation").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_else(|| {
            value
                .get("operation")
                .and_then(Value::as_str)
                .into_iter()
                .collect()
        });
    let error = if let Some(original) = value.get("error") {
        let mut original = original.clone();
        if let Some(message) = original.get_mut("message") {
            *message = json!(
                message
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(256)
                    .collect::<String>()
            );
        }
        original
    } else {
        json!(BridgeError::new(
            "result_too_large",
            "read response exceeded aggregate budget; original operation references are retained, no ACK was sent"
        ))
    };
    Ok(
        json!({"error":error,"original_exit_code":crate::output::classify(&value),"delivery_error":"result_too_large","page_operations":operations,"result_body_omitted":true,"coverage":{"complete":false,"stop_reason":"max_total_bytes"}}),
    )
}

fn input_error(error: serde_json::Error) -> BridgeError {
    BridgeError::new("invalid_request", error.to_string())
}

/// Author intents are pure lowering into the same checked executor as legacy CLI.
fn authoring(args: &CliArgs, stdin: &mut dyn Read, transport: &mut impl Transport) -> Reply {
    use cell_editor_host::automation::agent_authoring as author;
    use cell_editor_host::automation::protocol::AuthorContext;
    if args.project.is_some() {
        return Err(BridgeError::unsupported(
            "Agent authoring requires a connected writable Host; independent projects remain read-only",
        ));
    }
    let mut selection_pages = Vec::new();
    let mut apply_context: Option<AuthorContext> = None;
    let mut plan: Option<author::AgentEditInput> = None;
    let request = match &args.command {
        Command::AgentEditCancel { prepared } => {
            crate::validate_handle(prepared)?;
            crate::require_empty_input(stdin)?;
            Some(Request::CancelPrepared {
                prepared: prepared.clone(),
            })
        }
        Command::AgentEditApply { prepared } => {
            let request = crate::decode_input(
                &Command::CommandApply {
                    prepared: prepared.clone(),
                },
                &args.input,
                stdin,
            )?;
            if let Request::Checked {
                expected_context, ..
            } = &request
            {
                apply_context = Some(expected_context.clone());
            }
            Some(request)
        }
        Command::AgentSave => {
            let raw = crate::read_input(&args.input, stdin)?;
            let input: author::AgentSaveInput =
                serde_json::from_value(raw.clone()).map_err(input_error)?;
            crate::reject_unknown_keys(&raw, &serde_json::to_value(&input).map_err(input_error)?)?;
            Some(author::save_request(input))
        }
        Command::AgentEditPlan => {
            let raw = crate::read_input(&args.input, stdin)?;
            let input: author::AgentEditInput =
                serde_json::from_value(raw.clone()).map_err(input_error)?;
            crate::reject_unknown_keys(&raw, &serde_json::to_value(&input).map_err(input_error)?)?;
            author::validate_input(&input)?;
            if args.no_wait && input.selector.is_some() {
                return Err(BridgeError::new(
                    "invalid_request",
                    "selector resolution requires completed reads; omit --no-wait",
                ));
            }
            // Validate convenience lowering locally before opening a Host where possible.
            let request = input
                .target
                .clone()
                .map(|target| author::prepare_request(&input, target))
                .transpose()?;
            plan = Some(input);
            request
        }
        _ => unreachable!(),
    };
    let instance = crate::select_target(args, transport)?;
    let request = if let Some(request) = request {
        request
    } else {
        let input = plan.as_ref().expect("validated selector plan");
        let selector = input.selector.as_ref().expect("selector");
        let mut query = ProjectDomainQuery::new(input.asset);
        query.query.scope = selector.scope.clone();
        query.query.include_descendants = selector.scope.is_some();
        // Resolve across the full authorized scope, never prefilter by selector kind.
        let projection = ProjectDomainProjection {
            max_bytes: 32768,
            ..Default::default()
        };
        let mut combined: Option<ProjectDomainProjectedView> = None;
        let mut seen = std::collections::BTreeSet::new();
        let mut bytes = 0usize;
        let selection = (|| -> Result<_, BridgeError> {
            for _ in 0..16 {
                let value = crate::execute_request(
                    args,
                    &instance,
                    ReadRequest::try_from(Request::AgentQuery {
                        query: query.clone(),
                        projection: projection.clone(),
                    })?,
                    false,
                    false,
                    transport,
                    &mut false,
                )?;
                bytes += serde_json::to_vec(&value).map_err(input_error)?.len();
                selection_pages.push(value);
                let original = selection_pages.last().expect("retained original read");
                if crate::output::classify(original) != 0 {
                    return Err(BridgeError::new(
                        "selection_not_completed",
                        "target resolution did not complete; consume original read receipts",
                    ));
                }
                if bytes > 512 * 1024 {
                    return Err(BridgeError::new(
                        "incomplete_query",
                        "selector read budget exhausted; use an exact target or narrower scope",
                    ));
                }
                let (view, context) =
                    validate_page(payload(original), &query, &projection, &instance)?;
                let context: AuthorContext =
                    serde_json::from_value(context).map_err(input_error)?;
                if context != input.expected_context
                    || view.document_revision != input.document_revision
                {
                    return Err(BridgeError::new(
                        "revision_conflict",
                        "selector source differs from the supplied original context/document revision",
                    ));
                }
                if view
                    .nodes
                    .iter()
                    .any(|node| !seen.insert(node.reference.clone()))
                {
                    return Err(BridgeError::new(
                        "revision_conflict",
                        "selector pages contain repeated target identities",
                    ));
                }
                if let Some(all) = combined.as_mut() {
                    if view.coverage.page_start != all.nodes.len()
                        || view.schema_ref != all.schema_ref
                        || view.coverage.matched_nodes != all.coverage.matched_nodes
                    {
                        return Err(BridgeError::new(
                            "revision_conflict",
                            "selector pages changed source or coverage",
                        ));
                    }
                    all.nodes.extend(view.nodes);
                    all.next_cursor = view.next_cursor;
                } else {
                    combined = Some(view);
                }
                let all = combined.as_mut().expect("page");
                query.query.cursor = all.next_cursor.clone();
                if query.query.cursor.is_none() {
                    all.coverage.returned_nodes = all.nodes.len();
                    all.coverage.nodes_complete = all.coverage.page_start == 0
                        && all.coverage.matched_nodes == Some(all.nodes.len());
                    return author::resolve_target(all, selector);
                }
            }
            Err(BridgeError::new(
                "incomplete_query",
                "selector page limit exhausted; no candidate was prepared",
            ))
        })();
        let target = match selection {
            Ok(target) => target,
            Err(error) => {
                // Preserve original failures/pending/unknown classification and all handles.
                if let Some(failed) = selection_pages
                    .iter()
                    .find(|page| crate::output::classify(page) != 0)
                {
                    let mut original = failed.clone();
                    if let Some(object) = original.as_object_mut() {
                        object.insert("selection_pages".into(), json!(selection_pages));
                        object.insert("selection_complete".into(), json!(false));
                    }
                    return Ok(original);
                }
                return Ok(
                    json!({"error":error,"selection_pages":selection_pages,"selection_complete":false}),
                );
            }
        };
        match author::prepare_request(input, target) {
            Ok(request) => request,
            Err(error) => {
                return Ok(
                    json!({"error":error,"selection_pages":selection_pages,"selection_complete":true}),
                );
            }
        }
    };
    let mut value = match crate::execute_request(
        args,
        &instance,
        ReadRequest::try_from(request)?,
        false,
        false,
        transport,
        &mut false,
    ) {
        Ok(value) => value,
        Err(error) if selection_pages.is_empty() => return Err(error),
        Err(error) => return Ok(json!({"error":error,"selection_pages":selection_pages})),
    };
    if let Some(base) = apply_context {
        if let Some(next) = author::continuation_context(&base, &value) {
            if let Some(object) = value.as_object_mut() {
                object.insert(
                    "continuation_context".into(),
                    serde_json::to_value(next).map_err(input_error)?,
                );
            }
        }
    }
    if !selection_pages.is_empty() {
        if let Some(object) = value.as_object_mut() {
            object.insert("selection_pages".into(), json!(selection_pages));
            object.insert("selection_complete".into(), json!(true));
        }
    }
    Ok(value)
}
