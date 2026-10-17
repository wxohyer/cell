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
    #[wasm_bindgen(catch, js_name = submitHostFunctionTask)]
    fn submit_host(
        host: &JsValue,
        bytes: &Uint8Array,
        digest: &str,
        function: &str,
        request: &Uint8Array,
        token: &Uint8Array,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = takeFunctionHostRequest)]
    fn take_host_request(task: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = replyFunctionHostRequest)]
    fn reply_host_request(task: &JsValue, seq: u32, accepted: bool) -> Result<(), JsValue>;
    #[wasm_bindgen(catch,js_name=submitPublicNumberFunctionTask)]
    fn submit_number(
        host: &JsValue,
        bytes: &Uint8Array,
        digest: &str,
        function: &str,
        request: &Uint8Array,
        token: &Uint8Array,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch,js_name=takeFunctionNumberRequest)]
    fn take_number_request(task: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch,js_name=replyFunctionNumberRequest)]
    fn reply_number_request(
        task: &JsValue,
        seq: u32,
        status: u32,
        value: f64,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(catch,js_name=submitAnimatorFunctionTask)]
    fn submit_animator(
        host: &JsValue,
        bytes: &Uint8Array,
        digest: &str,
        function: &str,
        request: &Uint8Array,
        token: &Uint8Array,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch,js_name=takeFunctionAnimatorRequest)]
    fn take_animator_request(task: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch,js_name=replyFunctionAnimatorRequest)]
    fn reply_animator_request(
        task: &JsValue,
        seq: u32,
        status: u32,
        value: f64,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = takeFunctionTask)]
    fn take(task: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = cancelFunctionTask)]
    fn cancel(task: &JsValue);
    #[wasm_bindgen(js_name = setFunctionTaskWake)]
    fn set_task_wake(task: &JsValue, wake: &JsValue);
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
            #[cfg(test)]
            let started = js_sys::Date::now();
            let result = WebValidatedModule::new(&bytes.to_vec(), &digest).map(JsValue::from);
            #[cfg(test)]
            wasm_bindgen_test::console_log!(
                "App linked validator ms={}",
                js_sys::Date::now() - started
            );
            result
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
        let host_profile =
            module.section().profile == cell_blueprint_function::HOST_TASK_WASM_PROFILE;
        let number_profile =
            module.section().profile == cell_blueprint_function::PUBLIC_NUMBER_TASK_WASM_PROFILE;
        let animator_profile =
            module.section().profile == cell_blueprint_function::ANIMATOR_TASK_WASM_PROFILE;
        let task = if animator_profile {
            let mut token = [0; 32];
            token[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            token[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            submit_animator(
                &self.host,
                &Uint8Array::from(module.bytes().as_ref()),
                module.digest(),
                function,
                &Uint8Array::from(request.as_slice()),
                &Uint8Array::from(token.as_slice()),
            )
        } else if number_profile {
            let mut token = [0; 32];
            token[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            token[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            submit_number(
                &self.host,
                &Uint8Array::from(module.bytes().as_ref()),
                module.digest(),
                function,
                &Uint8Array::from(request.as_slice()),
                &Uint8Array::from(token.as_slice()),
            )
        } else if host_profile {
            let mut token = [0; 32];
            token[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            token[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
            submit_host(
                &self.host,
                &Uint8Array::from(module.bytes().as_ref()),
                module.digest(),
                function,
                &Uint8Array::from(request.as_slice()),
                &Uint8Array::from(token.as_slice()),
            )
        } else {
            submit(
                &self.host,
                &Uint8Array::from(module.bytes().as_ref()),
                module.digest(),
                function,
                &Uint8Array::from(request.as_slice()),
            )
        }
        .map_err(js_error)?;
        Ok(Task {
            wake: None,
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
    wake: Option<Closure<dyn FnMut()>>,
    value: JsValue,
    taken: bool,
}
impl Task {
    #[cfg(test)]
    pub(super) fn is_finished(&self) -> bool {
        js_sys::Reflect::get(&self.value, &"terminal".into())
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }
    pub(super) fn set_completion_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
        let callback = wake.map(|wake| Closure::wrap(Box::new(move || wake()) as Box<dyn FnMut()>));
        set_task_wake(
            &self.value,
            callback
                .as_ref()
                .map_or(&JsValue::NULL, |wake| wake.as_ref()),
        );
        self.wake = callback;
    }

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
        set_task_wake(&self.value, &JsValue::NULL);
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
            "permission" => LibraryCallErrorKind::Permission,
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
        let decode = if matches!(&binding.reference().implementation,ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::ANIMATOR_TASK_WASM_PROFILE)
        {
            cell_blueprint_function::animator_host::decode_response
        } else if matches!(&binding.reference().implementation,ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::PUBLIC_NUMBER_TASK_WASM_PROFILE)
        {
            cell_blueprint_function::public_number_host::decode_response
        } else if matches!(&binding.reference().implementation,ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::HOST_TASK_WASM_PROFILE)
        {
            cell_blueprint_function::host_task::decode_response
        } else {
            wire::decode_response
        };
        decode(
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

#[wasm_bindgen(module = "/web/function-tasks.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = submitBufferFunctionTask)]
    fn submit_buffer_js(
        host: &JsValue,
        bytes: &Uint8Array,
        digest: &str,
        function: &str,
        request: &Uint8Array,
        inputs: &js_sys::Array,
        output_capacity: usize,
        execution_release: &JsValue,
        output_release: &JsValue,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = discardBufferSubmission)]
    fn discard_buffer_submission(
        bytes: &Uint8Array,
        request: &Uint8Array,
        inputs: &js_sys::Array,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = takeBufferFunctionTask)]
    fn take_buffer_js(task: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = bufferFunctionResultMetadata)]
    fn buffer_metadata(value: &JsValue) -> Result<String, JsValue>;
    #[wasm_bindgen(catch, js_name = bufferFunctionResultView)]
    fn buffer_view(value: &JsValue, slot: u32) -> Result<Uint8Array, JsValue>;
    #[wasm_bindgen(catch, js_name = disposeBufferFunctionResult)]
    fn dispose_buffer(value: &JsValue) -> Result<(), JsValue>;
}
impl Backend {
    pub(super) fn submit_buffer(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        function: &str,
        host: cell_blueprint_function::buffer::HostCall,
        execution_lease: Box<dyn Send>,
        output_lease: Box<dyn Send>,
        output_capacity: usize,
    ) -> Result<BufferTask, LibraryCallError> {
        if module.section().profile != "cell.buffer.v1"
            || module.entry(function).is_none_or(|e| e.entry_key != entry)
            || module
                .section()
                .library
                .functions
                .iter()
                .find(|s| s.id == function)
                != Some(host.spec())
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "identity_mismatch",
                "buffer submission differs from frozen module/contract",
            ));
        }
        let inputs = js_sys::Array::new();
        for (slot, bytes) in host.inputs() {
            let record = js_sys::Object::new();
            js_sys::Reflect::set(&record, &"slot".into(), &JsValue::from_f64(*slot as f64))
                .map_err(js_error)?;
            let bytes = Uint8Array::from(bytes.as_slice());
            js_sys::Reflect::set(&record, &"bytes".into(), &bytes.buffer()).map_err(js_error)?;
            inputs.push(&record);
        }
        let request = Uint8Array::from(host.control());
        drop(host); // SDK backing precedes the runner's second transfer copy.
        let execution_release = Closure::once_into_js(move || drop(execution_lease));
        let output_release = Closure::once_into_js(move || drop(output_lease));
        let module_bytes = Uint8Array::from(module.bytes().as_ref());
        let result = submit_buffer_js(
            &self.host,
            &module_bytes,
            module.digest(),
            function,
            &request,
            &inputs,
            output_capacity,
            &execution_release,
            &output_release,
        );
        match result {
            Ok(value) => Ok(BufferTask {
                wake: None,
                value,
                taken: false,
                digest: module.digest().into(),
                function: function.into(),
            }),
            Err(error) => {
                // No JS task was admitted: detach source copies before refund.
                let _ = discard_buffer_submission(&module_bytes, &request, &inputs);
                // Reclaim the two once callbacks now.
                let _ = execution_release
                    .unchecked_ref::<Function>()
                    .call0(&JsValue::UNDEFINED);
                let _ = output_release
                    .unchecked_ref::<Function>()
                    .call0(&JsValue::UNDEFINED);
                Err(js_error(error))
            }
        }
    }
}
pub(super) struct BufferTask {
    wake: Option<Closure<dyn FnMut()>>,
    value: JsValue,
    taken: bool,
    digest: String,
    function: String,
}
impl BufferTask {
    pub(super) fn set_completion_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
        let callback = wake.map(|wake| Closure::wrap(Box::new(move || wake()) as Box<dyn FnMut()>));
        set_task_wake(
            &self.value,
            callback
                .as_ref()
                .map_or(&JsValue::NULL, |wake| wake.as_ref()),
        );
        self.wake = callback;
    }

    pub(super) fn cancel(&self) {
        cancel(&self.value);
    }
    pub(super) fn poll(&mut self) -> Option<Result<BufferOutput, LibraryCallError>> {
        if self.taken {
            return None;
        }
        let value = match take_buffer_js(&self.value) {
            Ok(v) => v,
            Err(e) => {
                self.taken = true;
                return Some(Err(js_error(e)));
            }
        };
        if value.is_undefined() {
            return None;
        }
        self.taken = true;
        Some(
            (|| {
                let text = buffer_metadata(&value).map_err(js_error)?;
                if text.len() > 2 * 65536 + 32768 {
                    return Err(failure(
                        LibraryCallErrorKind::Budget,
                        "staging",
                        "buffer receipt exceeds reserved metadata",
                    ));
                }
                let receipt: BufferReceipt = serde_json::from_str(&text).map_err(|e| {
                    failure(LibraryCallErrorKind::Protocol, "protocol", e.to_string())
                })?;
                if let Some(error) = receipt.error {
                    return Err(error.into_library());
                }
                let output = BufferOutput {
                    value: value.clone(),
                    receipt,
                    digest: self.digest.clone(),
                    function: self.function.clone(),
                    disposed: false,
                };
                if output.receipt.module_digest.as_deref() != Some(&self.digest)
                    || output.receipt.function_id.as_deref() != Some(&self.function)
                {
                    return Err(failure(
                        LibraryCallErrorKind::Protocol,
                        "identity_mismatch",
                        "buffer outcome differs from frozen dispatch",
                    ));
                }
                Ok(output)
            })()
            .map_err(|error| {
                let _ = dispose_buffer(&value);
                error
            }),
        )
    }
}
impl Drop for BufferTask {
    fn drop(&mut self) {
        set_task_wake(&self.value, &JsValue::NULL);
        self.cancel();
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BufferReceipt {
    status: Option<i32>,
    wire: Option<String>,
    module_digest: Option<String>,
    function_id: Option<String>,
    #[serde(default)]
    buffers: Vec<BufferExtent>,
    error: Option<ErrorReceipt>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BufferExtent {
    slot: u32,
    length: usize,
    capacity: usize,
}
pub(super) struct BufferOutput {
    value: JsValue,
    receipt: BufferReceipt,
    digest: String,
    function: String,
    disposed: bool,
}
impl BufferOutput {
    fn release(&mut self) -> Result<(), LibraryCallError> {
        if !self.disposed {
            // Release owned Rust control copies before the JS output callback
            // returns the terminal metadata/body reservation.
            self.receipt.wire = None;
            self.receipt.buffers = Vec::new();
            dispose_buffer(&self.value).map_err(js_error)?;
            self.disposed = true;
        }
        Ok(())
    }
    pub(super) fn stage(
        &mut self,
        binding: &CompiledLibraryCall,
        session: &mut RunSession,
        permit: &mut cell_runtime::LibraryTaskBytesPermit,
    ) -> Result<NamedValues, LibraryCallError> {
        let result = (|| {
            if let ImplementationRef::Wasm { module_digest, .. } =
                &binding.reference().implementation
            {
                if module_digest != &self.digest || binding.spec().id != self.function {
                    return Err(failure(
                        LibraryCallErrorKind::Protocol,
                        "identity_mismatch",
                        "buffer output belongs to another binding",
                    ));
                }
            } else {
                return Err(LibraryCallError::unavailable());
            }
            let mut extents = BTreeMap::new();
            let mut total_capacity = 0usize;
            for extent in &self.receipt.buffers {
                total_capacity = total_capacity.checked_add(extent.capacity).ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Budget,
                        "staging",
                        "buffer capacity overflow",
                    )
                })?;
                if extent.length > extent.capacity
                    || extent.capacity > 8388608
                    || total_capacity > 16777216
                    || extents.insert(extent.slot, extent.length).is_some()
                {
                    return Err(failure(
                        LibraryCallErrorKind::Protocol,
                        "protocol",
                        "invalid whole output transport extent table",
                    ));
                }
            }
            let control = self.receipt.wire.as_deref().ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "protocol",
                    "missing buffer control",
                )
            })?;
            let status = self.receipt.status.ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "protocol",
                    "missing buffer status",
                )
            })?;
            let complete = cell_blueprint_function::buffer::validate_completed_lengths(
                binding.spec(),
                status,
                control.as_bytes(),
                &extents,
                cell_blueprint_function::buffer::BufferLimits::default(),
            )
            .map_err(crate::builtin_function_libraries::sdk_error)?;
            let mut named = NamedValues::new();
            for (port, field) in binding.outputs() {
                if let Some(scalar) = complete.scalars.get(&field.key) {
                    named.insert(*port, value_from_scalar(scalar.clone()));
                    continue;
                }
                let (slot, length) = complete.buffers.get(&field.key).ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Output,
                        "output",
                        "missing frozen output port",
                    )
                })?;
                let copy = session
                    .reserve_bytes_copy(permit.scope().owner, *length)
                    .map_err(runtime_buffer_error)?;
                let view = buffer_view(&self.value, *slot).map_err(js_error)?;
                if view.length() as usize != *length {
                    return Err(failure(
                        LibraryCallErrorKind::Protocol,
                        "protocol",
                        "output extent changed before stage",
                    ));
                }
                let bytes = view.to_vec();
                session
                    .reserve_library_task_output(permit, *port, bytes.len())
                    .map_err(runtime_buffer_error)?;
                permit
                    .write_output(*port, &bytes)
                    .map_err(runtime_buffer_error)?;
                permit.seal_output(*port).map_err(runtime_buffer_error)?;
                drop(bytes);
                drop(copy);
            }
            Ok(named)
        })();
        // Core seals the complete scalar/Bytes candidate before dropping this
        // transport. Keep body and terminal metadata credits until that point.
        result
    }
}
impl Drop for BufferOutput {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
fn runtime_buffer_error(error: cell_runtime::RuntimeError) -> LibraryCallError {
    let kind = if error.kind == RuntimeErrorKind::Budget {
        LibraryCallErrorKind::Budget
    } else {
        LibraryCallErrorKind::Protocol
    };
    failure(kind, "buffer_stage", error.to_string())
}

#[cfg(test)]
#[path = "web_task_tests.rs"]
mod web_task_tests;

#[wasm_bindgen(module = "/web/function-tasks.js")]
extern "C" {
    #[wasm_bindgen(catch,js_name=submitTypedFunctionTask)]
    fn submit_typed_js(
        host: &JsValue,
        bytes: &Uint8Array,
        digest: &str,
        function: &str,
        request: &Uint8Array,
        release: &JsValue,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch,js_name=takeTypedFunctionTask)]
    fn take_typed_js(task: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch,js_name=typedFunctionResultMetadata)]
    fn typed_metadata(value: &JsValue) -> Result<String, JsValue>;
    #[wasm_bindgen(catch,js_name=disposeTypedFunctionResult)]
    fn dispose_typed_js(value: &JsValue) -> Result<(), JsValue>;
}
impl Backend {
    pub(super) fn submit_typed(
        &mut self,
        module: Arc<ValidatedModule>,
        entry: u32,
        function: &str,
        request: Vec<u8>,
        lease: Box<dyn Send>,
    ) -> Result<TypedTask, LibraryCallError> {
        if module.section().profile != cell_blueprint_function::TYPED_WASM_PROFILE
            || module.entry(function).is_none_or(|e| e.entry_key != entry)
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "identity_mismatch",
                "typed submission differs from frozen module",
            ));
        }
        let release = Closure::once_into_js(move || drop(lease));
        let result = submit_typed_js(
            &self.host,
            &Uint8Array::from(module.bytes().as_ref()),
            module.digest(),
            function,
            &Uint8Array::from(request.as_slice()),
            &release,
        );
        match result {
            Ok(value) => Ok(TypedTask {
                wake: None,
                value,
                taken: false,
                module,
                function: function.into(),
            }),
            Err(error) => {
                let _ = release
                    .unchecked_ref::<Function>()
                    .call0(&JsValue::UNDEFINED);
                Err(js_error(error))
            }
        }
    }
}
pub(super) struct TypedTask {
    wake: Option<Closure<dyn FnMut()>>,
    value: JsValue,
    taken: bool,
    module: Arc<ValidatedModule>,
    function: String,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TypedReceipt {
    status: Option<i32>,
    wire: Option<String>,
    module_digest: Option<String>,
    function_id: Option<String>,
    error: Option<ErrorReceipt>,
}
impl TypedTask {
    pub(super) fn set_completion_waker(&mut self, wake: Option<eui_winit::HostWaker>) {
        let callback = wake.map(|wake| Closure::wrap(Box::new(move || wake()) as Box<dyn FnMut()>));
        set_task_wake(
            &self.value,
            callback
                .as_ref()
                .map_or(&JsValue::NULL, |wake| wake.as_ref()),
        );
        self.wake = callback;
    }

