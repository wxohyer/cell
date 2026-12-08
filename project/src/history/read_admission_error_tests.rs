//! 项目资源会话读准入错误映射单元测试。

use super::*;

#[test]
fn read_quota_failure_is_not_a_publication_recovery_fault() {
    for (error, expected) in [
        (
            crate::ProjectReadAdmissionError::BudgetExceeded,
            ProjectErrorCode::BudgetExceeded,
        ),
        (
            crate::ProjectReadAdmissionError::Overflow,
            ProjectErrorCode::BudgetExceeded,
        ),
        (
            crate::ProjectReadAdmissionError::Unavailable,
            ProjectErrorCode::Unsupported,
        ),
    ] {
        let mapped = persistence_error(ProjectResourceSessionError::Commit(
            crate::ProjectCommitError::ReadAdmission(error),
        ));
        assert_eq!(mapped.code, expected);
        assert_ne!(mapped.code, ProjectErrorCode::RecoveryRequired);
    }
}
