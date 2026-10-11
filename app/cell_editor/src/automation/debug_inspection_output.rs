//! Private inspection projections reuse the existing source, frame and value redaction.
use super::*;
use crate::automation::debug_protocol::{DebugHistoryRef, DebugScope};

pub fn pin_site(value: DebugPinSite) -> Json {
    json!({"source":DebugSource::from(value.source),"runtime_node":value.runtime_node,"pin":value.pin,"input":value.input,"type":value_type(value.ty)})
}
pub fn pin(value: DebugPinSnapshot) -> Json {
    let state = match value.state {
        DebugPinState::Cached => "cached",
        DebugPinState::NotEvaluated => "not_evaluated",
        DebugPinState::Unavailable => "unavailable",
        DebugPinState::Truncated => "truncated",
    };
    json!({"source":DebugSource::from(value.source),"frame":value.frame,"type":value_type(value.ty),"value":redacted(value.value.as_ref()),"state":state})
}
pub fn trace(value: DebugTraceSnapshot) -> Json {
    json!({"scope":DebugScope::from(value.scope),"code_source":value.definition_source.map(definition),"events":value.events.into_iter().map(|v|json!({"sequence":v.sequence,"steps_used":v.steps_used,"cursor":cursor(v.cursor)})).collect::<Vec<_>>(),"total":value.total,"dropped":value.dropped,"truncated":value.truncated,"enabled":value.enabled,"author_history_changed":false})
}
pub fn history(value: DebugHistoryEntry) -> Json {
    json!({"lease":DebugHistoryRef::from(value.lease),"state":state(&value.state),"code_source":value.code_source.map(definition),"endpoint_source":value.endpoint_source.map(resource),"fault_message":hidden_message(value.fault_message.as_deref())})
}
fn hidden_message(value: Option<&str>) -> Json {
    if value.is_some() {
        json!({"redacted":true})
    } else {
        Json::Null
    }
}
pub fn fault(value: DebugFaultSnapshot) -> Json {
    json!({"scope":DebugScope::from(value.scope),"code_source":value.definition_source.map(definition),"source":value.source.map(DebugSource::from),"frames":value.frames.into_iter().map(frame).collect::<Vec<_>>(),"pins":value.pins.into_iter().map(pin).collect::<Vec<_>>(),"message":hidden_message(Some(&value.message)),"steps_used":value.steps_used,"charged_bytes":value.charged_bytes,"truncated":value.truncated,"author_history_changed":false})
}
pub fn captured_variables(
    lease: cell_runtime::DebugHistoryLease,
    values: Vec<DebugVariableRow>,
    next_offset: Option<usize>,
    bytes: usize,
    truncated: bool,
    total: usize,
) -> Json {
    json!({"lease":DebugHistoryRef::from(lease),"values":values.into_iter().map(|v|json!({"id":v.id,"type":value_type(v.ty),"value":redacted(v.value.as_ref()),"truncated":v.truncated})).collect::<Vec<_>>(),"next_offset":next_offset,"bytes":bytes,"captured":true,"truncated":truncated,"total":total,"author_history_changed":false})
}
pub fn capture_policy(value: DebugCapturePolicy) -> Json {
    json!({"trace_events":value.trace_events,"trace_bytes":value.trace_bytes,"fault_limits":{"frames":value.fault_limits.frames,"values":value.fault_limits.values,"bytes":value.fault_limits.bytes},"capture_faults":value.capture_faults})
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn fault_pin_and_message_payloads_remain_hidden_with_bounded_encoding() {
        let source = blueprint::SourceLocation {
            owner: blueprint::SourceOwner {
                project: SystemIdGenerator.generate::<db::ProjectId>().into_raw(),
                resource: SystemIdGenerator.generate::<db::AssetId>().into_raw(),
                definition: SystemIdGenerator.generate(),
            },
            graph: SystemIdGenerator.generate(),
            node: Some(SystemIdGenerator.generate()),
            pin: Some(SystemIdGenerator.generate()),
            port: None,
        };
        for value in [
            Value::Str("protected-test-only".into()),
            Value::Text("protected-test-only".into()),
            Value::Object("protected-test-only".into()),
        ] {
            let output = pin(DebugPinSnapshot {
                source: source.clone(),
                frame: SystemIdGenerator.generate(),
                ty: value.value_type(),
                value: Some(value),
                state: DebugPinState::Cached,
            });
            assert_eq!(output["value"], json!({"redacted":true}));
            let bytes = crate::automation::protocol::encode_bounded(&output, 4096).unwrap();
            assert!(
                !String::from_utf8(bytes)
                    .unwrap()
                    .contains("protected-test-only")
            );
            assert!(crate::automation::protocol::encode_bounded(&output, 1).is_err());
        }
        assert_eq!(
            hidden_message(Some("private error contains protected-test-only")),
            json!({"redacted":true})
        );
        assert_eq!(hidden_message(None), Json::Null);
    }
    #[test]
    fn fault_time_variables_are_projected_from_the_supplied_snapshot_only() {
        let owner = blueprint::OwnerHandle {
            run: SystemIdGenerator.generate(),
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        let instance = blueprint::InstanceHandle {
            owner,
            instance: SystemIdGenerator.generate(),
            generation: 1,
        };
        let lease = cell_runtime::DebugHistoryLease {
            scope: blueprint::InvocationScope {
                run: owner.run,
                owner,
                instance,
                invocation: SystemIdGenerator.generate(),
                task: SystemIdGenerator.generate(),
            },
            generation: 5,
        };
        let output = captured_variables(
            lease,
            vec![DebugVariableRow {
                id: SystemIdGenerator.generate(),
                ty: ValueType::Str,
                value: Some(Value::Str("old-private-value".into())),
                truncated: false,
            }],
            None,
            4096,
            true,
            7,
        );
        assert_eq!(output["lease"]["generation"], 5);
        assert_eq!(output["values"][0]["value"], json!({"redacted":true}));
        assert_eq!(output["captured"], true);
        assert_eq!(output["truncated"], true);
        assert_eq!(output["total"], 7);
        let bytes = crate::automation::protocol::encode_bounded(&output, 4096).unwrap();
        assert!(
            !String::from_utf8(bytes)
                .unwrap()
                .contains("old-private-value")
        );
        let summary = history(DebugHistoryEntry {
            lease,
            state: DebugTargetState::Faulted,
            code_source: None,
            endpoint_source: None,
            fault_message: Some("fault-private-value".into()),
        });
        assert_eq!(summary["fault_message"], json!({"redacted":true}));
        let snapshot = fault(DebugFaultSnapshot {
            scope: lease.scope,
            definition_source: None,
            source: None,
            frames: vec![],
            pins: vec![],
            message: "fault-private-value".into(),
            steps_used: 9,
            charged_bytes: 4096,
            truncated: false,
        });
        assert_eq!(snapshot["message"], json!({"redacted":true}));
        assert_eq!(snapshot["steps_used"], 9);
        assert!(
            !String::from_utf8(
                crate::automation::protocol::encode_bounded(&snapshot, 4096).unwrap()
            )
            .unwrap()
            .contains("fault-private-value")
        );
    }
}