    #[cfg(test)]
    pub(super) fn is_running(&self) -> bool {
        js_sys::Reflect::get(&self.value, &"running".into())
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }
    pub(super) fn cancel(&self) {
        cancel(&self.value);
    }
    pub(super) fn poll(&mut self) -> Option<Result<TypedOutput, LibraryCallError>> {
        if self.taken {
            return None;
        }
        let value = match take_typed_js(&self.value) {
            Ok(v) => v,
            Err(e) => {
                self.taken = true;
                return Some(Err(js_error(e)));
            }
        };
        if value.is_undefined() {
            return None;
        }
        self.taken = true;
        let result = (|| {
            let text = typed_metadata(&value).map_err(js_error)?;
            if text.len() > 2 * 1024 * 1024 + 8192 {
                return Err(failure(
                    LibraryCallErrorKind::Budget,
                    "typed_staging",
                    "typed receipt exceeds owned reservation",
                ));
            }
            let receipt: TypedReceipt = serde_json::from_str(&text).map_err(|e| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "typed_protocol",
                    e.to_string(),
                )
            })?;
            if let Some(error) = receipt.error {
                return Err(error.into_library());
            }
            if receipt.module_digest.as_deref() != Some(self.module.digest())
                || receipt.function_id.as_deref() != Some(self.function.as_str())
            {
                return Err(failure(
                    LibraryCallErrorKind::Protocol,
                    "identity_mismatch",
                    "typed outcome differs from frozen dispatch",
                ));
            }
            let spec = self
                .module
                .section()
                .library
                .functions
                .iter()
                .find(|s| s.id == self.function)
                .ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Protocol,
                        "typed_contract",
                        "actual callable missing",
                    )
                })?;
            let wire = receipt.wire.ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "typed_protocol",
                    "typed Wire missing",
                )
            })?;
            let outputs = cell_blueprint_function::typed::wire::decode_response(
                &self.module.section().library,
                spec,
                receipt.status.ok_or_else(|| {
                    failure(
                        LibraryCallErrorKind::Protocol,
                        "typed_protocol",
                        "typed status missing",
                    )
                })?,
                wire.as_bytes(),
                Default::default(),
            )
            .map_err(crate::builtin_function_libraries::sdk_error)?;
            Ok(TypedOutput {
                value: value.clone(),
                outputs,
                digest: self.module.digest().into(),
            })
        })();
        if result.is_err() {
            let _ = dispose_typed_js(&value);
        }
        Some(result)
    }
}
impl Drop for TypedTask {
    fn drop(&mut self) {
        set_task_wake(&self.value, &JsValue::NULL);
        self.cancel();
    }
}
pub(super) struct TypedOutput {
    value: JsValue,
    outputs: cell_blueprint_function::typed::OwnedOutputs,
    digest: String,
}
impl TypedOutput {
    pub(super) fn values<'a>(
        &'a self,
        binding: &CompiledLibraryCall,
    ) -> Result<
        &'a std::collections::BTreeMap<String, cell_blueprint_function::typed::DataValue>,
        LibraryCallError,
    > {
        if !matches!(&binding.reference().implementation,ImplementationRef::Wasm {module_digest,..} if module_digest==&self.digest)
        {
            return Err(failure(
                LibraryCallErrorKind::Protocol,
                "identity_mismatch",
                "typed result differs from frozen module",
            ));
        }
        Ok(self.outputs.values())
    }
}
impl Drop for TypedOutput {
    fn drop(&mut self) {
        self.outputs = Default::default();
        let _ = dispose_typed_js(&self.value);
    }
}

