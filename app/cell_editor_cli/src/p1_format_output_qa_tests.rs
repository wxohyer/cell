use super::*;
use cell_editor::automation::agent_protocol::AgentIntent;
fn proof() -> cell_project::ProjectFormatMigrationProof {
    cell_project::ProjectFormatMigrationProof {
        schema_version: 1,
        command_id: "projectcmd:00000000-0000-0000-0000-00003a9a7100"
            .parse()
            .unwrap(),
        project_id: "project:00000000-0000-0000-0000-00003a9a7101"
            .parse()
            .unwrap(),
        intent_hash: db::BlobId::for_bytes(b"intent"),
        plan_hash: db::BlobId::for_bytes(b"plan"),
        direction: cell_project::ProjectFormatMigrationDirection::Complete,
        manifest_hash: db::BlobId::for_bytes(b"manifest"),
        head_hash: db::BlobId::for_bytes(b"head"),
    }
}
fn result(action: &str, status: &str) -> Value {
    json!({"schema_id":"cell.project.format_migration_result","schema_version":1,"action":action,"status":status,"command_id":proof().command_id})
}
fn agent(value: Value) -> Value {
    let original = value.clone();
    let outcome = CliOutcome::value(value);
    let mut bytes = vec![];
    write_agent(&outcome, AgentIntent::Unknown, &mut bytes).unwrap();
    let reply: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(reply["result"], original);
    assert!(reply["durability"]["fully_published"].is_null());
    reply
}
#[test]
fn typed_terminal_format_proofs_classify_each_direction_and_preserve_original_result() {
    for action in ["apply", "recover", "query"] {
        for rollback in [false, true] {
            let mut p = proof();
            if rollback {
                p.direction = cell_project::ProjectFormatMigrationDirection::RollBack;
            }
            let mut value = result(
                action,
                if action == "query" {
                    "queried"
                } else {
                    "migrated"
                },
            );
            if action == "query" {
                value["migration"] =
                    serde_json::to_value(cell_project::ProjectFormatMigrationState::Settled(p))
                        .unwrap();
            } else {
                value["proof"] = serde_json::to_value(p).unwrap();
            }
            let reply = agent(value);
            if action == "apply" && rollback {
                assert_eq!(reply["exit_code"], 7);
                assert_eq!(reply["effect"], "unknown");
            } else {
                assert_eq!(reply["exit_code"], 0);
                assert_eq!(reply["effect"], "published");
                assert_eq!(
                    reply["durability"]["format_migration"]["terminal_confirmed"],
                    true
                );
            }
        }
    }
}
#[test]
fn pending_notstarted_malformed_and_wrong_command_proofs_never_invent_publication() {
    let mut pending = result("query", "queried");
    pending["migration"] = json!({"state":"pending"});
    let reply = agent(pending);
    assert_eq!(reply["exit_code"], 7);
    assert_eq!(reply["completion"], "pending");
    assert_eq!(reply["effect"], "unknown");
    let mut notstarted = result("query", "queried");
    notstarted["migration"] = json!({"state":"not_started"});
    let reply = agent(notstarted);
    assert_eq!(reply["exit_code"], 0);
    assert_eq!(reply["effect"], "none");
    for mode in 0..3 {
        let mut value = result("apply", "migrated");
        value["proof"] = serde_json::to_value(proof()).unwrap();
        match mode {
            0 => {
                value["proof"]["command_id"] = serde_json::to_value(
                    "projectcmd:00000000-0000-0000-0000-00003a9bf7a0"
                        .parse::<cell_project::ProjectCommandId>()
                        .unwrap(),
                )
                .unwrap()
            }
            1 => value["proof"]["schema_version"] = 2.into(),
            _ => value["proof"] = json!({"partial":true}),
        }
        let reply = agent(value);
        assert_eq!(reply["exit_code"], 7);
        assert_eq!(reply["effect"], "unknown");
    }
}
#[test]
fn format_plan_inspect_are_readonly_and_query_transport_cannot_mean_not_applied() {
    let p = proof();
    let mut plan = result("plan", "planned");
    plan["plan"] = json!({"command_id":p.command_id,"project_id":p.project_id,"project_name":"QA","manifest_hash":p.manifest_hash,"head_hash":p.head_hash,"files":[]});
    for value in [plan, result("inspect", "inspected")] {
        let reply = agent(value);
        assert_eq!(reply["intent"], "read");
        assert_eq!(reply["effect"], "not_applicable");
    }
    for code in ["lease_busy", "transport", "storage_unavailable"] {
        let mut value = result("query", "rejected");
        value["error"] = json!({"code":code,"message":"injected QA failure","operation":null});
        let reply = agent(value);
        assert_ne!(reply["effect"], "none");
        assert_ne!(reply["effect"], "published");
        assert_eq!(reply["effect"], "unknown");
    }
}
