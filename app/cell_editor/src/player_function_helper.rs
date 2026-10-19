//! This executable supplies only its build-time helper manifest and location.
#![cfg(all(unix, not(target_arch = "wasm32")))]
use blueprint::{LibraryCallError, LibraryCallErrorKind};
use cell_blueprint_function_wasm::process::HelperPlan;
const EXPECTED: Option<&str> = option_env!("CELL_FUNCTION_HELPER_SHA256");
pub(crate) fn plan() -> Result<HelperPlan, LibraryCallError> {
    let executable = std::env::current_exe().map_err(|_| {
        LibraryCallError::new(
            LibraryCallErrorKind::Unavailable,
            "cell.library.helper_location",
            "current executable unavailable",
        )
    })?;
    cell_player::platform::helper::plan_at(
        &executable,
        EXPECTED,
        cell_player::platform::helper::POLICY_VERSION,
    )
}