#[cfg(test)]
#[path = "typed_web_tests.rs"]
mod typed_web_tests;

pub(super) struct HostRequest(cell_blueprint_function::host_task::GuestRequest);
impl HostRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::host_task::GuestRequest, LibraryCallError> {
        Ok(self.0)
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HostProgressReceipt {
    seq: u32,
    completed: String,
    total: String,
}
impl Task {
    pub(super) fn host_request(&mut self) -> Result<Option<HostRequest>, LibraryCallError> {
        let value = take_host_request(&self.value).map_err(js_error)?;
        if value.is_undefined() {
            return Ok(None);
        }
        let text = value
            .as_string()
            .filter(|s| s.len() <= 128)
            .ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "host_progress",
                    "invalid Host progress receipt",
                )
            })?;
        let dto: HostProgressReceipt = serde_json::from_str(&text).map_err(|_| {
            failure(
                LibraryCallErrorKind::Protocol,
                "host_progress",
                "Host progress fields differ",
            )
        })?;
        let counter = |text: &str| -> Result<u64, LibraryCallError> {
            let n = text.parse::<u64>().map_err(|_| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "host_progress",
                    "Host counter invalid",
                )
            })?;
            if n.to_string() != text {
                return Err(failure(
                    LibraryCallErrorKind::Protocol,
                    "host_progress",
                    "Host counter noncanonical",
                ));
            }
            Ok(n)
        };
        let request = cell_blueprint_function::host_task::GuestRequest {
            seq: dto.seq,
            op: 1,
            completed: counter(&dto.completed)?,
            total: counter(&dto.total)?,
        };
        cell_blueprint_function::host_task::GuestRequest::decode(&request.encode())
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        Ok(Some(HostRequest(request)))
    }
    pub(super) fn reply_host(
        &mut self,
        request: HostRequest,
        accepted: bool,
    ) -> Result<(), LibraryCallError> {
        reply_host_request(&self.value, request.0.seq, accepted).map_err(js_error)
    }
}

