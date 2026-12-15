//! Public structural operation families and persistence limits. The current
//! tree plan owns the reducer; Project owns the command and the history.
pub const MAX_STRUCTURE_EFFECT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_STRUCTURE_DIFF_BYTES: usize = 8 * 1024 * 1024;
pub(crate) fn is_structure_operation(operation: &str) -> bool {
    needs_structure_record(operation)
        || matches!(operation, "ui.widget_paste" | "ui.widget_duplicate")
}

// The byte adapter adds a full structure witness for these operations.
// Clipboard actions retain their complete snapshot diff on that adapter.
pub(crate) fn needs_structure_record(operation: &str) -> bool {
    matches!(
        operation,
        "ui.widget_create"
            | "ui.widget_replace_content"
            | "ui.widget_delete"
            | "ui.widget_reparent"
            | "ui.widget_reorder"
            | "ui.layout_set"
    )
}

#[cfg(test)]
use super::*;
#[cfg(test)]
use cell_project::ProjectDomainAdapter;
#[cfg(test)]
#[path = "structure_effect_tests.rs"]
mod tests;
