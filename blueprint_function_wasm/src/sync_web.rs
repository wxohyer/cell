//! Browser preparation and actual synchronous Number execution. No Worker or
//! Promise is returned from evaluation; compile() alone is asynchronous preparation.
use crate::sync_execution::{FailureKind, SyncError, error};
use crate::sync_policy::CertifiedSyncModule;
use wasm_bindgen::{JsCast, prelude::*};

pub struct PreparedSyncCode {
    module: js_sys::WebAssembly::Module,
    certificate: CertifiedSyncModule,
}
impl PreparedSyncCode {
    pub async fn compile(certificate: &CertifiedSyncModule) -> Result<Self, SyncError> {
        let bytes = js_sys::Uint8Array::from(certificate.derived_bytes());
        let value =
            wasm_bindgen_futures::JsFuture::from(js_sys::WebAssembly::compile(bytes.as_ref()))
                .await
                .map_err(|_| error(FailureKind::Unavailable, "browser compile failed"))?;
        let module = value.dyn_into().map_err(|_| {
            error(
                FailureKind::Protocol,
                "browser compile returned a foreign type",
            )
        })?;
        Ok(Self {
            module,
            certificate: certificate.clone(),
        })
    }
    pub(crate) fn module(&self) -> &js_sys::WebAssembly::Module {
        &self.module
    }
    pub(crate) fn certificate(&self) -> &CertifiedSyncModule {
        &self.certificate
    }
    pub fn binding_digest(&self) -> &str {
        self.certificate.binding_digest()
    }
}

/// Fresh and qualified reuse share one actual execution/cleanup implementation.
/// Application selection continues to use the explicit Fresh default.
pub use crate::sync_web_pool::WebSyncRuntime;