pub(super) struct NumberRequest(cell_blueprint_function::public_number_host::GuestNumberRequest);
impl NumberRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::public_number_host::GuestNumberRequest, LibraryCallError>
    {
        Ok(self.0)
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NumberRequestReceipt {
    seq: u32,
    op: u32,
    value: f64,
}
impl Task {
    pub(super) fn number_request(&mut self) -> Result<Option<NumberRequest>, LibraryCallError> {
        let value = take_number_request(&self.value).map_err(js_error)?;
        if value.is_undefined() {
            return Ok(None);
        }
        let text = value
            .as_string()
            .filter(|s| s.len() <= 128)
            .ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "public_number",
                    "invalid Number request receipt",
                )
            })?;
        let dto: NumberRequestReceipt = serde_json::from_str(&text).map_err(|_| {
            failure(
                LibraryCallErrorKind::Protocol,
                "public_number",
                "Number request fields differ",
            )
        })?;
        let request = cell_blueprint_function::public_number_host::GuestNumberRequest {
            seq: dto.seq,
            op: dto.op,
            value: dto.value,
        };
        cell_blueprint_function::public_number_host::GuestNumberRequest::decode(&request.encode())
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        Ok(Some(NumberRequest(request)))
    }
    pub(super) fn reply_number(
        &mut self,
        request: NumberRequest,
        status: u32,
        value: f64,
    ) -> Result<(), LibraryCallError> {
        reply_number_request(&self.value, request.0.seq, status, value).map_err(js_error)
    }
}

