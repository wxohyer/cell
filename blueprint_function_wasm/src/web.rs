//! Browser bridge to the same sealed module and profile-specific validators as Native.
//! This module never instantiates guest code; the JavaScript task host uses Workers.
use crate::ValidatedModule;
use cell_blueprint_function::buffer::{self, BufferLimits};
use cell_blueprint_function::{CallableSpec, NodeError, typed, wire};
use std::{collections::BTreeMap, sync::Arc};
use wasm_bindgen::prelude::*;

fn error(code: &str, message: impl std::fmt::Display) -> JsValue {
    diagnostic(code, &message.to_string(), None)
}

fn node_error(failure: NodeError) -> JsValue {
    diagnostic(failure.code(), failure.message(), failure.field())
}

fn diagnostic(code: &str, message: &str, field: Option<&str>) -> JsValue {
    // Preserve exact identities; never truncate a field into another valid Pin.
    let code = if code.len() <= 193 && code.is_ascii() {
        code
    } else {
        "cell.wasm.protocol"
    };
    let field = field.filter(|value| value.len() <= 64 && value.is_ascii());
    let mut end = message
        .len()
        .min(4096usize.saturating_sub(code.len() + field.map_or(0, str::len)));
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    let mut value = serde_json::json!({"code": code, "message": &message[..end]});
    if let Some(field) = field {
        value["field"] = serde_json::Value::String(field.into());
    }
    JsValue::from_str(&value.to_string())
}

/// An immutable profile-checked module. The expected digest is supplied by the
/// already approved package/probe record, never by guest executable code.
#[wasm_bindgen]
pub struct WebValidatedModule {
    module: ValidatedModule,
}

