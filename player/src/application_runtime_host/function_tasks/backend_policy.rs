//! One trusted backend admission route for scalar, typed and buffer profiles.
//! Constructing this value performs no I/O or execution; create is called only
//! at the existing post-permit admission point of each real task profile.
use super::*;
#[derive(Default)]
pub(crate) struct BackendPolicy {
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    pub(super) native_helper: Option<crate::platform::NativeHelperProvider>,
}
impl BackendPolicy {
    pub(super) fn create(&self) -> Result<platform::Backend, LibraryCallError> {
        #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
        {
            platform::Backend::new_with_provider(self.native_helper.as_ref())
        }
        #[cfg(not(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime")))]
        {
            platform::Backend::new()
        }
    }
}
