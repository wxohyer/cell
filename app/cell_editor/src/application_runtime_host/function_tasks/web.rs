use super::*;
use cell_blueprint_function_wasm::{ValidatedModule, web::WebValidatedModule};
use js_sys::{Function, Uint8Array};
use wasm_bindgen::{JsCast, prelude::*};

#[wasm_bindgen(module = "/web/function-tasks.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = createFunctionTasks)]
    fn create(factory: &Function) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = submitFunctionTask)]
    fn submit(
        host: &JsValue,
        bytes: &Uint8Array,
        digest: &str,
        function: &str,
        request: &Uint8Array,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = takeFunctionTask)]
    fn take(task: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = cancelFunctionTask)]
    fn cancel(task: &JsValue);
    #[wasm_bindgen(js_name = closeFunctionTasks)]
    fn close(host: &JsValue);
}
type Factory = Closure<dyn FnMut(Uint8Array, String) -> Result<JsValue, JsValue>>;
pub(super) struct Backend {
    host: JsValue,
    _factory: Factory,
}
impl Backend {
    pub(super) fn new() -> Result<Self, LibraryCallError> {
        let factory: Factory = Closure::new(|bytes: Uint8Array, digest: String| {
            WebValidatedModule::new(&bytes.to_vec(), &digest).map(JsValue::from)
        });
        let host = create(factory.as_ref().unchecked_ref()).map_err(js_error)?;
        Ok(Self {
            host,
            _factory: factory,
        })
    }
    pub(super) fn submit(
        &mut self,
        module: Arc<ValidatedModule>,
        _entry: u32,
        function: &str,
        request: Vec<u8>,
    ) -> Result<Task, LibraryCallError> {
        let task = submit(
            &self.host,
            &Uint8Array::from(module.bytes().as_ref()),
            module.digest(),
            function,
            &Uint8Array::from(request.as_slice()),
        )
        .map_err(js_error)?;
        Ok(Task {
            value: task,
            taken: false,
        })
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        close(&self.host);
    }
}
pub(super) struct Task {
    value: JsValue,
    taken: bool,
}
impl Task {
    pub(super) fn cancel(&self) {
        cancel(&self.value);
    }
    pub(super) fn poll(&mut self) -> Option<Result<Output, LibraryCallError>> {
        if self.taken {
            return None;
        }
        let value = match take(&self.value) {
            Ok(value) => value,
            Err(error) => {
                self.taken = true;
                return Some(Err(js_error(error)));
            }
        };
        if value.is_undefined() {
            return None;
        }
        self.taken = true;
        Some((|| {
            let text = value.as_string().ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "protocol",
                    "non-text task receipt",
                )
            })?;
            // The bridge stringifies a compact JSON string: quote/backslash escaping
            // can at most double its already escaped UTF-8 Wire bytes.
            if text.len() > 2 * 65536 + 8192 {
                return Err(failure(
                    LibraryCallErrorKind::Budget,
                    "staging",
                    "task receipt exceeds reserved budget",
                ));
            }
            let receipt: Receipt = serde_json::from_str(&text).map_err(|error| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "protocol",
                    error.to_string(),
                )
            })?;
            if let Some(error) = receipt.error {
                return Err(error.into_library());
            }
            let status = receipt.status.ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "protocol",
                    "missing task status",
                )
            })?;
            let wire = receipt.wire.ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "protocol",
                    "missing task Wire",
                )
            })?;
            if wire.len() > 65536 {
                return Err(failure(
                    LibraryCallErrorKind::Budget,
                    "staging",
                    "task Wire exceeds budget",
                ));
            }
            Ok(Output { status, wire })
        })())
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        self.cancel();
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    status: Option<i32>,
    wire: Option<String>,
    error: Option<ErrorReceipt>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ErrorReceipt {
    kind: String,
    code: String,
    message: String,
    field: Option<String>,
}
impl ErrorReceipt {
    fn into_library(self) -> LibraryCallError {
        let kind = match self.kind.as_str() {
            "cancelled" => LibraryCallErrorKind::Cancelled,
            "timeout" => LibraryCallErrorKind::Timeout,
            "trap" => LibraryCallErrorKind::Trap,
            "budget" | "queue_full" => LibraryCallErrorKind::Budget,
            "unavailable" => LibraryCallErrorKind::Unavailable,
            "input" => LibraryCallErrorKind::Input,
            _ => LibraryCallErrorKind::Protocol,
        };
        let mut error = LibraryCallError::new(kind, &self.code, self.message);
        error.field = self.field;
        error
    }
}
pub(super) struct Output {
    status: i32,
    wire: String,
}
impl Output {
    pub(super) fn values(
        &self,
        binding: &CompiledLibraryCall,
    ) -> Result<OwnedOutputs, LibraryCallError> {
        wire::decode_response(
            binding.spec(),
            self.status,
            self.wire.as_bytes(),
            wire::WireLimits::default(),
        )
        .map_err(crate::builtin_function_libraries::sdk_error)
    }
}
fn js_error(value: JsValue) -> LibraryCallError {
    // JS exception text cannot select a structured host error kind.
    failure(
        LibraryCallErrorKind::Protocol,
        "bridge",
        value
            .as_string()
            .unwrap_or_else(|| "browser function host bridge failed".into()),
    )
}
