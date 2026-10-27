//! Opt-in diagnostic Browser transport into the REAL CellEditor lifecycle.
//! Requires read-scale-benchmark AND ?cell_lifecycle=1. This is not Web MCP or
//! the Native Unix Automation engine. No adapter/seed/Principal/writer lives here.
use super::CellEditor;
use crate::automation::{BridgeError, Request};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use wasm_bindgen::{JsCast, closure::Closure, prelude::wasm_bindgen};

const INPUT_BYTES: usize = 16 * 1024;
const RESULT_BYTES: usize = 64 * 1024;

#[wasm_bindgen(inline_js = r#"
let lifecycleBridge = null;
export function cellLifecycleInstall(wake) {
    if (lifecycleBridge) throw new Error('diagnostic lifecycle bridge already installed');
    const queue = [], entries = new Map(), queries = new Set();
    let next = 1, state = null, closed = false;
    const api = Object.freeze({
        transport: 'diagnostic_browser_app_lifecycle',
        // Caller supplies bounded JSON text, not executable objects or raw seeds.
        submit(input) {
            if (closed) throw new Error('bridge closed; inspect original receipt, never replay');
            if (typeof input !== 'string' || input.length > 16384) throw new Error('input text budget');
            if (entries.size >= 64 || queue.length >= 4) throw new Error('receipt/queue budget');
            const ticket = next++;
            entries.set(ticket, {input, first: null, refresh_error: null, reply: JSON.stringify({status:'queued', ticket})});
            queue.push(ticket);
            wake(); // Real HostWaker, never synthesized input or direct UI mutation.
            return ticket;
        },
        receipt(ticket) {
            const entry = entries.get(ticket);
            if (!entry) throw new Error('unknown ticket; never replay creation');
            // Refresh ONLY this original receipt at the next normal App frame.
            // This is a read query, never another intent/Create/Command.
            if (!closed) { queries.add(ticket); wake(); }
            return entry.reply;
        },
        refreshError(ticket) {
            const entry = entries.get(ticket);
            if (!entry) throw new Error('unknown ticket');
            return entry.refresh_error;
        },
        submission(ticket) {
            const entry = entries.get(ticket);
            if (!entry) throw new Error('unknown ticket');
            return entry.first;
        },
        original(ticket) {
            const entry = entries.get(ticket);
            if (!entry) throw new Error('unknown ticket');
            return entry.input;
        },
        state() {
            if (state === null) throw new Error('App frame not observed yet');
            return state;
        }
    });
    lifecycleBridge = {
        api, queue, entries, queries,
        publishState(text) { state = text; },
        stop() { closed = true; wake = null; }
    };
    globalThis.cellProjectLifecycle = api;
}
export function cellLifecycleUninstall() {
    if (!lifecycleBridge) return;
    lifecycleBridge.stop();
    if (globalThis.cellProjectLifecycle === lifecycleBridge.api) delete globalThis.cellProjectLifecycle;
    lifecycleBridge = null;
}
export function cellLifecycleTake() { return lifecycleBridge?.queue.shift() ?? 0; }
export function cellLifecycleInput(ticket) { return lifecycleBridge.entries.get(ticket).input; }
export function cellLifecycleQueued() { return (lifecycleBridge?.queue.length ?? 0) > 0 || (lifecycleBridge?.queries.size ?? 0) > 0; }
export function cellLifecycleQuery() {
    const ticket = lifecycleBridge?.queries.values().next().value ?? 0;
    if (ticket) lifecycleBridge.queries.delete(ticket);
    return ticket;
}
export function cellLifecycleReply(ticket, text) {
    const entry = lifecycleBridge.entries.get(ticket);
    if (entry.first === null) entry.first = text;
    entry.reply = text;
    entry.refresh_error = null;
}
export function cellLifecycleRefreshError(ticket, text) {
    lifecycleBridge.entries.get(ticket).refresh_error = text;
}
export function cellLifecycleState(text) { lifecycleBridge.publishState(text); }
"#)]
extern "C" {
    #[wasm_bindgen(js_name = cellLifecycleInstall)]
    fn install(wake: &js_sys::Function);
    #[wasm_bindgen(js_name = cellLifecycleUninstall)]
    fn uninstall();
    #[wasm_bindgen(js_name = cellLifecycleTake)]
    fn take() -> u32;
    #[wasm_bindgen(js_name = cellLifecycleInput)]
    fn input(ticket: u32) -> String;
    #[wasm_bindgen(js_name = cellLifecycleQueued)]
    fn queued() -> bool;
    #[wasm_bindgen(js_name = cellLifecycleQuery)]
    fn query() -> u32;
    #[wasm_bindgen(js_name = cellLifecycleReply)]
    fn reply(ticket: u32, text: &str);
    #[wasm_bindgen(js_name = cellLifecycleRefreshError)]
    fn refresh_error(ticket: u32, text: &str);
    #[wasm_bindgen(js_name = cellLifecycleState)]
    fn publish_state(text: &str);
}