#[wasm_bindgen]
impl WebValidatedModule {
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8], expected_digest: &str) -> Result<WebValidatedModule, JsValue> {
        // Prove the identity of even an intentionally invalid test module first.
        // Otherwise replacement bytes could trigger an unrelated profile error
        // and masquerade as a passing rejection vector for the approved bytes.
        if crate::profile::sha256(bytes) != expected_digest {
            return Err(error(
                "cell.wasm.identity_mismatch",
                "raw module SHA-256 differs from the approved digest",
            ));
        }
        let module = ValidatedModule::validate(Arc::from(bytes))
            .map_err(|failure| error("cell.wasm.validation", failure))?;
        Ok(Self { module })
    }

    /// Display/discovery projection only; invocation always reuses the frozen
    /// Rust contract. i64 values remain decimal strings in this JSON.
    pub fn descriptor_json(&self) -> Result<String, JsValue> {
        serde_json::to_string(&serde_json::json!({
            "module_digest": self.module.digest(),
            "section": self.module.section(),
        }))
        .map_err(|failure| error("cell.wasm.descriptor", failure))
    }

    /// Reject missing/extra/duplicate fields before any Worker is allocated.
    /// Defaults must already be expanded by the caller's frozen contract plan.
    pub fn validate_request(&self, function_id: &str, bytes: &[u8]) -> Result<u32, JsValue> {
        self.require_profile("cell.scalar.v1")?;
        let (entry, spec) = self.resolve(function_id)?;
        wire::decode_request(spec, bytes, wire::WireLimits::default()).map_err(node_error)?;
        Ok(entry)
    }

    /// Validate the complete staging buffer, then re-encode trusted values.
    /// Guest business errors cannot choose a host error classification, and no
    /// partial tuple/member becomes observable before this call succeeds.
    pub fn validate_response(
        &self,
        function_id: &str,
        status: i32,
        bytes: &[u8],
    ) -> Result<String, JsValue> {
        self.require_profile("cell.scalar.v1")?;
        let (_, spec) = self.resolve(function_id)?;
        let limits = wire::WireLimits::default();
        let result = wire::decode_response(spec, status, bytes, limits);
        let (validated_status, encoded) =
            wire::encode_response(spec, result, limits).map_err(node_error)?;
        if validated_status != status {
            return Err(error(
                "cell.wasm.protocol",
                "response status disagrees with validated body",
            ));
        }
        String::from_utf8(encoded).map_err(|failure| error("cell.wasm.protocol", failure))
    }
    pub fn validate_host_request(&self, function_id: &str, bytes: &[u8]) -> Result<u32, JsValue> {
        self.require_profile(crate::section::HOST_TASK_PROFILE)?;
        let (entry, spec) = self.resolve(function_id)?;
        cell_blueprint_function::host_task::decode_request(spec, bytes, Default::default())
            .map_err(node_error)?;
        Ok(entry)
    }
    /// Construct the trusted progress exchange through the same linked module
    /// factory used by the App; no second WASM instance or global constructor.
    pub fn host_session(&self, function_id: &str, token: &[u8]) -> Result<WebHostSession, JsValue> {
        self.require_profile(crate::section::HOST_TASK_PROFILE)?;
        self.resolve(function_id)?;
        WebHostSession::new(token)
    }
    pub fn validate_host_response(
        &self,
        function_id: &str,
        status: i32,
        bytes: &[u8],
    ) -> Result<String, JsValue> {
        self.require_profile(crate::section::HOST_TASK_PROFILE)?;
        let (_, spec) = self.resolve(function_id)?;
        let result = cell_blueprint_function::host_task::decode_response(
            spec,
            status,
            bytes,
            Default::default(),
        );
        let (checked, encoded) =
            cell_blueprint_function::host_task::encode_response(spec, result, Default::default())
                .map_err(node_error)?;
        if checked != status {
            return Err(error("cell.wasm.protocol", "Host Task status differs"));
        }
        String::from_utf8(encoded).map_err(|e| error("cell.wasm.protocol", e))
    }
    pub fn validate_number_request(&self, function_id: &str, bytes: &[u8]) -> Result<u32, JsValue> {
        self.require_profile(crate::section::PUBLIC_NUMBER_TASK_PROFILE)?;
        let (entry, spec) = self.resolve(function_id)?;
        cell_blueprint_function::public_number_host::decode_request(
            spec,
            bytes,
            Default::default(),
        )
        .map_err(node_error)?;
        Ok(entry)
    }
    pub fn validate_number_response(
        &self,
        function_id: &str,
        status: i32,
        bytes: &[u8],
    ) -> Result<String, JsValue> {
        self.require_profile(crate::section::PUBLIC_NUMBER_TASK_PROFILE)?;
        let (_, spec) = self.resolve(function_id)?;
        let result = cell_blueprint_function::public_number_host::decode_response(
            spec,
            status,
            bytes,
            Default::default(),
        );
        let (checked, encoded) = cell_blueprint_function::public_number_host::encode_response(
            spec,
            result,
            Default::default(),
        )
        .map_err(node_error)?;
        if checked != status {
            return Err(error("cell.wasm.protocol", "Number status differs"));
        }
        String::from_utf8(encoded).map_err(|e| error("cell.wasm.protocol", e))
    }
    pub fn number_session(
        &self,
        function_id: &str,
        token: &[u8],
    ) -> Result<WebNumberSession, JsValue> {
        self.require_profile(crate::section::PUBLIC_NUMBER_TASK_PROFILE)?;
        let (_, spec) = self.resolve(function_id)?;
        let token: [u8; 32] = token
            .try_into()
            .map_err(|_| error("cell.wasm.protocol", "Number context must be 32 bytes"))?;
        let context = crate::controlled_host::Context::new(token).map_err(node_error)?;
        Ok(WebNumberSession {
            session: crate::controlled_number::Session::new(context, spec.clone()),
            pending: None,
        })
    }
    pub fn validate_animator_request(
        &self,
        function_id: &str,
        bytes: &[u8],
    ) -> Result<u32, JsValue> {
        self.require_profile(crate::section::ANIMATOR_TASK_PROFILE)?;
        let (entry, spec) = self.resolve(function_id)?;
        cell_blueprint_function::animator_host::decode_request(spec, bytes, Default::default())
            .map_err(node_error)?;
        Ok(entry)
    }
    pub fn validate_animator_response(
        &self,
        function_id: &str,
        status: i32,
        bytes: &[u8],
    ) -> Result<String, JsValue> {
        self.require_profile(crate::section::ANIMATOR_TASK_PROFILE)?;
        let (_, spec) = self.resolve(function_id)?;
        let result = cell_blueprint_function::animator_host::decode_response(
            spec,
            status,
            bytes,
            Default::default(),
        );
        let (checked, encoded) = cell_blueprint_function::animator_host::encode_response(
            spec,
            result,
            Default::default(),
        )
        .map_err(node_error)?;
        if checked != status {
            return Err(error("cell.wasm.protocol", "Animator status differs"));
        }
        String::from_utf8(encoded).map_err(|e| error("cell.wasm.protocol", e))
    }
    pub fn animator_session(
        &self,
        function_id: &str,
        token: &[u8],
    ) -> Result<WebAnimatorSession, JsValue> {
        self.require_profile(crate::section::ANIMATOR_TASK_PROFILE)?;
        let (_, spec) = self.resolve(function_id)?;
        let token: [u8; 32] = token
            .try_into()
            .map_err(|_| error("cell.wasm.protocol", "Animator context must be 32 bytes"))?;
        let context = crate::controlled_host::Context::new(token).map_err(node_error)?;
        Ok(WebAnimatorSession {
            session: crate::controlled_animator::Session::new(context, spec.clone()),
            pending: None,
        })
    }
    /// Strict nominal data path, guarded by the actual frozen typed profile.
    pub fn validate_typed_request(&self, function_id: &str, bytes: &[u8]) -> Result<u32, JsValue> {
        self.require_profile(crate::section::TYPED_PROFILE)?;
        let (entry, spec) = self.resolve(function_id)?;
        typed::wire::decode_request(
            &self.module.section().library,
            spec,
            bytes,
            Default::default(),
        )
        .map_err(node_error)?;
        Ok(entry)
    }
    pub fn validate_typed_response(
        &self,
        function_id: &str,
        status: i32,
        bytes: &[u8],
    ) -> Result<String, JsValue> {
        self.require_profile(crate::section::TYPED_PROFILE)?;
        let (_, spec) = self.resolve(function_id)?;
        let library = &self.module.section().library;
        let result = typed::wire::decode_response(library, spec, status, bytes, Default::default());
        let (validated_status, encoded) =
            typed::wire::encode_response(library, spec, result, Default::default())
                .map_err(node_error)?;
        if validated_status != status {
            return Err(error("cell.wasm.protocol", "typed response status differs"));
        }
        String::from_utf8(encoded).map_err(|failure| error("cell.wasm.protocol", failure))
    }
    /// SDK-owned hard limits used by the independent buffer Worker ABI.
    pub fn buffer_limits_json(&self) -> String {
        let l = BufferLimits::default();
        serde_json::json!({"controlBytes":l.control_bytes,"errorBytes":l.error_bytes,
            "chunkBytes":l.chunk_bytes,"hostCalls":l.host_calls,"blockBytes":l.block_bytes,
            "inputBytes":l.input_bytes,"outputBytes":l.output_bytes,"processingBytes":l.processing_bytes,
            "slots":l.slots}).to_string()
    }

    /// Validate the entire input table against the frozen buffer contract before
    /// Worker allocation. The payload arrays are bounded ephemeral transport.
    pub fn validate_buffer_request(
        &self,
        function_id: &str,
        control: &[u8],
        inputs: &js_sys::Array,
    ) -> Result<u32, JsValue> {
        self.require_profile("cell.buffer.v1")?;
        let (entry, spec) = self.resolve(function_id)?;
        let inputs = transport_table(inputs, false)?;
        buffer::validate_request_lengths(spec, control, &inputs, BufferLimits::default())
            .map_err(node_error)?;
        Ok(entry)
    }

    /// A Worker proves output ownership/seal and transfers its allocations;
    /// Rust independently checks exact tuple keys, slot sets, lengths and types.
    /// The whole response is accepted atomically, including mixed scalar members.
    pub fn validate_buffer_response(
        &self,
        function_id: &str,
        status: i32,
        control: &[u8],
        outputs: &js_sys::Array,
    ) -> Result<String, JsValue> {
        self.require_profile("cell.buffer.v1")?;
        let (_, spec) = self.resolve(function_id)?;
        let outputs = transport_table(outputs, true)?;
        let validated = buffer::validate_completed_control(
            spec,
            status,
            control,
            &outputs,
            BufferLimits::default(),
        )
        .map_err(node_error)?;
        String::from_utf8(validated).map_err(|e| error("cell.wasm.protocol", e))
    }
}

