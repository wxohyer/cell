//! Native publication delivery. Large bytes never cross Automation's JSON boundary.
//! Staging may run on a worker; the final source check and atomic installation run
//! together at the owning Host's safe point. This module owns no Project authority.
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_OUTPUT_PATH_BYTES: usize = 4096;

#[derive(Clone, Debug, Serialize)]
pub struct NativeOutput {
    pub path: String,
    pub overwrite: bool,
}
impl<'de> Deserialize<'de> for NativeOutput {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OutputVisitor;
        impl<'de> serde::de::Visitor<'de> for OutputVisitor {
            type Value = NativeOutput;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an output object containing exactly path and overwrite")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Self::Value, M::Error> {
                let mut path = None;
                let mut overwrite = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "path" => {
                            if path.is_some() {
                                return Err(serde::de::Error::duplicate_field("path"));
                            }
                            path = Some(map.next_value::<String>()?);
                        }
                        "overwrite" => {
                            if overwrite.is_some() {
                                return Err(serde::de::Error::duplicate_field("overwrite"));
                            }
                            overwrite = Some(map.next_value::<bool>()?);
                        }
                        _ => {
                            return Err(serde::de::Error::unknown_field(
                                &key,
                                &["path", "overwrite"],
                            ));
                        }
                    }
                }
                Ok(NativeOutput {
                    path: path.ok_or_else(|| serde::de::Error::missing_field("path"))?,
                    overwrite: overwrite
                        .ok_or_else(|| serde::de::Error::missing_field("overwrite"))?,
                })
            }
        }
        // deserialize_map, deliberately without a sequence visitor: Native and
        // CLI accept the same object shape, including when nested under Checked.
        deserializer.deserialize_map(OutputVisitor)
    }
}
impl NativeOutput {
    pub fn validate(&self) -> Result<(), DeliveryError> {
        let path = Path::new(&self.path);
        if self.path.is_empty()
            || self.path.len() > MAX_OUTPUT_PATH_BYTES
            || self.path.contains('\0')
            || !path.is_absolute()
            || path.file_name().is_none()
            || !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("cellapp"))
        {
            return Err(DeliveryError::new(
                "destination",
                "output must be an absolute UTF-8 .cellapp file path within the 4096-byte budget",
            ));
        }
        Ok(())
    }
}

