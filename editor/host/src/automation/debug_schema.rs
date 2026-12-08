//! All debugger tools require the distinct private-debug write capability, including reads.
use super::schema::{object, typed_id};
use serde_json::{Value, json};
fn count(max: usize) -> Value {
    json!({"type":"integer","minimum":1,"maximum":max})
}
fn nullable(value: Value) -> Value {
    json!({"oneOf":[value,{"type":"null"}]})
}
pub fn task() -> Value {
    object(
        json!({"instance":super::runtime_schema::instance(),"task":typed_id::<blueprint::TaskId>(),"generation":count(u64::MAX as usize)}),
        &["instance", "task", "generation"],
    )
}
pub fn lease() -> Value {
    object(
        json!({"task":task(),"invocation":typed_id::<blueprint::InvocationId>(),"pause_generation":count(u64::MAX as usize),"query_epoch":{"type":"integer","minimum":0},"host_generation":{"type":"integer","minimum":0},"core_pause_generation":nullable(count(u64::MAX as usize))}),
        &[
            "task",
            "invocation",
            "pause_generation",
            "query_epoch",
            "host_generation",
            "core_pause_generation",
        ],
    )
}
pub fn source() -> Value {
    object(
        json!({"project":typed_id::<db::ProjectId>(),"asset":typed_id::<db::AssetId>(),"definition":typed_id::<blueprint_editor::DefinitionId>(),"graph":typed_id::<blueprint_editor::GraphId>(),"node":nullable(typed_id::<blueprint_editor::BlueprintNodeId>()),"pin":nullable(typed_id::<blueprint_editor::BlueprintPinId>()),"port":nullable(typed_id::<blueprint_editor::PortId>())}),
        &[
            "project",
            "asset",
            "definition",
            "graph",
            "node",
            "pin",
            "port",
        ],
    )
}
pub fn inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    let mut tools = vec![
        (
            "run.debug.targets",
            "Private debugger task directory for this exact run; requires explicit Host write/debug grant and reauthorization of the full frozen source closure. Returns real tasks, code source separately from endpoint, selected exact lease and state. No private payload enters run.observe.",
            object(
                json!({"run":typed_id::<blueprint::RunId>(),"limit":count(1024)}),
                &["run", "limit"],
            ),
            false,
        ),
        (
            "run.debug.pause",
            "Acquire StopWorld for the exact observed Task. Cannot reorder its Owner FIFO or steal another active synchronous segment. Captures a real boundary/waiting cursor; clocks, input and other owners remain frozen.",
            object(json!({"task":task()}), &["task"]),
            false,
        ),
        (
            "run.debug.frames",
            "Read real paused frames plus calls (selected callee to caller ancestry) and wait at this exact lease. Function is synchronous; Task is an independent asynchronous origin. Each call keeps full scopes, effect/ticket and exact frozen code/endpoint sources. A waiting lease returns frames_available:false and empty frames, never fabricated frames or evaluation. Text/opaque/compound contents are redacted recursively; requires private-debug write grant and full frozen-closure authorization.",
            object(
                json!({"lease":lease(),"frames":count(64),"values":count(4096),"bytes":count(1024*1024)}),
                &["lease", "frames", "values", "bytes"],
            ),
            false,
        ),
        (
            "run.debug.variables",
            "Private paused instance variables only for the exact selected lease. Explicit bounded page; readonly and no public-observe exposure. Text and compound contents redacted, no private live object capability returned.",
            object(
                json!({"lease":lease(),"offset":{"type":"integer","minimum":0},"limit":count(256),"bytes":count(1024*1024)}),
                &["lease", "offset", "limit", "bytes"],
            ),
            false,
        ),
        (
            "run.debug.breakpoints",
            "Replace this instance's breakpoint policy using exact frozen code locations from targets/frames and formal author query; stop_on_entry optional behavior is explicitly supplied. Library code and host endpoint are distinct. Rejects pending installation and incompatible locations; does not edit author history.",
            object(
                json!({"instance":super::runtime_schema::instance(),"sources":{"type":"array","items":source(),"maxItems":1024},"stop_on_entry":{"type":"boolean"}}),
                &["instance", "sources", "stop_on_entry"],
            ),
            false,
        ),
    ];
    for (name, description) in [
        (
            "run.debug.continue",
            "Continue this exact paused VM then restore ordinary Run scheduling. Reject pending installation; no implicit resume-to-step-to-pause.",
        ),
        (
            "run.debug.step_into",
            "Step the exact real VM into the next boundary; CPU Yield continues through the shared driver. Run stays Paused; async Waiting preserves the original timer/event/ticket. Query targets for refreshed lease before reading/next action.",
        ),
        (
            "run.debug.step_over",
            "Step over the selected VM call boundary using real frames. Run stays Paused and other owners do not execute. Installation readiness is handled by the shared driver; never retry an unknown operation.",
        ),
        (
            "run.debug.step_out",
            "Step out of the current actual frame, preserving synchronous ownership and all budgets. Run stays Paused. Query targets for current state/lease.",
        ),
        (
            "run.debug.cancel",
            "Cancel only this exact selected invocation through the Runtime cancellation Host; cancels its waits/causal children. Pending installation must first finish/reject; operation.ack never cancels execution.",
        ),
    ] {
        tools.push((
            name,
            description,
            object(json!({"lease":lease()}), &["lease"]),
            false,
        ));
    }
    tools
}
