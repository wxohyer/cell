//! Browser bridge to the same sealed module and scalar Wire validator as Native.
//! This module never instantiates guest code; the JavaScript task host uses Workers.
use crate::ValidatedModule;
use cell_blueprint_function::{CallableSpec, NodeError, wire};
use std::sync::Arc;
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
}

impl WebValidatedModule {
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