pub use crate::native_file_delivery::{
    DeliveryCheckError, DeliveryError, DeliveryReceipt, StagedFile,
};
#[cfg(not(target_arch = "wasm32"))]
pub fn stage(output: NativeOutput, bytes: &[u8]) -> Result<StagedFile, DeliveryError> {
    stage_with_context(output, bytes, &cell_storage::OperationContext::default())
}
#[cfg(not(target_arch = "wasm32"))]
pub fn stage_with_context(
    output: NativeOutput,
    bytes: &[u8],
    context: &cell_storage::OperationContext,
) -> Result<StagedFile, DeliveryError> {
    output.validate()?;
    crate::native_file_delivery::stage_with_context(
        crate::native_file_delivery::NativeFileOutput {
            path: output.path,
            overwrite: output.overwrite,
            extension: "cellapp",
        },
        bytes,
        context,
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn output(dir: &Path, overwrite: bool) -> NativeOutput {
        NativeOutput {
            path: dir.join("app.cellapp").to_str().unwrap().into(),
            overwrite,
        }
    }
    #[test]
    fn no_clobber_and_explicit_replace_are_atomic_and_source_checked() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("app.cellapp");
        std::fs::write(&target, b"original").unwrap();
        let mut candidate = stage(output(dir.path(), false), b"new package").unwrap();
        assert!(candidate.install(|| Ok(())).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        let mut replacement = stage(output(dir.path(), true), b"replacement").unwrap();
        assert!(
            replacement
                .install(|| Err(DeliveryCheckError::Rejected("source changed".into())))
                .is_err()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
        let receipt = replacement.install(|| Ok(())).unwrap();
        assert!(receipt.delivered);
        assert_eq!(std::fs::read(&target).unwrap(), b"replacement");
        assert!(replacement.install(|| Ok(())).unwrap_err().delivered);
    }
    #[test]
    fn busy_retains_stage_without_delivering_and_drop_cleans_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut candidate = stage(output(dir.path(), false), b"package").unwrap();
        let temporary = candidate.temporary.clone().unwrap();
        assert!(
            candidate
                .install(|| Err(DeliveryCheckError::Busy))
                .unwrap_err()
                .is_busy()
        );
        assert!(temporary.exists());
        assert!(!dir.path().join("app.cellapp").exists());
        drop(candidate);
        assert!(!temporary.exists());
    }
    #[test]
    fn original_cancellation_prevents_stage_and_final_install() {
        let dir = tempfile::tempdir().unwrap();
        let context = cell_storage::OperationContext::default();
        let mut staged = stage_with_context(output(dir.path(), false), b"ready", &context).unwrap();
        context.cancellation.cancel();
        assert!(
            staged
                .install(|| panic!("cancelled candidate cannot request delivery authority"))
                .is_err()
        );
        assert!(!dir.path().join("app.cellapp").exists());
        assert!(stage_with_context(output(dir.path(), false), b"later", &context).is_err());
    }
    #[test]
    fn report_retains_completed_build_when_delivery_failed_or_was_installed() {
        let project = cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
        let report = cell_publish::build::PublicationReport {
            schema_id: cell_publish::build::PUBLICATION_REPORT_SCHEMA.into(),
            schema_version: 1,
            project,
            project_revision: 1,
            frozen_fingerprint: db::BlobId::for_bytes(b"frozen"),
            compiler_fingerprint: db::BlobId::for_bytes(b"compiler"),
            content_id: db::BlobId::for_bytes(b"app"),
            target_profile: "native.raster".into(),
            resources: 1,
            chunks: 1,
            cellapp_bytes: 30,
            creates_execution_approval: false,
        };
        let mut error = DeliveryError::new("sync", "directory sync failed after install");
        error.delivered = true;
        error.durability_unknown = true;
        let result = result_value(&report, &[], Err(error));
        assert_eq!(result["status"], "failed");
        assert_eq!(result["build"]["status"], "completed");
        assert_eq!(result["delivery"]["error"]["delivered"], true);
        assert_eq!(result["retry_safe"], false);
        assert!(serde_json::to_vec(&result).unwrap().len() < 8192);
    }
    #[test]
    fn late_typed_source_denial_and_conflict_keep_their_original_codes() {
        for (code, wire) in [
            (
                cell_project::ProjectSessionErrorCode::PermissionDenied,
                "permission_denied",
            ),
            (
                cell_project::ProjectSessionErrorCode::RevisionConflict,
                "revision_conflict",
            ),
            (
                cell_project::ProjectSessionErrorCode::RecoveryRequired,
                "recovery_required",
            ),
            (
                cell_project::ProjectSessionErrorCode::Cancelled,
                "cancelled",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut candidate = stage(output(dir.path(), false), b"built package").unwrap();
            let error = candidate
                .install(|| {
                    Err(DeliveryCheckError::from_port(
                        cell_project::ProjectSessionPortError::new(
                            code,
                            "final source check",
                            "known typed source failure",
                        ),
                    ))
                })
                .unwrap_err();
            assert_eq!(error.code, wire);
            assert!(!error.delivered);
            assert!(!dir.path().join("app.cellapp").exists());
        }
    }
    #[test]
    fn output_shape_is_shared_across_raw_gui_and_cli_callers() {
        for path in [
            "relative.cellapp",
            "/tmp/not-a-runtime.txt",
            "/tmp/nul\0.cellapp",
        ] {
            assert!(
                NativeOutput {
                    path: path.into(),
                    overwrite: false
                }
                .validate()
                .is_err()
            );
        }
        let valid_path = std::env::temp_dir()
            .join("Valid.CELLAPP")
            .to_string_lossy()
            .into_owned();
        assert!(
            NativeOutput {
                path: valid_path,
                overwrite: false
            }
            .validate()
            .is_ok()
        );
    }
    #[test]
    fn cancellation_during_final_source_check_still_prevents_install() {
        let dir = tempfile::tempdir().unwrap();
        let context = cell_storage::OperationContext::default();
        let mut staged =
            stage_with_context(output(dir.path(), false), b"package", &context).unwrap();
        assert!(
            staged
                .install(|| {
                    context.cancellation.cancel();
                    Ok(())
                })
                .is_err()
        );
        assert!(!dir.path().join("app.cellapp").exists());
    }
    #[test]
    fn external_destination_rejects_project_and_symlink_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Demo.cell");
        std::fs::create_dir(&project).unwrap();
        assert!(stage(output(&project, false), b"bad").is_err());
        #[cfg(unix)]
        {
            let alias = dir.path().join("alias");
            std::os::unix::fs::symlink(&project, &alias).unwrap();
            assert!(stage(output(&alias, false), b"bad").is_err());
        }
    }
}

/// One bounded non-wire result of the original publication worker. No second
/// operation registry: the owning Host retains this until final delivery.
pub struct BuiltPublication {
    pub publication: cell_publish::build::RuntimePublication,
    pub staged: Result<Option<StagedFile>, DeliveryError>,
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn build_and_stage(
    session: &dyn cell_project::ProjectSessionPort,
    expected: cell_project::ProjectRevision,
    profile: crate::publication_service::PublicationProfile,
    output: Option<NativeOutput>,
    context: cell_storage::OperationContext,
) -> Result<BuiltPublication, String> {
    let mut publication =
        crate::publication_service::build_saved(session, expected, profile, context.clone())
            .await?;
    let staged = match output {
        Some(output) => stage_with_context(output, &publication.cellapp, &context).map(Some),
        None => Ok(None),
    };
    // Bytes have been consumed by the real pipeline and, for publish, staged to
    // disk. Keep only its original report/evidence in the completion queue.
    publication.cellapp = Vec::new();
    if staged.is_err() {
        return Ok(BuiltPublication {
            publication,
            staged,
        });
    }
    let staged = match verify_staged_source(session, &publication.source, &context).await {
        Ok(()) => staged,
        Err(error) => Err(error),
    };
    Ok(BuiltPublication {
        publication,
        staged,
    })
}

/// Recheck the original immutable saved Head after staging. Callers retain their
/// own stage guard while this bounded Busy wait runs; no payload write repeats.
#[cfg(not(target_arch = "wasm32"))]
pub async fn verify_staged_source(
    session: &dyn cell_project::ProjectSessionPort,
    source: &cell_publish::build::PublicationSourceEvidence,
    context: &cell_storage::OperationContext,
) -> Result<(), DeliveryError> {
    // Only the immutable verification may retry Busy. Retain this exact stage
    // and source throughout; never rebuild, recapture or repeat file writes.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let head = loop {
        let result = cell_project::retry_immutable_session_read(
            context,
            "verify original publication saved Head",
            || async {
                if std::time::Instant::now() >= deadline {
                    return Err(cell_project::ProjectSessionPortError::new(
                        cell_project::ProjectSessionErrorCode::Cancelled,
                        "verify original publication saved Head",
                        "original publication source-check deadline elapsed",
                    ));
                }
                source.verify_saved_head(session, context).await
            },
        )
        .await;
        if matches!(&result, Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy)
            && std::time::Instant::now() < deadline
        {
            continue;
        }
        break result;
    };
    head.map_err(|error| DeliveryError::from_source(crate::automation::BridgeError::from(error)))
}

/// Complete scalar stage proof. A successful build and failed delivery remain
/// visible together; known installed output is never reported as not written.
pub fn result_value(
    report: &cell_publish::build::PublicationReport,
    lints: &[cell_publish::lint::SemanticLintIssue],
    delivery: Result<Option<DeliveryReceipt>, DeliveryError>,
) -> serde_json::Value {
    use serde_json::json;
    match delivery {
        Ok(Some(receipt)) => {
            json!({"status":"completed","source_policy":"saved_published","build":{"status":"completed","report":report},"lints":lints,"delivery":{"status":"completed","receipt":receipt},"retry_safe":false})
        }
        Ok(None) => {
            json!({"status":"completed","source_policy":"saved_published","build":{"status":"completed","report":report},"lints":lints,"delivery":{"status":"not_requested"},"retry_safe":false})
        }
        Err(error) => {
            json!({"status":"failed","source_policy":"saved_published","build":{"status":"completed","report":report},"lints":lints,"delivery":{"status":"failed","error":error},"diagnostics":[{"code":error.code,"message":error.message}],"retry_safe":false})
        }
    }
}

/// Trusted one-invocation CurrentSaved adapter. It deliberately has no wire
/// variant, historical AuthorContext, receipt ledger, writer lease or retry loop.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_current_saved(
    session: &cell_project::ProjectSessionHandle,
    profile: crate::publication_service::PublicationProfile,
    output: Option<NativeOutput>,
) -> Result<serde_json::Value, crate::automation::BridgeError> {
    use crate::automation::BridgeError;
    if session.access_mode()? != cell_project::ProjectAccessMode::ReadOnly {
        return Err(BridgeError::new(
            "read_only",
            "CurrentSaved requires the formal ReadOnly Provider binding",
        ));
    }
    let snapshot = session.current_explorer_snapshot()?;
    let project = snapshot.project_id;
    if project != session.manifest().project_id {
        return Err(BridgeError::new(
            "instance_changed",
            "readonly Provider source identity changed",
        ));
    }
    let expected = cell_project::ProjectRevision::new(snapshot.generation);
    let cursor = session.author_cursor()?;
    let mut built = pollster::block_on(build_and_stage(
        session.as_ref(),
        expected,
        profile,
        output,
        cell_storage::OperationContext::default(),
    ))
    .map_err(|error| BridgeError::new("publication_validation_failed", error))?;
    let verify = || {
        let check = (|| -> Result<(), cell_project::ProjectSessionPortError> {
            if session.access_mode()? != cell_project::ProjectAccessMode::ReadOnly
                || session.manifest().project_id != project
                || session.current_explorer_snapshot()?.generation != expected.value()
                || session.author_cursor()? != cursor
            {
                return Err(cell_project::ProjectSessionPortError::new(
                    cell_project::ProjectSessionErrorCode::RevisionConflict,
                    "deliver CurrentSaved publication",
                    "original readonly source changed",
                ));
            }
            built.publication.source.verify_current(session.as_ref())
        })();
        check.map_err(DeliveryCheckError::from_port)
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let delivery = loop {
        let delivery = match &mut built.staged {
            Ok(Some(staged)) => staged.install(&verify).map(Some),
            Ok(None) => verify().map(|_| None).map_err(DeliveryError::from_check),
            Err(error) => Err(error.clone()),
        };
        // is_busy is possible only before any final filesystem action. This
        // drives the same retained candidate, never an uncertain write retry.
        if matches!(&delivery, Err(error) if error.is_busy())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(16));
            continue;
        }
        break delivery;
    };
    Ok(result_value(
        &built.publication.report,
        &built.publication.lints,
        delivery,
    ))
}