impl WebValidatedModule {
    fn require_profile(&self, expected: &str) -> Result<(), JsValue> {
        if self.module.section().profile != expected {
            return Err(error(
                "cell.wasm.validation",
                "invocation profile differs from frozen module",
            ));
        }
        Ok(())
    }
    fn resolve(&self, function_id: &str) -> Result<(u32, &CallableSpec), JsValue> {
        let entry = self.module.entry(function_id).ok_or_else(|| {
            error(
                "cell.wasm.unavailable",
                "function is absent from frozen module",
            )
        })?;
        let spec = self
            .module
            .section()
            .library
            .functions
            .iter()
            .find(|spec| spec.id == entry.function_id && spec.version == entry.contract_version)
            .ok_or_else(|| {
                error(
                    "cell.wasm.validation",
                    "frozen entry has no matching contract",
                )
            })?;
        Ok((entry.entry_key, spec))
    }
}

// Intrinsic extents, independent of caller-shadowed TypedArray length getters.
#[wasm_bindgen(inline_js = r#"
const ta = Object.getPrototypeOf(Uint8Array.prototype);
const length = Object.getOwnPropertyDescriptor(ta, "byteLength").get;
const backing = Object.getOwnPropertyDescriptor(ta, "buffer").get;
const abLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get;
export function actualUnsharedExtent(value) {
 if (value instanceof Uint8Array) {abLength.call(backing.call(value));return length.call(value);}
 if (value instanceof ArrayBuffer) return abLength.call(value);
 throw new TypeError("unshared actual byte buffer required");
}
"#)]
extern "C" {
    #[wasm_bindgen(catch, js_name = actualUnsharedExtent)]
    fn actual_unshared_extent(value: &JsValue) -> Result<f64, JsValue>;
}

