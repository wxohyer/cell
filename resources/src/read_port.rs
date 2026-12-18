//! Exact, bounded read inputs shared by Project and immutable release sources.
//!
//! The source must authorize the complete identity on every request and keep its
//! generation/policy bound for the whole future. A content-cache hit cannot stand
//! in for that authorization. Returned content still needs the canonical domain
//! decoder's sealed proof before it is admitted into prepared CPU representations.
use crate::{ResourceError, ResourceErrorCode};
use cell_storage::OperationContext;
use db::{AssetId, AssetRevisionId, BlobId, ProjectId};
use std::{future::Future, pin::Pin};

pub type ResourceFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, ResourceError>> + 'a>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ResourceSourceKey {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceReadRequest {
    pub key: ResourceSourceKey,
    pub role: String,
    pub max_bytes: u64,
}
/// A bounded response carrying the source's claimed digest, not a sealed content proof.
/// `read_exact` checks identity/length only. Before any payload admission or decode,
/// callers MUST verify bytes against their trusted descriptor using the canonical
/// `cell_3d::asset::VerifiedBlob`/domain decoder. Never authorize or admit by `blob` alone.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceReadBlob {
    pub key: ResourceSourceKey,
    pub role: String,
    pub blob: BlobId,
    pub bytes: Vec<u8>,
}
pub trait ResourceReadPort {
    fn read<'a>(
        &'a self,
        request: ResourceReadRequest,
        context: OperationContext,
    ) -> ResourceFuture<'a, ResourceReadBlob>;
}

/// The same complete identity and size check applies to every source adapter.
/// This check grants no permission and intentionally does not hash payloads again:
/// Project already verifies immutable storage; loaders perform canonical sealed proof
/// validation against their trusted descriptor before cache/decode admission. The
/// response's `blob` field alone is untrusted and MUST NOT replace that validation.
pub async fn read_exact(
    port: &dyn ResourceReadPort,
    request: ResourceReadRequest,
    context: OperationContext,
) -> Result<ResourceReadBlob, ResourceError> {
    context.check(0).map_err(context_error)?;
    if request.role.is_empty()
        || request.role.len() > 128
        || request.role.chars().any(char::is_control)
    {
        return Err(ResourceError::new(
            ResourceErrorCode::InvalidRequest,
            "read exact resource",
            "invalid resource role",
        ));
    }
    let bounded = OperationContext {
        byte_budget: Some(
            context
                .byte_budget
                .map_or(request.max_bytes, |limit| limit.min(request.max_bytes)),
        ),
        ..context.clone()
    };
    let result = port.read(request.clone(), bounded).await?;
    context.check(0).map_err(context_error)?;
    if result.key != request.key || result.role != request.role {
        return Err(ResourceError::new(
            ResourceErrorCode::InvalidRequest,
            "read exact resource",
            "resource response identity mismatch",
        ));
    }
    if result.bytes.len() as u64 > request.max_bytes
        || context
            .byte_budget
            .is_some_and(|limit| result.bytes.len() as u64 > limit)
    {
        return Err(ResourceError::new(
            ResourceErrorCode::BudgetExceeded,
            "read exact resource",
            "resource response exceeds read budget",
        ));
    }
    Ok(result)
}

