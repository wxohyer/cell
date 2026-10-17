//! Browser preparation and actual synchronous Number execution. No Worker or
//! Promise is returned from evaluation; compile() alone is asynchronous preparation.
use crate::sync_execution::{FailureKind, SyncError, error};
use crate::sync_policy::CertifiedSyncModule;
use crate::sync_web_pool::UnboundHostBindings;
use std::cell::RefCell;
use wasm_bindgen::{JsCast, prelude::*};

pub struct PreparedSyncCode {
    module: js_sys::WebAssembly::Module,
    certificate: CertifiedSyncModule,
    // At most one seed per Prepared object, never a guest or invocation authority.
    unbound_host_bindings: RefCell<Option<UnboundHostBindings>>,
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
        let unbound_host_bindings = UnboundHostBindings::new(certificate)?;
        Ok(Self {
            module,
            certificate: certificate.clone(),
            unbound_host_bindings: RefCell::new(Some(unbound_host_bindings)),
        })
    }
    pub(crate) fn take_unbound_host_bindings(
        &self,
    ) -> Result<Option<UnboundHostBindings>, SyncError> {
        // End this short borrow before instance creation or any host callback.
        let bindings = {
            let mut seed = self
                .unbound_host_bindings
                .try_borrow_mut()
                .map_err(|_| error(FailureKind::Protocol, "borrowed prepared host bindings"))?;
            seed.take()
        };
        Ok(bindings)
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

#[cfg(test)]
#[path = "sync_web_bindings_tests.rs"]
mod bindings_tests;