fn transport_table(array: &js_sys::Array, output: bool) -> Result<BTreeMap<u32, usize>, JsValue> {
    let limits = BufferLimits::default();
    if array.length() as usize > limits.slots {
        return Err(error("cell.wasm.budget", "transport slot budget"));
    }
    let mut table = BTreeMap::new();
    let mut total = 0usize;
    let mut capacity = 0usize;
    for record in array.iter() {
        let keys = js_sys::Object::keys(&js_sys::Object::from(record.clone()));
        let expected = if output { 3 } else { 2 };
        if keys.length() != expected
            || keys.iter().any(|key| {
                !matches!(key.as_string().as_deref(), Some("slot" | "bytes"))
                    && !(output && key.as_string().as_deref() == Some("length"))
            })
        {
            return Err(error(
                "cell.wasm.protocol",
                "unexpected transport record fields",
            ));
        }
        let get = |name: &str| js_sys::Reflect::get(&record, &JsValue::from_str(name));
        let slot = get("slot")?
            .as_f64()
            .filter(|n| n.fract() == 0.0 && *n >= 1.0 && *n <= i32::MAX as f64)
            .ok_or_else(|| error("cell.wasm.protocol", "invalid transport slot"))?
            as u32;
        if table.contains_key(&slot) {
            return Err(error("cell.wasm.protocol", "duplicate transport slot"));
        }
        let value = get("bytes")?;
        let actual_length = actual_unshared_extent(&value)?;
        let actual_length = actual_length as usize;
        let length = if output {
            get("length")?
                .as_f64()
                .filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= actual_length as f64)
                .ok_or_else(|| error("cell.wasm.protocol", "invalid output logical length"))?
                as u32
        } else {
            actual_length as u32
        };
        capacity = capacity
            .checked_add(actual_length)
            .ok_or_else(|| error("cell.wasm.budget", "transport capacity overflow"))?;
        total = total
            .checked_add(length as usize)
            .ok_or_else(|| error("cell.wasm.budget", "transport length overflow"))?;
        let maximum = if output {
            limits.output_bytes
        } else {
            limits.input_bytes
        };
        if actual_length > limits.block_bytes || capacity > maximum || total > maximum {
            return Err(error(
                "cell.wasm.budget",
                "transport exceeds finite buffer budget",
            ));
        }
        table.insert(slot, length as usize);
    }
    Ok(table)
}

