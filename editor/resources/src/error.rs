use cell_project::{ProjectSessionErrorCode as ProjectCode, ProjectSessionPortError};
use cell_resources::{ResourceError, ResourceErrorCode};

/// Preserve every authority failure category at the editor boundary.
pub fn into_project_error(error: ResourceError) -> ProjectSessionPortError {
    let code = match error.code() {
        ResourceErrorCode::InvalidRequest => ProjectCode::InvalidRequest,
        ResourceErrorCode::ResultDetailsExpired => ProjectCode::ResultDetailsExpired,
        ResourceErrorCode::InvalidTarget => ProjectCode::InvalidTarget,
        ResourceErrorCode::BudgetExceeded => ProjectCode::BudgetExceeded,
        ResourceErrorCode::Cancelled => ProjectCode::Cancelled,
        ResourceErrorCode::ReadOnly => ProjectCode::ReadOnly,
        ResourceErrorCode::Busy => ProjectCode::Busy,
        ResourceErrorCode::LeaseBusy => ProjectCode::LeaseBusy,
        ResourceErrorCode::NotFound => ProjectCode::NotFound,
        ResourceErrorCode::RevisionConflict => ProjectCode::RevisionConflict,
        ResourceErrorCode::PermissionDenied => ProjectCode::PermissionDenied,
        ResourceErrorCode::ExternalConflict => ProjectCode::ExternalConflict,
        ResourceErrorCode::StorageUnavailable => ProjectCode::StorageUnavailable,
        ResourceErrorCode::AuthenticationRequired => ProjectCode::AuthenticationRequired,
        ResourceErrorCode::Offline => ProjectCode::Offline,
        ResourceErrorCode::Transport => ProjectCode::Transport,
        ResourceErrorCode::Unsupported => ProjectCode::Unsupported,
        ResourceErrorCode::RecoveryRequired => ProjectCode::RecoveryRequired,
        ResourceErrorCode::FaultedSession => ProjectCode::FaultedSession,
        ResourceErrorCode::Internal => ProjectCode::Internal,
    };
    ProjectSessionPortError::new(code, error.operation(), error.provider_message())
}
pub fn from_project_error(error: ProjectSessionPortError) -> ResourceError {
    let code = match error.code() {
        ProjectCode::InvalidRequest => ResourceErrorCode::InvalidRequest,
        ProjectCode::ResultDetailsExpired => ResourceErrorCode::ResultDetailsExpired,
        ProjectCode::InvalidTarget => ResourceErrorCode::InvalidTarget,
        ProjectCode::BudgetExceeded => ResourceErrorCode::BudgetExceeded,
        ProjectCode::Cancelled => ResourceErrorCode::Cancelled,
        ProjectCode::ReadOnly => ResourceErrorCode::ReadOnly,
        ProjectCode::Busy => ResourceErrorCode::Busy,
        ProjectCode::LeaseBusy => ResourceErrorCode::LeaseBusy,
        ProjectCode::NotFound => ResourceErrorCode::NotFound,
        ProjectCode::RevisionConflict => ResourceErrorCode::RevisionConflict,
        ProjectCode::PermissionDenied => ResourceErrorCode::PermissionDenied,
        ProjectCode::ExternalConflict => ResourceErrorCode::ExternalConflict,
        ProjectCode::StorageUnavailable => ResourceErrorCode::StorageUnavailable,
        ProjectCode::AuthenticationRequired => ResourceErrorCode::AuthenticationRequired,
        ProjectCode::Offline => ResourceErrorCode::Offline,
        ProjectCode::Transport => ResourceErrorCode::Transport,
        ProjectCode::Unsupported => ResourceErrorCode::Unsupported,
        ProjectCode::RecoveryRequired => ResourceErrorCode::RecoveryRequired,
        ProjectCode::FaultedSession => ResourceErrorCode::FaultedSession,
        ProjectCode::Internal => ResourceErrorCode::Internal,
    };
    ResourceError::new(code, error.operation(), error.provider_message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_failures_keep_category_and_operation_across_project_boundary() {
        let codes = [
            ProjectCode::PermissionDenied,
            ProjectCode::RevisionConflict,
            ProjectCode::Busy,
            ProjectCode::Cancelled,
            ProjectCode::BudgetExceeded,
            ProjectCode::RecoveryRequired,
            ProjectCode::ResultDetailsExpired,
            ProjectCode::StorageUnavailable,
        ];
        for code in codes {
            let original = ProjectSessionPortError::new(
                code,
                "authorized source",
                "denied by current descriptor",
            );
            assert_eq!(
                into_project_error(from_project_error(original.clone())),
                original
            );
        }
    }
}
