//! One host-free call per browser Worker. Player owns grants and publication.
use super::ValidatedNodeV2Module;
use cell_blueprint_function::{
    node_v2::{
        FrameLimits, FrameValue, NodeCallOutcome, NodeContractV2, decode_response_frame,
        encode_request_frame,
    },
    object::ObjectApi,
};
use js_sys::{Promise, Uint8Array};
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasmparser::{Parser, Payload};

#[wasm_bindgen(module = "/web/node-task.js")]
extern "C" {
    type Task;
    #[wasm_bindgen(catch, js_name = startNodeTask)]
    fn start_task(
        bytes: Uint8Array,
        entry: u32,
        request: Uint8Array,
        limit: usize,
    ) -> Result<Task, JsValue>;
    #[wasm_bindgen(method, getter)]
    fn result(this: &Task) -> Promise;
    #[wasm_bindgen(method)]
    fn close(this: &Task) -> bool;
}

// Browser engines have no StoreLimits callback. Reject imported operations and
// unbounded tables before instantiation. Static validation already bounds memory.
fn check_worker_limits(module: &ValidatedNodeV2Module) -> Result<(), String> {
    for payload in Parser::new(0).parse_all(module.bytes()) {
        match payload.map_err(|e| e.to_string())? {
            Payload::ImportSection(imports) if imports.count() != 0 => {
                return Err("node Worker forbids imports".into());
            }
            Payload::TableSection(tables) => {
                if tables.count() > 1 {
                    return Err("node Worker allows at most one table".into());
                }
                for table in tables {
                    if table
                        .map_err(|e| e.to_string())?
                        .ty
                        .maximum
                        .is_none_or(|max| max > 4096)
                    {
                        return Err("node Worker table must be bounded to 4096 entries".into());
                    }
                }
            }
            Payload::CodeSectionStart { .. } => break,
            _ => {}
        }
    }
    Ok(())
}

/// An isolated invocation. Dropping or cancelling the task retires its Worker.
/// Await the result once, then recheck the Run grant before publishing.
pub struct WebNodeTask {
    task: RefCell<Option<Task>>,
    entry: usize,
    node: NodeContractV2,
    object: Option<ObjectApi>,
    polled: Cell<bool>,
}

impl WebNodeTask {
    pub fn start(
        module: &ValidatedNodeV2Module,
        entry_index: u32,
        inputs: &[FrameValue],
    ) -> Result<Self, String> {
        let entry = entry_index as usize;
        let node = module
            .manifest()
            .nodes
            .get(entry)
            .ok_or("entry_index out of bounds")?;
        node.validate_inputs(inputs).map_err(|e| e.to_string())?;
        if let Some(api) = module.object_api() {
            api.check_request(entry, inputs)
                .map_err(|e| e.to_string())?;
        }
        check_worker_limits(module)?;
        let limits = FrameLimits::default();
        let request = encode_request_frame(inputs, limits).map_err(|e| e.to_string())?;
        let task = start_task(
            Uint8Array::from(module.bytes().as_ref()),
            entry_index,
            Uint8Array::from(request.as_slice()),
            limits.max_bytes,
        )
        .map_err(|e| String::from(js_sys::Error::from(e).message()))?;
        Ok(Self {
            task: RefCell::new(Some(task)),
            entry,
            node: node.clone(),
            object: module.object_api().cloned(),
            polled: Cell::new(false),
        })
    }

    pub fn cancel(&self) {
        if let Some(task) = self.task.take() {
            task.close();
        }
    }

    pub async fn result(&self) -> Result<NodeCallOutcome, String> {
        if self.polled.replace(true) {
            return Err("node Worker result already requested".into());
        }
        let promise = self
            .task
            .borrow()
            .as_ref()
            .ok_or("node Worker cancelled")?
            .result();
        let candidate = JsFuture::from(promise).await;
        // Cancellation can win even after a reply has reached the event queue.
        let task = self.task.take().ok_or("node Worker cancelled")?;
        let result = candidate
            .map_err(|_| "node Worker failed".to_owned())
            .and_then(|value| self.decode(value));
        // Check the supervisor clock again after semantic validation.
        if !task.close() {
            return Err("node Worker deadline exceeded".into());
        }
        result
    }

    fn decode(&self, value: JsValue) -> Result<NodeCallOutcome, String> {
        let bytes = value.dyn_into::<Uint8Array>().map_err(|e| {
            e.as_string()
                .unwrap_or_else(|| "invalid node Worker response".into())
        })?;
        let limits = FrameLimits::default();
        if bytes.length() as usize > limits.max_bytes {
            return Err("response frame exceeds limit".into());
        }
        let outcome = decode_response_frame(&bytes.to_vec(), limits).map_err(|e| e.to_string())?;
        self.node
            .validate_outcome(&outcome)
            .map_err(|e| e.to_string())?;
        if let (Some(api), NodeCallOutcome::Ok(values)) = (&self.object, &outcome) {
            api.check_success(self.entry, values)
                .map_err(|e| e.to_string())?;
        }
        Ok(outcome)
    }
}

impl Drop for WebNodeTask {
    fn drop(&mut self) {
        self.cancel();
    }
}
