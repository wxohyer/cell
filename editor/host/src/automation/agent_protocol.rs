//! Agent presentation of original outcomes. This module never executes or replays requests.
use serde::Serialize;
use serde_json::{Value, json};

pub const AGENT_REPLY_SCHEMA_ID: &str = "cell.agent_reply";
pub const AGENT_REPLY_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentIntent {
    Read,
    Prepare,
    Edit,
    Save,
    Control,
    Observe,
    Release,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentCompletion {
    Succeeded,
    Failed,
    Pending,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentEffect {
    NotApplicable,
    None,
    AcceptedInSession,
    Published,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentDelivery {
    Full,
    BodyUnavailable,
    AcknowledgedSummary,
    ReleaseAcknowledgement,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentNextAction {
    ObserveOriginal,
    RecoverSession,
    Replan,
    Readback,
    ConsumeThenRelease,
}

/// Output-only envelope. Evidence is copied only from protocol result positions;
/// arbitrary author properties are never interpreted as control or durability.
#[derive(Debug, Serialize)]
pub struct AgentReply {
    pub schema_id: String,
    pub schema_version: u32,
    pub intent: AgentIntent,
    pub completion: AgentCompletion,
    pub effect: AgentEffect,
    pub delivery: AgentDelivery,
    pub exit_code: u8,
    pub operation: Option<String>,
    pub source: Value,
    pub durability: Value,
    pub next_actions: Vec<AgentNextAction>,
    /// Exact original value, including complete Diff, diagnostics and error.
    pub result: Value,
}

impl AgentReply {
    /// `exit_code` is the original frontend classification, never a new success rule.
    /// Lack of an operation ID is not evidence that a request was never dispatched.
    pub fn from_original(result: Value, exit_code: u8, intent: AgentIntent) -> Self {
        let receipt = result.get("receipt");
        let state = receipt.and_then(|r| r["state"].as_str());
        let payload = match state {
            Some("completed") => &result["receipt"]["result"],
            Some("acknowledged" | "payload_expired") => &result["receipt"]["summary"],
            _ => &result,
        };
        let command = payload
            .get("command")
            .filter(|v| v.is_object())
            .unwrap_or(payload);
        let status = command.get("status").and_then(Value::as_str);
        let command_result = command.get("command_id").is_some()
            || payload.get("command").is_some_and(Value::is_object);
        let operation = result
            .get("operation")
            .or_else(|| result.get("error").and_then(|v| v.get("operation")))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let write_transport_failure = !matches!(
            intent,
            AgentIntent::Read | AgentIntent::Prepare | AgentIntent::Observe | AgentIntent::Release
        ) && result.get("error").is_some_and(|error| {
            matches!(
                error["code"].as_str(),
                Some(
                    "transport"
                        | "offline"
                        | "instance_unavailable"
                        | "instance_changed"
                        | "storage_unavailable"
                )
            )
        });
        let completion = if state == Some("pending") {
            AgentCompletion::Pending
        } else if exit_code == 7 || state == Some("unknown") || write_transport_failure {
            AgentCompletion::Unknown
        } else if exit_code != 0 {
            AgentCompletion::Failed
        } else {
            AgentCompletion::Succeeded
        };
        let body_unavailable = state == Some("payload_expired")
            || matches!(status, Some("result_details_expired" | "payload_expired"))
            || command["result_body_omitted"] == true
            || command["wire_error"] == "result_body_unavailable"
            || payload["result_body_omitted"] == true
            || payload["wire_error"] == "result_body_unavailable";
        let delivery = if result["acknowledged"] == true {
            AgentDelivery::ReleaseAcknowledgement
        } else if state == Some("acknowledged") {
            AgentDelivery::AcknowledgedSummary
        } else if body_unavailable {
            AgentDelivery::BodyUnavailable
        } else if matches!(
            completion,
            AgentCompletion::Pending | AgentCompletion::Unknown
        ) {
            AgentDelivery::Unavailable
        } else {
            AgentDelivery::Full
        };
        let effect = if matches!(
            completion,
            AgentCompletion::Pending | AgentCompletion::Unknown
        ) {
            AgentEffect::Unknown
        } else if command_result && status == Some("accepted_in_session") {
            AgentEffect::AcceptedInSession
        } else if command_result && status == Some("applied") {
            AgentEffect::Published
        } else if command_result
            && matches!(
                status,
                Some("validated" | "rejected" | "conflict" | "unsupported")
            )
        {
            AgentEffect::None
        } else if matches!(intent, AgentIntent::Control | AgentIntent::Observe)
            && payload["author_history_changed"] == false
            && payload["run"].is_string()
            && payload["state"].is_string()
        {
            AgentEffect::NotApplicable
        } else if matches!(
            intent,
            AgentIntent::Read | AgentIntent::Prepare | AgentIntent::Observe | AgentIntent::Release
        ) {
            AgentEffect::NotApplicable
        } else {
            AgentEffect::Unknown
        };
        // Only exact original lifecycle evidence proves project-wide publication.
        // A Save prefix or an Applied command is deliberately insufficient.
        let lifecycle = payload
            .get("status")
            .filter(|v| v.is_object())
            .unwrap_or(payload);
        let durability = json!({
            "fully_published":lifecycle.get("fully_published").filter(|v|v.is_boolean()),
            "saved_through":payload.get("saved_through").or_else(||lifecycle.get("saved_through")),
            "recovery_synced":lifecycle.get("recovery_synced"),
            "published_revision":command.get("published_revision").or_else(||lifecycle.get("published_revision")),
            "scope":"original_result_only"
        });
        let source = payload
            .get("context")
            .or_else(|| result.get("context"))
            .or_else(|| {
                if matches!(intent, AgentIntent::Control | AgentIntent::Observe)
                    && payload["run"].is_string()
                {
                    payload.get("frozen_source")
                } else {
                    None
                }
            })
            .cloned()
            .unwrap_or(Value::Null);
        let next_actions = if matches!(
            completion,
            AgentCompletion::Pending | AgentCompletion::Unknown
        ) {
            vec![if operation.is_some() {
                AgentNextAction::ObserveOriginal
            } else {
                AgentNextAction::RecoverSession
            }]
        } else if body_unavailable {
            vec![AgentNextAction::Readback]
        } else if exit_code == 4 {
            vec![AgentNextAction::Replan]
        } else if effect == AgentEffect::Unknown {
            vec![AgentNextAction::RecoverSession]
        } else if operation.is_some() && delivery == AgentDelivery::Full {
            vec![AgentNextAction::ConsumeThenRelease]
        } else {
            Vec::new()
        };
        Self {
            schema_id: AGENT_REPLY_SCHEMA_ID.into(),
            schema_version: AGENT_REPLY_SCHEMA_VERSION,
            intent,
            completion,
            effect,
            delivery,
            exit_code,
            operation,
            source,
            durability,
            next_actions,
            result,
        }
    }
}

/// Offline discovery of the presentation contract; no Host, grants or author data.
pub fn contract() -> Value {
    json!({
        "profile_id":AGENT_REPLY_SCHEMA_ID,"profile_version":AGENT_REPLY_SCHEMA_VERSION,
        "completion":["succeeded","failed","pending","unknown"],
        "effect":["not_applicable","none","accepted_in_session","published","unknown"],
        "delivery":["full","body_unavailable","acknowledged_summary","release_acknowledgement","unavailable"],
        "next_actions":["observe_original","recover_session","replan","readback","consume_then_release"],
        "raw_result":"result retains the exact original value; exit_code retains its original classification",
        "durability":"only original evidence; null means unproven; project-wide Save needs exact fully_published",
        "retry":"never replay an uncertain write; operation/request IDs are not durable idempotency keys",
        "ack":"explicit only, after consuming the complete result; Pending/Unknown cannot be released",
        "retention":{"prepared_seconds":300,"receipt_seconds":600,"fact_capacity":super::protocol::MAX_TOMBSTONES,"facts":"until this Host startup ends; no TTL; new operation backpressure at capacity","durable_deduplication":false},
        "read_inputs":super::agent_discovery::read_inputs(),
        "authoring_inputs":super::agent_authoring::inputs(),
        "reply_schema":{
            "type":"object","additionalProperties":false,
            "required":["schema_id","schema_version","intent","completion","effect","delivery","exit_code","operation","source","durability","next_actions","result"],
            "properties":{
                "schema_id":{"const":AGENT_REPLY_SCHEMA_ID},"schema_version":{"const":AGENT_REPLY_SCHEMA_VERSION},
                "intent":{"enum":["read","prepare","edit","save","control","observe","release","unknown"]},
                "completion":{"enum":["succeeded","failed","pending","unknown"]},
                "effect":{"enum":["not_applicable","none","accepted_in_session","published","unknown"]},
                "delivery":{"enum":["full","body_unavailable","acknowledged_summary","release_acknowledgement","unavailable"]},
                "exit_code":{"type":"integer","minimum":0,"maximum":255},
                "operation":{"type":["string","null"]},"source":{"type":["object","null"],"description":"Original context when present; null means no source proof in this result"},
                "durability":{"type":"object","description":"Only original_result_only evidence; absent proof fields are null"},
                "next_actions":{"type":"array","items":{"enum":["observe_original","recover_session","replan","readback","consume_then_release"]}},
                "result":{"description":"Exact original JSON value; method-specific schema remains authoritative"}
            }
        },
        "output":"one compact JSON object per invocation; diagnostics on stderr; legacy output unchanged without --agent"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_and_saved_are_distinct_and_original_diff_is_retained() {
        let raw = json!({"operation":"original","receipt":{"state":"completed","result":{"command_id":"cmd","status":"accepted_in_session","changes":[{"full":"diff"}],"published_revision":4}}});
        let reply = AgentReply::from_original(raw.clone(), 0, AgentIntent::Edit);
        assert_eq!(reply.effect, AgentEffect::AcceptedInSession);
        assert_eq!(reply.durability["fully_published"], Value::Null);
        assert_eq!(reply.result, raw);
        assert_eq!(
            reply.next_actions,
            vec![AgentNextAction::ConsumeThenRelease]
        );
    }

    #[test]
    fn applied_body_omitted_is_known_effect_with_failed_delivery() {
        let reply = AgentReply::from_original(
            json!({"receipt":{"state":"completed","result":{"command_id":"cmd","status":"applied","result_body_omitted":true}}}),
            1,
            AgentIntent::Save,
        );
        assert_eq!(reply.completion, AgentCompletion::Failed);
        assert_eq!(reply.effect, AgentEffect::Published);
        assert_eq!(reply.delivery, AgentDelivery::BodyUnavailable);
        assert_eq!(reply.next_actions, vec![AgentNextAction::Readback]);
    }

    #[test]
    fn uncertain_nested_result_and_pending_never_offer_release() {
        for state in ["completed", "pending", "unknown"] {
            let reply = AgentReply::from_original(
                json!({"operation":"original","receipt":{"state":state,"result":{"command_id":"cmd","status":"rejected","diagnostics":[{"code":"unknown"}]}}}),
                7,
                AgentIntent::Edit,
            );
            assert_eq!(reply.effect, AgentEffect::Unknown);
            assert_eq!(reply.next_actions, vec![AgentNextAction::ObserveOriginal]);
        }
    }

    #[test]
    fn transport_without_operation_does_not_mean_not_sent() {
        let reply =
            AgentReply::from_original(json!({"error":{"code":"transport"}}), 6, AgentIntent::Edit);
        assert_eq!(reply.effect, AgentEffect::Unknown);
        assert_eq!(reply.completion, AgentCompletion::Unknown);
        assert!(
            !reply
                .next_actions
                .contains(&AgentNextAction::ConsumeThenRelease)
        );
    }

    #[test]
    fn author_fields_are_not_durability_or_receipt_evidence() {
        let raw = json!({"snapshot":{"nodes":[{"properties":{"fully_published":true,"status":"applied","error":"unknown"}}]}});
        let reply = AgentReply::from_original(raw, 0, AgentIntent::Read);
        assert_eq!(reply.effect, AgentEffect::NotApplicable);
        assert_eq!(reply.completion, AgentCompletion::Succeeded);
        assert_eq!(reply.durability["fully_published"], Value::Null);
    }

    #[test]
    fn run_observation_retains_original_source_without_claiming_author_writes() {
        let source = json!({"policy":"ConfirmedAuthor","fingerprint":"original-frozen"});
        let raw = json!({"operation":"run-read","receipt":{"state":"completed","result":{"run":"bprun:original","state":"running","author_history_changed":false,"frozen_source":source}}});
        for intent in [AgentIntent::Observe, AgentIntent::Control] {
            let reply = AgentReply::from_original(raw.clone(), 0, intent);
            assert_eq!(reply.source, source);
            assert_eq!(reply.effect, AgentEffect::NotApplicable);
            assert_eq!(reply.delivery, AgentDelivery::Full);
            assert_eq!(reply.result, raw);
        }
        let unknown = AgentReply::from_original(
            json!({"operation":"run-read","receipt":{"state":"pending"}}),
            7,
            AgentIntent::Observe,
        );
        assert_eq!(unknown.effect, AgentEffect::Unknown);
        assert_eq!(unknown.source, Value::Null);
        let author = AgentReply::from_original(
            json!({"snapshot":{"properties":{"frozen_source":source}}}),
            0,
            AgentIntent::Read,
        );
        assert_eq!(author.source, Value::Null);
    }

    #[test]
    fn tombstone_does_not_promise_full_body_or_deduplication() {
        let reply = AgentReply::from_original(
            json!({"operation":"old","receipt":{"state":"acknowledged","summary":{"command_id":"cmd","status":"accepted_in_session","complete_diff":false}}}),
            0,
            AgentIntent::Observe,
        );
        assert_eq!(reply.delivery, AgentDelivery::AcknowledgedSummary);
        assert_eq!(reply.effect, AgentEffect::AcceptedInSession);
        assert!(reply.next_actions.is_empty());
    }

    #[test]
    fn lifecycle_proof_is_not_synthesized_from_save_prefix() {
        let prefix =
            json!({"command":{"command_id":"save","status":"applied"},"saved_through":{"seq":5}});
        let reply = AgentReply::from_original(prefix, 0, AgentIntent::Save);
        assert_eq!(reply.durability["fully_published"], Value::Null);
        let proof = AgentReply::from_original(
            json!({"fully_published":false,"saved_through":{"seq":5},"cursor":{"seq":5}}),
            0,
            AgentIntent::Read,
        );
        assert_eq!(proof.durability["fully_published"], false);
    }

    #[test]
    fn outer_save_omission_and_release_ack_are_not_full_original_results() {
        let reply = AgentReply::from_original(
            json!({"operation":"save","receipt":{"state":"completed","result":{"command":{"command_id":"save","status":"applied"},"saved_through":{"seq":1},"result_body_omitted":true,"wire_error":"result_body_unavailable"}}}),
            1,
            AgentIntent::Save,
        );
        assert_eq!(reply.effect, AgentEffect::Published);
        assert_eq!(reply.delivery, AgentDelivery::BodyUnavailable);
        assert!(
            !reply
                .next_actions
                .contains(&AgentNextAction::ConsumeThenRelease)
        );
        let ack = AgentReply::from_original(
            json!({"operation":"old","acknowledged":true,"session_generation":1}),
            0,
            AgentIntent::Release,
        );
        assert_eq!(ack.delivery, AgentDelivery::ReleaseAcknowledgement);
        assert!(ack.next_actions.is_empty());
    }
}