/// One bounded progress exchange owned by the trusted parent executor.
#[wasm_bindgen]
pub struct WebHostSession {
    session: crate::controlled_host::Session,
    pending: Option<crate::controlled_host::Request>,
}
#[wasm_bindgen]
impl WebHostSession {
    #[wasm_bindgen(constructor)]
    pub fn new(token: &[u8]) -> Result<WebHostSession, JsValue> {
        let bytes: [u8; 32] = token
            .try_into()
            .map_err(|_| error("cell.wasm.protocol", "Host context must be 32 bytes"))?;
        let context = crate::controlled_host::Context::new(bytes).map_err(node_error)?;
        Ok(Self {
            session: crate::controlled_host::Session::new(context),
            pending: None,
        })
    }
    pub fn accept_request(&mut self, bytes: &[u8]) -> Result<String, JsValue> {
        if self.pending.is_some() {
            return Err(error(
                "cell.wasm.protocol",
                "Host reply is still outstanding",
            ));
        }
        let request = self.session.request(bytes).map_err(node_error)?;
        let guest = request.guest().map_err(node_error)?;
        self.pending = Some(request);
        Ok(serde_json::json!({"seq":guest.seq,"completed":guest.completed.to_string(),"total":guest.total.to_string()}).to_string())
    }
    pub fn reply(&mut self, accepted: bool) -> Result<Vec<u8>, JsValue> {
        let request = self
            .pending
            .take()
            .ok_or_else(|| error("cell.wasm.protocol", "no outstanding Host request"))?;
        let response = request.response(accepted).map_err(node_error)?;
        Ok(response.guest_bytes().to_vec())
    }
}

/// Parent-only one-operation public Number exchange against the exact frozen spec.
#[wasm_bindgen]
pub struct WebNumberSession {
    session: crate::controlled_number::Session,
    pending: Option<crate::controlled_number::Request>,
}
#[wasm_bindgen]
impl WebNumberSession {
    pub fn accept_request(&mut self, bytes: &[u8]) -> Result<String, JsValue> {
        if self.pending.is_some() {
            return Err(error(
                "cell.wasm.protocol",
                "Number reply already outstanding",
            ));
        }
        let request = self.session.request(bytes).map_err(node_error)?;
        let guest = request.guest().map_err(node_error)?;
        self.pending = Some(request);
        Ok(serde_json::json!({"seq":guest.seq,"op":guest.op,"value":guest.value}).to_string())
    }
    pub fn reply(&mut self, status: u32, value: f64) -> Result<Vec<u8>, JsValue> {
        let request = self
            .pending
            .ok_or_else(|| error("cell.wasm.protocol", "no Number request outstanding"))?;
        let response = request.response(status, value).map_err(node_error)?;
        self.pending = None;
        Ok(response.guest_bytes().to_vec())
    }
}

/// Parent-only one-operation public Animator exchange against the exact frozen spec.
#[wasm_bindgen]
pub struct WebAnimatorSession {
    session: crate::controlled_animator::Session,
    pending: Option<crate::controlled_animator::Request>,
}
#[wasm_bindgen]
impl WebAnimatorSession {
    pub fn accept_request(&mut self, bytes: &[u8]) -> Result<String, JsValue> {
        if self.pending.is_some() {
            return Err(error(
                "cell.wasm.protocol",
                "Animator reply already outstanding",
            ));
        }
        let request = self.session.request(bytes).map_err(node_error)?;
        let guest = request.guest().map_err(node_error)?;
        self.pending = Some(request);
        Ok(serde_json::json!({"seq":guest.seq,"op":guest.op,"value":guest.value}).to_string())
    }
    pub fn reply(&mut self, status: u32, value: f64) -> Result<Vec<u8>, JsValue> {
        let request = self
            .pending
            .ok_or_else(|| error("cell.wasm.protocol", "no Animator request outstanding"))?;
        let response = request.response(status, value).map_err(node_error)?;
        self.pending = None;
        Ok(response.guest_bytes().to_vec())
    }
}
