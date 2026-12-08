//! CLI presentation checks. Wire fixtures deliberately do not claim a real
//! Core result query or spawned CLI process was exercised.
use super::*;
use cell_editor_host::automation::agent_protocol::{
    AgentDelivery, AgentEffect, AgentIntent, AgentReply,
};

#[test]
fn expired_known_fact_is_incomplete_delivery_with_original_effect() {
    for (status, effect) in [
        ("accepted_in_session", AgentEffect::AcceptedInSession),
        ("applied", AgentEffect::Published),
    ] {
        let value = json!({
            "schema_id":"cell.command_result", "schema_version":1,
            "command":{"command_id":"projectcmd:original", "status":status},
            "known_core_outcome":true, "result_details_expired":true,
            "result_body_omitted":true, "complete_diff":false,
            "wire_error":"result_body_unavailable", "retry_safe":false
        });
        let outcome = CliOutcome::value(value.clone());
        assert_eq!(outcome.exit_code, FAILURE);
        let reply =
            AgentReply::from_original(value.clone(), outcome.exit_code, AgentIntent::Observe);
        assert_eq!(reply.effect, effect);
        assert_eq!(reply.delivery, AgentDelivery::BodyUnavailable);
        assert_eq!(reply.result, value);
        assert_eq!(reply.result["retry_safe"], false);
    }
}

#[test]
fn unknown_fact_stays_undetermined_and_payload_expired_keeps_applied_effect() {
    let unknown = CliOutcome::value(json!({
        "schema_id":"cell.command_result", "schema_version":1,
        "command":{"status":"unknown"},
        "retry_safe":false,"reconciliation_required":true
    }));
    assert_eq!(unknown.exit_code, UNDETERMINED);
    let unknown_reply =
        AgentReply::from_original(unknown.value, unknown.exit_code, AgentIntent::Observe);
    assert_eq!(unknown_reply.effect, AgentEffect::Unknown);
    let expired = CliOutcome::value(json!({
        "operation":"original-host-operation",
        "receipt":{"state":"payload_expired", "summary":{
            "state":"completed","command_id":"projectcmd:original","status":"applied",
            "result_body_omitted":true,"complete_diff":false,
            "wire_error":"result_body_unavailable","retry_safe":false
        }},"retry_safe":false
    }));
    assert_eq!(expired.exit_code, FAILURE);
    let reply = AgentReply::from_original(expired.value, expired.exit_code, AgentIntent::Observe);
    assert_eq!(reply.effect, AgentEffect::Published);
    assert_eq!(reply.delivery, AgentDelivery::BodyUnavailable);
    assert_eq!(reply.result["retry_safe"], false);
}
