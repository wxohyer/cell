//! Agent pagination must preserve original pages and refuse mixed source evidence.
use cell_editor_host::automation::{BridgeError, Instance, Reply, Request};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    run_with_transport,
};
use serde_json::{Value, json};
use std::{collections::VecDeque, ffi::OsString};
const ASSET: &str = "asset:00000000-0000-4000-8000-000000000001";
struct Fake {
    replies: VecDeque<Reply>,
    selected: usize,
    requests: Vec<Request>,
    waits: usize,
}
impl Transport for Fake {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("unexpected discovery")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selected += 1;
        Ok(Instance {
            schema_id: "cell.automation_instance".into(),
            protocol: 1,
            instance: self
                .replies
                .front()
                .and_then(|reply| reply.as_ref().ok())
                .and_then(|v| v["receipt"]["result"]["context"]["host_startup"].as_str())
                .unwrap_or("00000000-0000-4000-8000-000000000002")
                .into(),
            pid: 1,
            started_unix_ms: 1,
            executable: "fixture".into(),
            build: "fixture".into(),
            socket: "fixture".into(),
            host_kind: cell_editor_host::automation::HostKind::Gui,
            project: None,
            writable: None,
        })
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        self.requests.push(request.into_request());
        self.replies.pop_front().expect("unexpected replay or ACK")
    }
    fn wait_operation(&mut self, _: &Instance, operation: &str, _: u64) -> Reply {
        self.waits += 1;
        Ok(json!({"operation":operation,"receipt":{"state":"pending"}}))
    }
}
fn fake(replies: Vec<Reply>) -> Fake {
    Fake {
        replies: replies.into(),
        selected: 0,
        requests: vec![],
        waits: 0,
    }
}
fn invoke(command: &str, input: Value, host: &mut Fake) -> cell_editor_cli::output::CliOutcome {
    let args = args::parse(["agent", command].map(OsString::from)).unwrap();
    run_with_transport(
        args,
        &mut std::io::Cursor::new(serde_json::to_vec(&input).unwrap()),
        host,
    )
}
fn page(number: u8, context: &str, next: Option<&str>) -> Value {
    let context = if context == "after" {
        "00000000-0000-4000-8000-000000000003"
    } else {
        "00000000-0000-4000-8000-000000000002"
    };
    let project = "project:00000000-0000-4000-8000-000000000011";
    json!({"operation":format!("00000000-0000-4000-8000-{number:012}"),"receipt":{"state":"completed","result":{
        "context":{"host_startup":context,"project":project,"published_revision":1,"session_generation":1,"author_cursor":null},
        "project":project,"project_revision":1,"asset":ASSET,"document_revision":3,"dirty":false,"read_only":false,"domain":"cell.ui","scope":null,
        "schema_ref":format!("blob:{}","1".repeat(64)),
        "nodes":[{"reference":{"kind":"ui.widget","identity":{"identity":"persistent","id":format!("00000000-0000-4000-8000-{number:012}")}},"kind":"ui.widget","label":"duplicate label","state":{"enabled":true,"selected":false,"focused":false,"expanded":null,"read_only":false,"status":null},"properties":{},"source_omissions":{}}],
        "next_cursor":next,"coverage":{"projection":cell_project::ProjectDomainProjection::default(),"matched_nodes":if next.is_some(){2}else{number as usize},"page_start":number as usize-1,"returned_nodes":1,"nodes_complete":next.is_none()&&number==1}
    }}})
}

fn schema_page() -> Value {
    let mut value = page(1, "same", None);
    let data = &mut value["receipt"]["result"];
    data["nodes"] = json!([]);
    data["schema"] = json!({"schema_version":1,"domain":"cell.ui","operations":[cell_project::domain_operation("ui.property_set",&["ui.widget"],"fixture",vec![])]});
    data["coverage"] = json!({"projection":cell_project::ProjectDomainProjection{schema_only:true,include_schema:true,schema_operation:Some("ui.property_set".parse().unwrap()),max_bytes:cell_project::DOMAIN_QUERY_MAX_BYTES as u32,..Default::default()},"matched_nodes":null,"page_start":0,"returned_nodes":0,"nodes_complete":false});
    value
}

#[test]
fn pages_keep_original_receipts_and_do_not_ack_or_rediscover() {
    let one = page(1, "same", Some("bound-cursor"));
    let two = page(2, "same", None);
    let mut host = fake(vec![Ok(one.clone()), Ok(two.clone())]);
    let result = invoke(
        "query",
        json!({"asset":ASSET,"pagination":{"max_pages":3}}),
        &mut host,
    );
    assert_eq!(result.exit_code, 0);
    assert_eq!(result.value["coverage"]["complete"], true);
    assert_eq!(result.value["pages"], json!([one, two]));
    assert_eq!(result.value["continuation_cursor"], Value::Null);
    assert_eq!(host.selected, 1);
    assert_eq!(host.requests.len(), 2);
    assert_eq!(host.waits, 0);
    assert!(
        matches!(&host.requests[1],Request::AgentQuery{query,..} if query.query.cursor.as_deref()==Some("bound-cursor"))
    );
}