pub(super) struct AnimatorRequest(cell_blueprint_function::animator_host::GuestAnimatorRequest);
impl AnimatorRequest {
    pub(super) fn guest(
        &self,
    ) -> Result<cell_blueprint_function::animator_host::GuestAnimatorRequest, LibraryCallError>
    {
        Ok(self.0)
    }
}
impl Task {
    pub(super) fn animator_request(&mut self) -> Result<Option<AnimatorRequest>, LibraryCallError> {
        let value = take_animator_request(&self.value).map_err(js_error)?;
        if value.is_undefined() {
            return Ok(None);
        }
        let text = value
            .as_string()
            .filter(|s| s.len() <= 128)
            .ok_or_else(|| {
                failure(
                    LibraryCallErrorKind::Protocol,
                    "animator_task",
                    "invalid Animator receipt",
                )
            })?;
        let dto: NumberRequestReceipt = serde_json::from_str(&text).map_err(|_| {
            failure(
                LibraryCallErrorKind::Protocol,
                "animator_task",
                "Animator request fields differ",
            )
        })?;
        let request = cell_blueprint_function::animator_host::GuestAnimatorRequest {
            seq: dto.seq,
            op: dto.op,
            value: dto.value,
        };
        cell_blueprint_function::animator_host::GuestAnimatorRequest::decode(&request.encode())
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        Ok(Some(AnimatorRequest(request)))
    }
    pub(super) fn reply_animator(
        &mut self,
        request: AnimatorRequest,
        status: u32,
        value: f64,
    ) -> Result<(), LibraryCallError> {
        reply_animator_request(&self.value, request.0.seq, status, value).map_err(js_error)
    }
}
