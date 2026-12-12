//! Product profile registration shared by publication and Player's Task adapter.

use crate::section::{BUFFER_PROFILE, HOST_TASK_PROFILE, PROFILE, TYPED_PROFILE};
use cell_blueprint_function::{LibraryTarget, node_v2::UNIFIED_NODE_V2_PROFILE};

/// Checks only the target and profile name. The v1 callable section and the
/// separate v2 node manifest each have their own validation and execution gates.
/// Player registers synchronous Number functions separately.
pub fn supports_task_or_node_release_profile(target: LibraryTarget, profile: &str) -> bool {
    match target {
        LibraryTarget::Native | LibraryTarget::Web => matches!(
            profile,
            PROFILE | BUFFER_PROFILE | TYPED_PROFILE | HOST_TASK_PROFILE | UNIFIED_NODE_V2_PROFILE
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::section;

    #[test]
    fn target_registration_and_v1_section_have_distinct_profile_sets() {
        // Pin the wire names independently of SDK constants and runtime features.
        for (profile, registered, v1_section) in [
            ("cell.scalar.v1", true, true),
            ("cell.buffer.v1", true, true),
            ("cell.typed.v1", true, true),
            ("cell.host.task.v1", true, true),
            ("cell.node.v2", true, false),
            ("cell.sync-number.v1", false, true),
            ("cell.sync-number-errors.v1", false, true),
            ("cell.host.public_number.task.v1", false, false),
            ("cell.host.animator.task.v1", false, false),
            ("cell.scalar.v2", false, false),
            ("cell.node.v2 ", false, false),
            ("", false, false),
        ] {
            assert_eq!(section::supported_profile(profile), v1_section, "{profile}");
            for target in [LibraryTarget::Native, LibraryTarget::Web] {
                assert_eq!(
                    supports_task_or_node_release_profile(target, profile),
                    registered,
                    "{target:?} {profile}"
                );
            }
        }
    }
}
