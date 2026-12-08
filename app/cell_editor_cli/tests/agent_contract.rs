//! Profile selection and offline discovery must never cause an extra Host request.
use cell_editor_host::automation::{BridgeError, Instance, Reply};
use cell_editor_cli::{
    args,
    backend::{ReadRequest, Transport},
    output, run_with_transport,
};
use serde_json::{Value, json};
use std::ffi::OsString;

struct NoHost;
impl Transport for NoHost {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("offline contract discovered a Host")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        panic!("offline contract attached")
    }
    fn request(&mut self, _: &Instance, _: ReadRequest) -> Reply {
        panic!("offline contract dispatched")
    }
    fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
        panic!("offline contract waited")
    }
}

#[test]
fn contract_is_offline_and_input_free() {
    let args = args::parse(["agent", "contract"].map(OsString::from)).unwrap();
    let result = run_with_transport(args, &mut std::io::empty(), &mut NoHost);
    assert_eq!(result.exit_code, 0);
    assert_eq!(result.value["profile_id"], "cell.agent_reply");
    assert_eq!(
        result.value["reply_schema"]["properties"]["schema_id"]["const"],
        "cell.agent_reply"
    );
    assert_eq!(result.value["reply_schema"]["additionalProperties"], false);
    assert_eq!(result.value["retention"]["durable_deduplication"], false);
    for words in [
        vec!["agent", "contract", "--project", "/does/not/exist"],
        vec!["agent", "contract", "--file", "missing.json"],
    ] {
        assert!(args::parse(words.into_iter().map(OsString::from)).is_err());
    }
}

#[test]
fn explicit_query_contract_declares_the_original_codec_required_fields() {
    use cell_editor_host::automation::agent_discovery::AgentQueryInput;
    let args = args::parse(["agent", "contract"].map(OsString::from)).unwrap();
    let result = run_with_transport(args, &mut std::io::empty(), &mut NoHost);
    let query = &result.value["read_inputs"]["agent.query"]["properties"]["query"];
    assert_eq!(query["required"], json!(["kinds", "include_descendants"]));
    let asset = "asset:00000000-0000-4000-8000-000000000001";
    let valid = json!({"asset":asset,"query":{"kinds":[],"include_descendants":false,"limit":2}});
    let decoded: AgentQueryInput = serde_json::from_value(valid.clone()).unwrap();
    assert_eq!(decoded.query.limit, Some(2));
    for required in query["required"].as_array().unwrap() {
        let mut absent = valid.clone();
        absent["query"]
            .as_object_mut()
            .unwrap()
            .remove(required.as_str().unwrap());
        assert!(serde_json::from_value::<AgentQueryInput>(absent).is_err());
    }
    // An absent query is still the original default, never an SDK reconstruction.
    assert!(serde_json::from_value::<AgentQueryInput>(json!({"asset":asset})).is_ok());
}

#[test]
fn profile_retains_original_receipt_and_process_status() {
    let raw = json!({"operation":"original","receipt":{"state":"completed","result":{"command_id":"original","status":"applied","result_body_omitted":true,"wire_error":"result_body_unavailable"}}});
    let outcome = output::CliOutcome::value(raw.clone());
    assert_eq!(outcome.exit_code, 1);
    let mut bytes = Vec::new();
    output::write_agent(
        &outcome,
        cell_editor_host::automation::agent_protocol::AgentIntent::Save,
        &mut bytes,
    )
    .unwrap();
    let reply: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(reply["schema_id"], "cell.agent_reply");
    assert_eq!(reply["effect"], "published");
    assert_eq!(reply["delivery"], "body_unavailable");
    assert_eq!(reply["exit_code"], 1);
    assert_eq!(reply["result"], raw);
    assert_eq!(bytes.iter().filter(|&&b| b == b'\n').count(), 1);
    let mut legacy = Vec::new();
    output::write(&outcome, true, &mut legacy).unwrap();
    let legacy: Value = serde_json::from_slice(&legacy).unwrap();
    assert_eq!(legacy["schema_id"], "cell.automation_cli_reply");
    assert_eq!(legacy["value"], raw);
}

#[test]
fn stream_and_aggregate_profiles_are_not_silently_reinterpreted() {
    for words in [
        vec!["--agent", "batch", "--file", "-"],
        vec![
            "--agent",
            "session",
            "serve",
            "--project",
            "/does/not/exist",
            "--write",
        ],
    ] {
        assert!(args::parse(words.into_iter().map(OsString::from)).is_err());
    }
    assert!(args::parse(["--agent", "--agent", "capabilities"].map(OsString::from)).is_err());
    let args = args::parse(["--agent", "--json", "capabilities"].map(OsString::from)).unwrap();
    assert!(args.agent && args.json);
}

#[test]
fn outer_save_body_omission_cannot_be_reported_as_complete_success() {
    let raw = json!({"operation":"original","receipt":{"state":"completed","result":{"command":{"command_id":"save","status":"applied"},"saved_through":{"seq":1},"result_body_omitted":true,"wire_error":"result_body_unavailable"}}});
    assert_eq!(output::classify(&raw), 1);
    let reply = cell_editor_host::automation::agent_protocol::AgentReply::from_original(
        raw,
        1,
        cell_editor_host::automation::agent_protocol::AgentIntent::Save,
    );
    assert_eq!(
        reply.delivery,
        cell_editor_host::automation::agent_protocol::AgentDelivery::BodyUnavailable
    );
}