fn context_error(cause: cell_storage::StorageError) -> ResourceError {
    use cell_storage::StorageError;
    let code = match &cause {
        StorageError::Cancelled => ResourceErrorCode::Cancelled,
        StorageError::BudgetExceeded { .. } | StorageError::SizeLimitExceeded { .. } => {
            ResourceErrorCode::BudgetExceeded
        }
        StorageError::ReadOnly(_) => ResourceErrorCode::ReadOnly,
        StorageError::NotFound(_) => ResourceErrorCode::NotFound,
        StorageError::Unsupported(_) => ResourceErrorCode::Unsupported,
        StorageError::PathEscape(_) => ResourceErrorCode::PermissionDenied,
        StorageError::Io { .. }
        | StorageError::QuotaExceeded { .. }
        | StorageError::InjectedFailure(_)
        | StorageError::Unmounted(_)
        | StorageError::MountBusy(_) => ResourceErrorCode::StorageUnavailable,
        StorageError::InvalidPath(_)
        | StorageError::AlreadyExists(_)
        | StorageError::InvalidRange { .. }
        | StorageError::IsDirectory(_)
        | StorageError::NotDirectory(_) => ResourceErrorCode::InvalidRequest,
    };
    ResourceError::new(code, "read exact resource", cause.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn request() -> ResourceReadRequest {
        ResourceReadRequest {
            key: ResourceSourceKey {
                project: ProjectId::from_bytes([1; 16]).unwrap(),
                asset: AssetId::from_bytes([2; 16]).unwrap(),
                revision: AssetRevisionId::from_bytes([3; 16]).unwrap(),
            },
            role: "content".into(),
            max_bytes: 4,
        }
    }
    struct Source {
        reads: Cell<usize>,
        deny: Cell<bool>,
        mismatch: bool,
        oversized: bool,
        bad_digest: bool,
    }
    impl ResourceReadPort for Source {
        fn read<'a>(
            &'a self,
            mut request: ResourceReadRequest,
            context: OperationContext,
        ) -> ResourceFuture<'a, ResourceReadBlob> {
            Box::pin(async move {
                self.reads.set(self.reads.get() + 1);
                if self.deny.get() {
                    return Err(ResourceError::new(
                        ResourceErrorCode::PermissionDenied,
                        "source policy",
                        "revoked",
                    ));
                }
                assert!(context.byte_budget.unwrap() <= request.max_bytes);
                if self.mismatch {
                    request.key.revision = AssetRevisionId::from_bytes([9; 16]).unwrap();
                }
                let bytes = if self.oversized {
                    vec![0; 5]
                } else {
                    vec![0; 4]
                };
                Ok(ResourceReadBlob {
                    key: request.key,
                    role: request.role,
                    blob: if self.bad_digest {
                        BlobId::for_bytes(b"different content")
                    } else {
                        BlobId::for_bytes(&bytes)
                    },
                    bytes,
                })
            })
        }
    }
    fn source() -> Source {
        Source {
            reads: Cell::new(0),
            deny: Cell::new(false),
            mismatch: false,
            oversized: false,
            bad_digest: false,
        }
    }
    #[test]
    fn exact_reads_recheck_authority_and_retain_source_error() {
        pollster::block_on(async {
            let source = source();
            read_exact(&source, request(), OperationContext::default())
                .await
                .unwrap();
            source.deny.set(true);
            let error = read_exact(&source, request(), OperationContext::default())
                .await
                .unwrap_err();
            assert_eq!(error.code(), ResourceErrorCode::PermissionDenied);
            assert_eq!(error.operation(), "source policy");
            assert_eq!(source.reads.get(), 2);
        });
    }
    #[test]
    fn wrong_version_and_oversized_response_are_rejected() {
        pollster::block_on(async {
            let mut source = source();
            source.mismatch = true;
            assert_eq!(
                read_exact(&source, request(), OperationContext::default())
                    .await
                    .unwrap_err()
                    .code(),
                ResourceErrorCode::InvalidRequest
            );
            source.mismatch = false;
            source.oversized = true;
            assert_eq!(
                read_exact(&source, request(), OperationContext::default())
                    .await
                    .unwrap_err()
                    .code(),
                ResourceErrorCode::BudgetExceeded
            );
            source.oversized = false;
            assert_eq!(
                read_exact(
                    &source,
                    request(),
                    OperationContext::default().with_budget(3)
                )
                .await
                .unwrap_err()
                .code(),
                ResourceErrorCode::BudgetExceeded
            );
        });
    }
    #[test]
    fn cancelled_read_does_not_enter_source() {
        pollster::block_on(async {
            let source = source();
            let context = OperationContext::default();
            context.cancellation.cancel();
            assert_eq!(
                read_exact(&source, request(), context)
                    .await
                    .unwrap_err()
                    .code(),
                ResourceErrorCode::Cancelled
            );
            assert_eq!(source.reads.get(), 0);
        });
    }
    #[test]
    fn resource_response_digest_is_not_a_content_proof() {
        pollster::block_on(async {
            let mut source = source();
            source.bad_digest = true;
            let response = read_exact(&source, request(), OperationContext::default())
                .await
                .unwrap();
            let bytes: std::sync::Arc<[u8]> = response.bytes.into();
            // The response passes read identity checks but cannot become a sealed
            // value merely because a provider attached a digest to it.
            assert!(cell_3d::asset::VerifiedBlob::verify(&bytes, response.blob).is_err());
        });
        assert_eq!(
            context_error(cell_storage::StorageError::BudgetExceeded {
                requested: 4,
                budget: 3
            })
            .code(),
            ResourceErrorCode::BudgetExceeded
        );
    }
}