/// Submission failures are original admission facts. Query failures are only
/// ObservationError and must never enter the operation-fact cache.
enum BrowserLifecycleDelivery {
    Submission(Result<Value, BridgeError>),
    Observation(Result<Value, BridgeError>),
}
impl BrowserLifecycleDelivery {
    fn into_fact(self) -> Result<Value, BridgeError> {
        match self {
            Self::Submission(Ok(value)) | Self::Observation(Ok(value)) => Ok(value),
            Self::Submission(Err(error)) => Ok(
                crate::automation::lifecycle_protocol::HostLifecycleOutcome::AdmissionRejected {
                    error,
                }
                .value(),
            ),
            Self::Observation(Err(error)) => Err(error),
        }
    }
}
fn browser_reply_value(ticket: u32, result: Result<Value, BridgeError>) -> Value {
    match result {
        Ok(result) => {
            let status = if result["project_pending"] == true {
                "pending"
            } else if result["schema_id"] == "cell.command_result" {
                result["command"]["status"].as_str().unwrap_or("unknown")
            } else {
                result["status"].as_str().unwrap_or("unknown")
            };
            json!({"ticket":ticket,"status":status,"result":result})
        }
        Err(error) => {
            json!({"ticket":ticket,"status":if error.code=="unknown" {"unknown"} else {"failed"},"error":error,"retry_safe":false})
        }
    }
}