#[test]
fn changed_source_preserves_pages_and_returns_conflict() {
    let mut host = fake(vec![
        Ok(page(1, "before", Some("bound"))),
        Ok(page(2, "after", None)),
    ]);
    let result = invoke(
        "query",
        json!({"asset":ASSET,"pagination":{"max_pages":3}}),
        &mut host,
    );
    assert_eq!(result.exit_code, 4);
    assert_eq!(result.value["coverage"]["complete"], false);
    assert_eq!(result.value["pages"].as_array().unwrap().len(), 2);
    assert_eq!(host.requests.len(), 2);
}

#[test]
fn page_failure_does_not_drop_prefix_or_restart_query() {
    let mut host = fake(vec![
        Ok(page(1, "same", Some("bound"))),
        Err(BridgeError::new("permission_denied", "policy revoked")),
    ]);
    let result = invoke(
        "query",
        json!({"asset":ASSET,"pagination":{"max_pages":3}}),
        &mut host,
    );
    assert_eq!(result.exit_code, 3);
    assert_eq!(result.value["pages"].as_array().unwrap().len(), 1);
    assert_eq!(result.value["coverage"]["complete"], false);
    assert_eq!(host.requests.len(), 2);
}

#[test]
fn budget_stop_is_explicit_and_does_not_claim_complete_suffix_as_full_scope() {
    let mut host = fake(vec![Ok(page(1, "same", Some("next")))]);
    let result = invoke(
        "query",
        json!({"asset":ASSET,"pagination":{"max_pages":3,"max_total_bytes":40960}}),
        &mut host,
    );
    assert_eq!(result.exit_code, 0);
    assert_eq!(result.value["coverage"]["complete"], false);
    assert_eq!(result.value["coverage"]["stop_reason"], "max_total_bytes");
    assert_eq!(host.requests.len(), 1);
    let mut host = fake(vec![Ok(page(1, "same", None))]);
    let result = invoke(
        "query",
        json!({"asset":ASSET,"query":{"scope":null,"kinds":[],"include_descendants":false,"cursor":"middle","limit":1},"pagination":{"max_pages":2}}),
        &mut host,
    );
    assert_eq!(result.value["coverage"]["complete"], false);
}

#[test]
fn invalid_options_are_rejected_before_target_selection() {
    for input in [
        json!({"asset":ASSET,"query":{"unexpected":true}}),
        json!({"asset":ASSET,"projection":{"max_bytes":0}}),
        json!({"asset":ASSET,"pagination":{"max_pages":65}}),
        json!({"asset":ASSET,"projection":{"properties":["invalid"]}}),
    ] {
        let mut host = fake(vec![]);
        let result = invoke("query", input, &mut host);
        assert_eq!(result.exit_code, 2, "{}", result.value);
        assert_eq!(host.selected, 0);
    }
}

#[test]
fn schema_request_is_source_side_and_public_facade_only() {
    let mut host = fake(vec![Ok(schema_page())]);
    let result = invoke(
        "schema",
        json!({"asset":ASSET,"operation":"ui.property_set"}),
        &mut host,
    );
    assert_eq!(result.exit_code, 0);
    assert!(
        matches!(&host.requests[0],Request::AgentQuery{query,projection} if projection.schema_only && projection.include_schema && projection.schema_operation.as_ref().unwrap().as_str()=="ui.property_set" && query.query.cursor.is_none())
    );
    let mut host = fake(vec![]);
    assert_eq!(
        invoke(
            "schema",
            json!({"asset":ASSET,"operation":"ui.binding_anything"}),
            &mut host
        )
        .exit_code,
        5
    );
    assert_eq!(host.selected, 0);
}

#[test]
fn effective_capabilities_distinguish_cli_feature_and_host_grant() {
    let mut host = fake(vec![Ok(
        json!({"schema_id":"cell.automation_capabilities","protocol":1,"features":["agent.query","run.start","command.apply","editor.ui.perform","future.unknown_write"],"write_enabled":false,"operation_grants":{"command.apply":false}}),
    )]);
    let args = args::parse(["agent", "capabilities"].map(OsString::from)).unwrap();
    let result = run_with_transport(args, &mut std::io::empty(), &mut host);
    let features = result.value["features"].as_array().unwrap();
    assert!(result.value.get("schema_id").is_none());
    assert_eq!(result.value["host_protocol"], 1);
    assert_eq!(features[0]["available"], true);
    assert_eq!(features[2]["reason"], "host_grant_or_access_denied");
    assert_eq!(features[3]["reason"], "outside_cli_facade");
    assert_eq!(features[4]["reason"], "outside_cli_facade");
    if !cfg!(feature = "runtime") {
        assert_eq!(features[1]["reason"], "cli_runtime_feature_disabled");
    }
}

