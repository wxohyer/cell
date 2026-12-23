//! Exact runtime wire shapes, independent of platform transport.
use super::schema::{object, typed_id};
use serde_json::{Value, json};
pub fn owner() -> Value {
    object(
        json!({"run":typed_id::<blueprint::RunId>(),"owner":typed_id::<blueprint::OwnerId>(),"generation":{"type":"integer","minimum":1}}),
        &["run", "owner", "generation"],
    )
}
pub fn instance() -> Value {
    object(
        json!({"owner":owner(),"instance":typed_id::<blueprint::BehaviorInstanceId>(),"generation":{"type":"integer","minimum":1}}),
        &["owner", "instance", "generation"],
    )
}
pub fn region() -> Value {
    object(
        json!({
            "run":typed_id::<blueprint::RunId>(),
            "name":{"type":"string","minLength":1},
            "generation":{"type":"integer","minimum":0},
            "size":object(json!({"width":{"type":"number","minimum":0},"height":{"type":"number","minimum":0}}), &["width","height"]),
            "available":{"type":"boolean","description":"Currently neither occupied nor reserved; not a mount lease."},
            "occupant":{"oneOf":[owner(),{"type":"null"}]},
            "reserved":{"oneOf":[owner(),{"type":"null"}]},
        }),
        &[
            "run",
            "name",
            "generation",
            "size",
            "available",
            "occupant",
            "reserved",
        ],
    )
}
pub fn target() -> Value {
    object(
        json!({"owner":owner(),"kind":{"const":"ui_widget"},"object":typed_id::<super::runtime_protocol::RuntimeObjectId>(),"generation":{"type":"integer","minimum":1}}),
        &["owner", "kind", "object", "generation"],
    )
}
pub fn action() -> Value {
    let scalar = json!({"oneOf":[object(json!({"kind":{"const":"boolean"},"value":{"type":"boolean"}}),&["kind","value"]),object(json!({"kind":{"const":"integer"},"value":{"type":"integer","minimum":-9_007_199_254_740_991_i64,"maximum":9_007_199_254_740_991_i64}}),&["kind","value"]),object(json!({"kind":{"const":"number"},"value":{"type":"number"}}),&["kind","value"])]});
    let point2 = json!({"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2});
    json!({"oneOf":[
        object(json!({"action":{"enum":["focus","activate","submit","toggle","scroll_into_view"]}}),&["action"]),
        object(json!({"action":{"const":"set_text"},"value":{"type":"string","maxLength":16384}}),&["action","value"]),
        object(json!({"action":{"const":"set_value"},"value":scalar}),&["action","value"]),
        object(json!({"action":{"const":"pointer_drag"},"from":point2,"to":point2,"button":{"enum":["primary","secondary","middle"]},"steps":{"type":"integer","minimum":1,"maximum":32}}),&["action","from","to"]),
        object(json!({"action":{"const":"pointer_wheel"},"position":{"oneOf":[point2,{"type":"null"}]},"delta":point2}),&["action","delta"])
    ]})
}
pub fn inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    let run = typed_id::<blueprint::RunId>();
    let mut tools = vec![
        (
            "run.public_number.revoke",
            "Revoke only read or write of the exact current Run public Number grant generation. Write grant required; no author mutation.",
            object(
                json!({"run":run,"expected_grant_generation":{"type":"integer","minimum":1},"access":{"enum":["read","write"]}}),
                &["run", "expected_grant_generation", "access"],
            ),
            false,
        ),
        (
            "run.scene_animator.revoke",
            "Revoke only read or seek of the exact current Run Scene Animator grant generation. Does not change author state. Write grant required.",
            object(
                json!({"run":run,"expected_grant_generation":{"type":"integer","minimum":1},"access":{"enum":["read","seek"]}}),
                &["run", "expected_grant_generation", "access"],
            ),
            false,
        ),
        (
            "run.ui_value.revoke",
            "Revoke the exact current Run UI object read/write function grant generation. Does not change author state. Write grant required.",
            object(
                json!({"run":run,"expected_grant_generation":{"type":"integer","minimum":1}}),
                &["run", "expected_grant_generation"],
            ),
            false,
        ),
        (
            "run.diagnostics.revoke",
            "Revoke only the exact current Run diagnostic grant generation. Does not change author state or transfer authority to another run. Write grant required.",
            object(
                json!({"run":run,"expected_grant_generation":{"type":"integer","minimum":1}}),
                &["run", "expected_grant_generation"],
            ),
            false,
        ),
        (
            "run.cancel_start",
            "Cancel only the exact observed preparation sequence. Does not restart or cancel an unrelated run. Start still reports its original cancellation result; ack is never cancellation. Write grant required.",
            object(
                json!({"sequence":{"type":"integer","minimum":1}}),
                &["sequence"],
            ),
            false,
        ),
        (
            "run.start",
            "Freeze and run the project's main entry at the exact author baseline, independently of the active tab. Write grant required. Optional debug=true stops on actual startup entry before its first effect, using the same GUI startup path. Receipt remains Pending until preparation and installation succeed or fail; then observe the returned run. Never replay Unknown.",
            object(
                json!({"expected_revision":{"type":"integer","minimum":0},"debug":{"type":"boolean","default":false}}),
                &["expected_revision"],
            ),
            false,
        ),
        (
            "run.test_ui",
            "Freeze the exact current UI asset and its complete behavior without selecting an event or reading/writing main. The UI Owner remains live for repeated input. Uses the same GUI test session; layout/logic navigation does not restart it. Exact author baseline and write grant required. Pending until installed; no author save or history change.",
            object(
                json!({"asset":typed_id::<db::AssetId>(),"expected_revision":{"type":"integer","minimum":0}}),
                &["asset", "expected_revision"],
            ),
            false,
        ),
        (
            "run.pause",
            "Pause the exact observed run, including UI input and Scene clocks. Runtime only; write grant required.",
            object(json!({"run":run}), &["run"]),
            false,
        ),
        (
            "run.resume",
            "Resume the exact paused run. Old input leases remain retired. Runtime only; write grant required.",
            object(json!({"run":run}), &["run"]),
            false,
        ),
        (
            "run.stop",
            "Stop the exact run and release its owners, tasks and leases; does not undo author changes. Write grant required.",
            object(json!({"run":run}), &["run"]),
            false,
        ),
        (
            "run.observe",
            "Discover exact run state, typed owners/instances and the live registered UI regions, including empty and reserved regions before any UI mounts. Each region reports run, name, generation, size, available, occupant and reserved typed Owners. available means neither occupied nor reserved; it is an observation, not a mount lease. Reobserve after resize, mount or retirement. Native audio observation includes device status, listener availability and derived source world positions, playing flags and real device playback cursors. These values grant no playback authority. Null run discovers the current run or preparation state. Every request reauthorizes the full frozen resource closure. No private variables or payload logs.",
            object(json!({"run":{"oneOf":[run,{"type":"null"}]}}), &["run"]),
            true,
        ),
        (
            "run.ui.observe",
            "Observe an exact mounted UI owner, with source hierarchy, roles, labels, geometry and supported semantic actions. Each node includes opaque input_generation for that exact target, unaffected by unrelated widget display updates. The owner generation remains a strict complete observation lease. Password value/selection are redacted. Reobserve after every action, pause, resize or rebuild.",
            object(json!({"owner":owner()}), &["owner"]),
            true,
        ),
        (
            "run.ui.perform",
            "Perform a declared semantic action on a target returned by run.ui.observe. Use that node's input_generation as expected_generation for controls in a changing display, or the strict owner generation when a node-specific generation is absent. Target semantics, value, geometry, action availability, mounting and driver/view/focus identity must still match. Exact owner/target required; write grant required. Input follows runtime model and event FIFO, not author properties. Values never echoed. Rejects paused, hidden, disabled, protected selection and stale targets.",
            object(
                json!({"owner":owner(),"expected_generation":{"type":"string","minLength":1,"maxLength":1024},"target":target(),"action":action()}),
                &["owner", "expected_generation", "target", "action"],
            ),
            false,
        ),
        (
            "run.interfaces",
            "Observe formal exported interfaces of an exact Ready behavior instance and public property values. No private variable access. Text and opaque values are redacted; numeric values remain observable. Does not execute a free Host RPC.",
            object(json!({"instance":instance()}), &["instance"]),
            true,
        ),
    ];
    tools.extend(super::debug_schema::inputs());
    tools
}
pub fn bundle() -> Value {
    json!({"owner":owner(),"instance":instance(),"target":target(),"region":region(),"tools":inputs().into_iter().map(|(name,description,schema,read_only)|json!({"name":name,"description":description,"inputSchema":schema,"read_only":read_only})).collect::<Vec<_>>(),"receipt":"Every tool returns an operation; wait/get then ack only definite terminal results. Start waits for actual installation; later runtime faults are observed separately.","authority":"Runtime controls never produce author history. Grants and exact resource closure permission are rechecked per request. Private variable writes and arbitrary Host RPC are unavailable."})
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn declared_tools_decode_exact_requests_without_source_or_latest_defaults() {
        let owner = super::super::RuntimeOwnerRef {
            run: SystemIdGenerator.generate(),
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        let instance = super::super::RuntimeInstanceRef {
            owner,
            instance: SystemIdGenerator.generate(),
            generation: 1,
        };
        let target = super::super::RuntimeObjectRef {
            owner,
            kind: super::super::runtime_protocol::RuntimeObjectKind::UiWidget,
            object: SystemIdGenerator.generate(),
            generation: 1,
        };
        let examples = [
            ("run.cancel_start", json!({"sequence":1})),
            ("run.start", json!({"expected_revision":5})),
            (
                "run.test_ui",
                json!({"asset":SystemIdGenerator.generate::<db::AssetId>(),"expected_revision":5}),
            ),
            ("run.pause", json!({"run":owner.run})),
            ("run.resume", json!({"run":owner.run})),
            ("run.stop", json!({"run":owner.run})),
            (
                "run.ui_value.revoke",
                json!({"run":owner.run,"expected_grant_generation":1}),
            ),
            (
                "run.diagnostics.revoke",
                json!({"run":owner.run,"expected_grant_generation":1}),
            ),
            (
                "run.scene_animator.revoke",
                json!({"run":owner.run,"expected_grant_generation":1,"access":"read"}),
            ),
            (
                "run.public_number.revoke",
                json!({"run":owner.run,"expected_grant_generation":1,"access":"write"}),
            ),
            ("run.observe", json!({"run":null})),
            ("run.ui.observe", json!({"owner":owner})),
            (
                "run.ui.perform",
                json!({"owner":owner,"expected_generation":"opaque-lease","target":target,"action":{"action":"set_value","value":{"kind":"number","value":1.25}}}),
            ),
            ("run.interfaces", json!({"instance":instance})),
        ];
        for (name, args) in examples {
            let request = super::super::runtime_protocol::tool_request(name, args).unwrap();
            let wire = serde_json::to_value(request).unwrap();
            assert_eq!(wire["method"], "runtime");
            let schema = inputs()
                .into_iter()
                .find(|(tool, ..)| *tool == name)
                .unwrap();
            assert_eq!(schema.2["additionalProperties"], false);
            assert_eq!(schema.2["type"], "object");
        }
        for name in [
            "run.start",
            "run.test_ui",
            "run.pause",
            "run.observe",
            "run.ui.observe",
            "run.ui.perform",
            "run.interfaces",
            "run.diagnostics.revoke",
            "run.ui_value.revoke",
            "run.scene_animator.revoke",
            "run.public_number.revoke",
        ] {
            assert!(super::super::runtime_protocol::tool_request(name, json!({})).is_err());
        }
        for args in [
            json!({"run":owner.run,"expected_grant_generation":1,"access":"seek"}),
            json!({"run":owner.run,"expected_grant_generation":0,"access":"read"}),
            json!({"run":owner.run,"expected_grant_generation":1,"access":"read","target":"untrusted"}),
        ] {
            assert!(
                super::super::runtime_protocol::tool_request("run.public_number.revoke", args)
                    .is_err()
            );
        }
        assert!(super::super::runtime_protocol::tool_request("run.host_rpc", json!({})).is_err());
        assert!(
            super::super::runtime_protocol::tool_request(
                "run.observe",
                json!({"run":null,"intent":"stop"})
            )
            .is_err()
        );
    }
    #[test]
    fn stdio_tools_list_publishes_runtime_shapes_and_correct_write_hints() {
        let tools = super::super::mcp::tools();
        for (name, _, schema, readonly) in inputs() {
            let entry = tools
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == name)
                .unwrap();
            assert_eq!(entry["inputSchema"], schema);
            assert_eq!(entry["annotations"]["readOnlyHint"], readonly);
            assert_eq!(entry["annotations"]["idempotentHint"], readonly);
        }
        assert!(
            owner()["properties"]["run"]["pattern"]
                .as_str()
                .unwrap()
                .starts_with("^bprun:")
        );
        assert_eq!(bundle()["region"], region());
        assert!(region()["properties"]["name"].get("enum").is_none());
        assert_eq!(region()["properties"]["generation"]["minimum"], 0);
        assert!(
            target()["properties"]["object"]["pattern"]
                .as_str()
                .unwrap()
                .starts_with("^bpruntimeobject:")
        );
    }
}