#[derive(Default)]
pub(super) struct BrowserLifecycleBridge {
    enabled: bool,
    wake: Option<Closure<dyn FnMut()>>,
    // Browser ticket is transport correlation only. The value is the ORIGINAL
    // App sequence; Core remains the creator and writer and allocates its CID.
    pending: BTreeMap<u32, u64>,
    // Retained at most64 tickets, matching JS retention; receipt refresh can
    // consume late metadata but never recreate the original request.
    sequences: BTreeMap<u32, u64>,
    receipts: BTreeMap<u32, Result<Value, BridgeError>>,
    // Only transport ticket classification; the original bounded JSON stays in
    // the existing JS entry. No Query, Principal, Session or result authority.
    result_queries: BTreeSet<u32>,
}
impl BrowserLifecycleBridge {
    pub(super) fn from_environment() -> Self {
        let enabled = web_sys::window()
            .and_then(|window| window.location().search().ok())
            .and_then(|search| web_sys::UrlSearchParams::new_with_str(&search).ok())
            .and_then(|params| params.get("cell_lifecycle"))
            .is_some_and(|value| value == "1");
        let mut bridge = Self::default();
        bridge.enabled = enabled;
        bridge
    }
    pub(super) fn set_waker(&mut self, wake: eui_winit::HostWaker) {
        if !self.enabled || self.wake.is_some() {
            return;
        }
        let callback = Closure::wrap(Box::new(move || wake()) as Box<dyn FnMut()>);
        install(callback.as_ref().unchecked_ref());
        self.wake = Some(callback);
    }
    pub(super) fn needs_frame(&self) -> bool {
        self.wake.is_some() && (!self.pending.is_empty() || queued())
    }
    fn publish(&mut self, ticket: u32, delivery: BrowserLifecycleDelivery) {
        let fact = match delivery.into_fact() {
            Ok(fact) => fact,
            Err(error) => {
                // Observing a receipt failed. Preserve the original operation
                // facts and expose a separate, bounded observation diagnostic.
                let prefix: String = error.message.chars().take(1025).collect();
                let truncated = prefix.chars().count() > 1024;
                let message: String = prefix.chars().take(1024).collect();
                let note = json!({"kind":"observation_error","phase":"receipt_lookup",
                    "code":error.code.chars().take(128).collect::<String>(),
                    "message":message,"message_truncated":truncated,"retained_original":true});
                let text = serde_json::to_string(&note).expect("observation diagnostic is JSON");
                refresh_error(ticket, &text);
                return;
            }
        };
        let result = super::automation_lifecycle::retain_lifecycle_result(
            self.receipts.get(&ticket),
            Ok(fact),
        );
        let value = browser_reply_value(ticket, result.clone());
        let text = serde_json::to_string(&value).expect("lifecycle reply is JSON");
        if text.len() > RESULT_BYTES {
            if self.receipts.contains_key(&ticket) {
                // A failed refresh cannot overwrite an already delivered
                // original pending/unknown/settled fact with a generic error.
                refresh_error(
                    ticket,
                    r#"{"kind":"observation_error","phase":"receipt_delivery","code":"response_budget_exceeded","retained_original":true}"#,
                );
                return;
            }
            reply(
                ticket,
                r#"{"status":"unknown","retry_safe":false,"error":"lifecycle response budget; inspect original target, never replay"}"#,
            );
        } else {
            self.receipts.insert(ticket, result);
            reply(ticket, &text);
        }
    }
    fn publish_result_query(&self, ticket: u32, app: &CellEditor) {
        let result = (|| {
            let text = input(ticket);
            if text.len() > INPUT_BYTES {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "result query JSON byte budget",
                ));
            }
            let mut args =
                crate::automation::editor_ui_protocol::transport_json_value(text.as_bytes())?;
            let object = args.as_object_mut().ok_or_else(|| {
                BridgeError::new("invalid_request", "result query must be an object")
            })?;
            if object.remove("operation") != Some(json!("session.result"))
                || object.len() != 1
                || !object.contains_key("query")
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "session.result accepts only its original query",
                ));
            }
            object.insert("method".into(), json!("session_result"));
            let Request::SessionResult { query } = serde_json::from_value(args).map_err(|_| {
                BridgeError::new("invalid_request", "invalid original result query")
            })?
            else {
                return Err(BridgeError::new(
                    "invalid_request",
                    "expected session_result query",
                ));
            };
            let session = app.project_controller.automation_session().ok_or_else(|| {
                BridgeError::new("not_found", "App has no bound original Session")
            })?;
            let state = session
                .query_command_result(&query, &cell_storage::OperationContext::default())
                .map_err(BridgeError::from)?;
            crate::automation::protocol::queried_command_result_wire(&query, state)
        })();
        // This is a new authorized observation of an original CID, never a
        // creation outcome. Denial/expiry replaces the displayed read; it must
        // not preserve an earlier full body via creation's retention merger.
        let value = browser_reply_value(ticket, result);
        let text = crate::automation::protocol::encode_bounded(&value, RESULT_BYTES)
            .map(|bytes| String::from_utf8(bytes).expect("JSON is UTF-8"))
            .unwrap_or_else(|_| json!({"ticket":ticket,"status":"failed","retry_safe":false,"error":{"code":"budget_exceeded","message":"result query response budget; retain original CID, do not replay"}}).to_string());
        reply(ticket, &text);
    }

    fn advance(&mut self, app: &mut CellEditor) {
        if self.wake.is_none() {
            return;
        }
        publish_state(
            &json!({
                "transport":"diagnostic_browser_app_lifecycle",
                "feature":"read-scale-benchmark", "activation":"cell_lifecycle=1",
                "session_generation":app.project_controller.application_session_generation(),
            "provider_ready":app.project_controller.project_service_ready(),
            "busy":app.project_controller.has_pending_operation(),
                "project":app.project_controller.current_project_id(),
                "operation":"project.create_with_profile",
                "operations":["project.create_with_profile","project.recover_creation","session.result"],
                "profile":crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE,
            })
            .to_string(),
        );
        // Consume every original pending completion before accepting another
        // intent. Querying a receipt never redispatches a Command or Create.
        for (ticket, sequence) in std::mem::take(&mut self.pending) {
            let result = app.automation_project_poll(sequence);
            if result
                .as_ref()
                .is_ok_and(|result| result["project_pending"] == true)
            {
                self.pending.insert(ticket, sequence);
            }
            self.publish(ticket, BrowserLifecycleDelivery::Observation(result));
        }
        let queried = query();
        if let Some(sequence) = self.sequences.get(&queried).copied() {
            self.publish(
                queried,
                BrowserLifecycleDelivery::Observation(app.automation_project_poll(sequence)),
            );
        }
        if self.result_queries.contains(&queried) {
            self.publish_result_query(queried, app);
        }
        let ticket = take();
        if ticket == 0 {
            return;
        }
        let text = input(ticket);
        if serde_json::from_str::<Value>(&text)
            .ok()
            .is_some_and(|args| args["operation"] == "session.result")
        {
            self.result_queries.insert(ticket);
            self.publish_result_query(ticket, app);
            return;
        }
        let result = (|| {
            if text.len() > INPUT_BYTES {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "lifecycle JSON byte budget",
                ));
            }
            let mut args: Value = serde_json::from_str(&text)
                .map_err(|_| BridgeError::new("invalid_request", "invalid lifecycle JSON"))?;
            let operation = args
                .as_object_mut()
                .and_then(|object| object.remove("operation"))
                .unwrap_or_else(|| json!("project.create_with_profile"));
            let operation = operation
                .as_str()
                .filter(|operation| {
                    matches!(
                        *operation,
                        "project.create_with_profile" | "project.recover_creation"
                    )
                })
                .ok_or_else(|| {
                    BridgeError::new("invalid_request", "unsupported browser lifecycle operation")
                })?;
            let Request::Project { intent } =
                crate::automation::lifecycle_protocol::tool_request(operation, args)?
            else {
                unreachable!("typed lifecycle parser");
            };
            // Same actual App gates/controller task/result consumer used by
            // Native. The Browser cannot select a Principal or implementation.
            app.automation_project_intent(operation.into(), intent)
        })();
        if let Ok(result) = &result
            && result["project_pending"] == true
            && let Some(sequence) = result["sequence"].as_u64()
        {
            self.pending.insert(ticket, sequence);
            self.sequences.insert(ticket, sequence);
        }
        self.publish(ticket, BrowserLifecycleDelivery::Submission(result));
    }
}
impl Drop for BrowserLifecycleBridge {
    fn drop(&mut self) {
        if self.wake.is_some() {
            uninstall();
        }
    }
}
impl CellEditor {
    pub(super) fn pump_browser_lifecycle(&mut self) {
        let mut bridge = std::mem::take(&mut self.browser_lifecycle);
        bridge.advance(self);
        self.browser_lifecycle = bridge;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[wasm_bindgen_test::wasm_bindgen_test]
    fn diagnostic_browser_keeps_four_machine_outcomes_and_unknown_errors() {
        for status in ["created", "created_needs_open", "rejected", "unknown"] {
            let result = json!({"status":status,"sequence":9,"command_id":"original-correlation","record":{"name":"exact target"}});
            let value = browser_reply_value(3, Ok(result.clone()));
            assert_eq!(value["status"], status);
            assert_eq!(value["result"], result);
            assert_eq!(browser_reply_value(3, Ok(result)), value);
        }
        assert_eq!(
            browser_reply_value(
                4,
                Err(BridgeError::new("unknown", "lost original completion"))
            )["status"],
            "unknown"
        );
        assert_eq!(
            browser_reply_value(4, Err(BridgeError::new("invalid_request", "pre-dispatch")))["status"],
            "failed"
        );
        assert_eq!(
            browser_reply_value(4, Ok(json!({"project_pending":true,"sequence":9})))["status"],
            "pending"
        );
    }
    #[wasm_bindgen_test::wasm_bindgen_test]
    fn submission_admission_and_observation_errors_have_distinct_delivery_phases() {
        for code in ["budget_exceeded", "instance_changed", "invalid_request"] {
            let rejection = BrowserLifecycleDelivery::Submission(Err(BridgeError::new(
                code,
                "initial submission rejected",
            )))
            .into_fact()
            .unwrap();
            assert_eq!(rejection["status"], "admission_rejected");
            assert_eq!(rejection["host_outcome"]["app_accepted"], false);
            assert_eq!(rejection["host_outcome"]["core_create_dispatched"], false);
            assert!(rejection.get("sequence").is_none());
            assert!(rejection.get("core_outcome").is_none());
            assert_eq!(
                browser_reply_value(3, Ok(rejection))["status"],
                "admission_rejected"
            );
            let lookup =
                BrowserLifecycleDelivery::Observation(Err(BridgeError::new(code, "lookup only")))
                    .into_fact()
                    .unwrap_err();
            assert_eq!(lookup.code, code);
        }
    }
}