#[test]
fn failed_receipts_keep_permission_conflict_busy_pending_and_unknown_distinct() {
    for (state, code, expected) in [
        ("failed", "permission_denied", 3),
        ("failed", "revision_conflict", 4),
        ("failed", "busy", 7),
        ("pending", "pending", 7),
        ("unknown", "unknown", 7),
    ] {
        let operation = "00000000-0000-4000-8000-000000000009";
        let mut reply = json!({"operation":operation,"receipt":{"state":state}});
        if state == "failed" {
            reply["receipt"]["error"] = json!({"code":code,"message":"original failure"});
        }
        let mut host = fake(vec![Ok(page(1, "same", Some("bound"))), Ok(reply.clone())]);
        let result = invoke(
            "query",
            json!({"asset":ASSET,"pagination":{"max_pages":3}}),
            &mut host,
        );
        assert_eq!(
            result.exit_code, expected,
            "{state}/{code}: {}",
            result.value
        );
        assert_eq!(result.value["error"]["code"], code);
        assert_eq!(result.value["pages"][1]["receipt"]["state"], state);
        assert_eq!(host.requests.len(), 2);
    }
}

#[test]
fn malformed_pages_keep_original_receipts_and_never_prove_completeness() {
    for issue in [
        "cursor_missing",
        "cursor_wrong_type",
        "asset_wrong",
        "context_missing",
        "revision_missing",
        "overlap",
    ] {
        let mut bad = page(2, "same", None);
        let data = &mut bad["receipt"]["result"];
        match issue {
            "cursor_missing" => {
                data.as_object_mut().unwrap().remove("next_cursor");
            }
            "cursor_wrong_type" => data["next_cursor"] = json!(13),
            "asset_wrong" => data["asset"] = json!("asset:00000000-0000-4000-8000-000000000099"),
            "context_missing" => {
                data.as_object_mut().unwrap().remove("context");
            }
            "revision_missing" => {
                data.as_object_mut().unwrap().remove("document_revision");
            }
            "overlap" => data["coverage"]["page_start"] = json!(0),
            _ => unreachable!(),
        }
        let mut host = fake(vec![Ok(page(1, "same", Some("bound"))), Ok(bad.clone())]);
        let result = invoke(
            "query",
            json!({"asset":ASSET,"pagination":{"max_pages":3}}),
            &mut host,
        );
        assert_ne!(result.exit_code, 0, "{issue}");
        assert_eq!(result.value["coverage"]["complete"], false, "{issue}");
        assert_eq!(result.value["pages"][1], bad, "{issue}");
        assert_eq!(host.requests.len(), 2);
    }
}

#[test]
fn single_page_budget_is_not_silently_ignored() {
    let mut host = fake(vec![]);
    let result = invoke(
        "query",
        json!({"asset":ASSET,"pagination":{"max_total_bytes":4096}}),
        &mut host,
    );
    assert_eq!(result.exit_code, 2);
    assert_eq!(host.selected, 0);
}

#[test]
fn visible_schema_cache_changes_with_readonly_facade_and_preserves_source_ref() {
    let data = schema_page()["receipt"]["result"].clone();
    let view: cell_project::ProjectDomainProjectedView = serde_json::from_value(data).unwrap();
    let writable =
        cell_editor_host::automation::agent_discovery::projected_value(view.clone(), false).unwrap();
    let readonly = cell_editor_host::automation::agent_discovery::projected_value(view, true).unwrap();
    assert_eq!(writable["schema_ref"], readonly["schema_ref"]);
    assert_ne!(writable["schema_cache_key"], readonly["schema_cache_key"]);
    assert_ne!(
        writable["schema_content_hash"],
        readonly["schema_content_hash"]
    );
    assert_eq!(readonly["schema"]["operations"], json!([]));
}

#[test]
fn named_agent_parse_errors_use_profile_without_reinterpreting_path_values() {
    assert!(args::requests_agent_output(
        &["--session", "original", "agent", "query", "--unknown"].map(OsString::from)
    ));
    assert!(!args::requests_agent_output(
        &["--file", "agent", "request", "--unknown"].map(OsString::from)
    ));
    assert!(!args::requests_agent_output(
        &["--project", "agent", "project", "info"].map(OsString::from)
    ));
}
