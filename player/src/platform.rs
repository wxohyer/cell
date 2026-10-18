//! Narrow platform hooks. A wake requests another host turn; it does not advance
//! the VM, access a window, or grant a function capability by itself.
use std::sync::Arc;

pub type RuntimeWaker = Arc<dyn Fn() + Send + Sync + 'static>;

#[cfg(all(feature = "hosts", unix, not(target_arch = "wasm32")))]
pub type NativeHelperProvider = Arc<
    dyn Fn()
            -> Result<cell_blueprint_function_wasm::process::HelperPlan, blueprint::LibraryCallError>
        + Send
        + Sync
        + 'static,
>;

#[cfg(all(feature = "hosts", unix, not(target_arch = "wasm32")))]
pub mod helper;
