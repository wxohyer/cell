//! Native resource exchange delivery. Large bytes never cross Automation's JSON boundary.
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
                .is_some_and(|extension| extension.eq_ignore_ascii_case("cellpack"))
        {
            return Err(DeliveryError::new(
                "destination",
                "output must be an absolute UTF-8 .cellpack file path within the 4096-byte budget",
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
            extension: "cellpack",
        },
        bytes,
        context,
    )
}

/// One original export and its optional owned temporary; payload never enters wire.
pub struct BuiltExchange {
    pub candidate: crate::resource_exchange_service::ResourceExchangeCandidate,
    pub staged: Result<Option<StagedFile>, DeliveryError>,
}
#[cfg(not(target_arch = "wasm32"))]
pub async fn build_and_stage(
    session: &dyn cell_project::ProjectSessionPort,
    selection: &[cell_project::ProjectEntryRef],
    expected: cell_project::ProjectRevision,
    source: crate::resource_exchange_service::ResourcePackageSource,
    output: Option<NativeOutput>,
    context: cell_storage::OperationContext,
) -> Result<BuiltExchange, cell_project::ProjectSessionPortError> {
    let mut candidate = crate::resource_exchange_service::export(
        session,
        selection,
        expected,
        source,
        context.clone(),
    )
    .await?;
    let staged = match output {
        Some(output) => stage_with_context(output, &candidate.bytes, &context).map(Some),
        None => Ok(None),
    };
    candidate.bytes = Vec::new();
    let staged = if staged.is_ok() {
        match verify_staged_source(session, &candidate.source, &context).await {
            Ok(()) => staged,
            Err(e) => Err(e),
        }
    } else {
        staged
    };
    Ok(BuiltExchange { candidate, staged })
}
#[cfg(not(target_arch = "wasm32"))]
pub async fn verify_staged_source(
    session: &dyn cell_project::ProjectSessionPort,
    source: &cell_project::ResourcePackageSourceEvidence,
    context: &cell_storage::OperationContext,
) -> Result<(), DeliveryError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let result = cell_project::retry_immutable_session_read(
            context,
            "verify original resource exchange",
            || async {
                if std::time::Instant::now() >= deadline {
                    return Err(cell_project::ProjectSessionPortError::new(
                        cell_project::ProjectSessionErrorCode::Cancelled,
                        "verify original resource exchange",
                        "source verification deadline elapsed",
                    ));
                }
                source.verify_fresh(session, context).await
            },
        )
        .await;
        if matches!(&result,Err(e) if e.code()==cell_project::ProjectSessionErrorCode::Busy)
            && std::time::Instant::now() < deadline
        {
            continue;
        }
        return result
            .map_err(|e| DeliveryError::from_source(crate::automation::BridgeError::from(e)));
    }
}
pub fn result_value(
    report: &crate::resource_exchange_service::ResourceExchangeReport,
    delivery: Result<Option<DeliveryReceipt>, DeliveryError>,
) -> serde_json::Value {
    match delivery {
        Ok(Some(receipt)) => {
            serde_json::json!({"status":"completed","export":{"status":"completed","report":report},"delivery":{"status":"completed","receipt":receipt},"retry_safe":false})
        }
        Ok(None) => {
            serde_json::json!({"status":"completed","export":{"status":"completed","report":report},"delivery":{"status":"not_requested"},"retry_safe":false})
        }
        Err(error) => {
            serde_json::json!({"status":"failed","export":{"status":"completed","report":report},"delivery":{"status":"failed","error":error},"diagnostics":[{"code":error.code,"message":error.message}],"retry_safe":false})
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub fn run_current_saved(
    session: &cell_project::ProjectSessionHandle,
    selection: &[cell_project::ProjectEntryRef],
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
    let cursor = session.author_cursor()?;
    let expected = cell_project::ProjectRevision::new(snapshot.generation);
    let mut built = pollster::block_on(build_and_stage(
        session.as_ref(),
        selection,
        expected,
        crate::resource_exchange_service::ResourcePackageSource::Saved,
        output,
        cell_storage::OperationContext::default(),
    ))?;
    let verify = || {
        let result = (|| {
            if session.access_mode()? != cell_project::ProjectAccessMode::ReadOnly
                || session.manifest().project_id != snapshot.project_id
                || session.current_explorer_snapshot()?.generation != expected.value()
                || session.author_cursor()? != cursor
            {
                return Err(cell_project::ProjectSessionPortError::new(
                    cell_project::ProjectSessionErrorCode::RevisionConflict,
                    "deliver CurrentSaved exchange",
                    "original readonly source changed",
                ));
            }
            built.candidate.source.verify_current(session.as_ref())
        })();
        result.map_err(DeliveryCheckError::from_port)
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let delivery = loop {
        let result = match &mut built.staged {
            Ok(Some(stage)) => stage.install(&verify).map(Some),
            Ok(None) => verify().map(|_| None).map_err(DeliveryError::from_check),
            Err(e) => Err(e.clone()),
        };
        if matches!(&result,Err(e) if e.is_busy()) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(16));
            continue;
        }
        break result;
    };
    Ok(result_value(&built.candidate.report, delivery))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn cellpack_shape_does_not_widen_cellapp_and_sequence_is_rejected() {
        assert!(
            serde_json::from_str::<NativeOutput>(r#"["/tmp/Resources.cellpack",false]"#).is_err()
        );
        assert!(
            serde_json::from_str::<NativeOutput>(
                r#"{"path":"/tmp/Resources.cellpack","overwrite":false,"extra":1}"#
            )
            .is_err()
        );
        let valid_cellpack = std::env::temp_dir()
            .join("Resources.cellpack")
            .to_string_lossy()
            .into_owned();
        assert!(
            NativeOutput {
                path: valid_cellpack,
                overwrite: false
            }
            .validate()
            .is_ok()
        );
        assert!(
            NativeOutput {
                path: "/tmp/Project.cellapp".into(),
                overwrite: false
            }
            .validate()
            .is_err()
        );
        assert!(
            crate::publication_delivery::NativeOutput {
                path: "/tmp/Resources.cellpack".into(),
                overwrite: false
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn cellpack_uses_shared_no_clobber_source_guard_and_busy_retention() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Resources.cellpack");
        std::fs::write(&path, b"original").unwrap();
        let output = NativeOutput {
            path: path.to_str().unwrap().into(),
            overwrite: false,
        };
        let mut stage = stage(output.clone(), b"candidate").unwrap();
        assert!(
            stage
                .install(|| Err(DeliveryCheckError::Busy))
                .unwrap_err()
                .is_busy()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert!(stage.install(|| Ok(())).is_err());
        let mut overwrite = stage_with_context(
            NativeOutput {
                overwrite: true,
                ..output
            },
            b"replacement",
            &cell_storage::OperationContext::default(),
        )
        .unwrap();
        assert!(
            overwrite
                .install(|| Err(DeliveryCheckError::SourceRejected {
                    code: "revision_conflict".into(),
                    message: "original source changed".into()
                }))
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert!(overwrite.install(|| Ok(())).unwrap().delivered);
        assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
    }
}
