//! Private external-file mechanics shared by the two fixed product wrappers.
use serde::Serialize;
use std::path::{Path, PathBuf};

pub struct NativeFileOutput {
    pub path: String,
    pub overwrite: bool,
    pub extension: &'static str,
}
impl NativeFileOutput {
    pub fn validate(&self) -> Result<(), DeliveryError> {
        let path = Path::new(&self.path);
        if self.path.is_empty()
            || self.path.len() > 4096
            || self.path.contains('\0')
            || !path.is_absolute()
            || path.file_name().is_none()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(self.extension))
        {
            return Err(DeliveryError::new(
                "destination",
                format!(
                    "output must be an absolute UTF-8 .{} file path within the 4096-byte budget",
                    self.extension
                ),
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub enum DeliveryCheckError {
    Busy,
    Rejected(String),
    SourceRejected { code: String, message: String },
}
impl DeliveryCheckError {
    pub fn from_port(error: cell_project::ProjectSessionPortError) -> Self {
        Self::from_bridge(crate::automation::BridgeError::from(error))
    }
    pub fn from_bridge(error: crate::automation::BridgeError) -> Self {
        if error.code == "busy" {
            Self::Busy
        } else {
            Self::SourceRejected {
                code: error.code,
                message: error.message,
            }
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct DeliveryError {
    pub code: String,
    pub stage: &'static str,
    pub message: String,
    pub delivered: bool,
    pub durability_unknown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt: Option<DeliveryReceipt>,
    #[serde(skip)]
    busy: bool,
}
impl DeliveryError {
    pub fn new(stage: &'static str, message: impl ToString) -> Self {
        Self {
            code: "publication_delivery_failed".into(),
            stage,
            message: message.to_string().chars().take(2048).collect(),
            delivered: false,
            durability_unknown: false,
            receipt: None,
            busy: false,
        }
    }
    pub fn from_source(error: crate::automation::BridgeError) -> Self {
        let mut result = Self::new("source", error.message);
        result.code = error.code;
        result
    }
    pub fn from_check(error: DeliveryCheckError) -> Self {
        match error {
            DeliveryCheckError::Busy => Self::busy(),
            DeliveryCheckError::Rejected(message) => Self::new("source", message),
            DeliveryCheckError::SourceRejected { code, message } => {
                Self::from_source(crate::automation::BridgeError::new(&code, message))
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn from_storage(error: cell_storage::StorageError) -> Self {
        let code = match &error {
            cell_storage::StorageError::Cancelled => "cancelled",
            cell_storage::StorageError::BudgetExceeded { .. }
            | cell_storage::StorageError::SizeLimitExceeded { .. } => "budget_exceeded",
            _ => "publication_delivery_failed",
        };
        let mut result = Self::new("stage", error);
        result.code = code.into();
        result
    }
    pub fn is_busy(&self) -> bool {
        self.busy
    }
    pub fn busy() -> Self {
        let mut error = Self::new("source", "original source is temporarily busy");
        error.busy = true;
        error
    }
}
impl std::fmt::Display for DeliveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.stage, self.message)
    }
}
impl std::error::Error for DeliveryError {}

#[derive(Clone, Debug, Serialize)]
pub struct DeliveryReceipt {
    pub output: String,
    pub bytes: u64,
    pub sha256: db::BlobId,
    pub delivered: bool,
}

/// One owned staging file. A caller must retain it while a final source check is Busy.
/// Dropping a rejected candidate removes its temporary file; no destination is installed.
pub struct StagedFile {
    // The Web wrapper has no filesystem staging constructor.
    #[cfg(target_arch = "wasm32")]
    _unavailable_on_web: core::convert::Infallible,
    #[cfg(not(target_arch = "wasm32"))]
    output: NativeFileOutput,
    #[cfg(not(target_arch = "wasm32"))]
    destination: PathBuf,
    pub temporary: Option<PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    bytes: u64,
    #[cfg(not(target_arch = "wasm32"))]
    sha256: db::BlobId,
    #[cfg(not(target_arch = "wasm32"))]
    delivered: bool,
    #[cfg(not(target_arch = "wasm32"))]
    context: cell_storage::OperationContext,
}
impl Drop for StagedFile {
    fn drop(&mut self) {
        if let Some(path) = self.temporary.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn project_path(path: &Path) -> bool {
    path.ancestors().any(|p| {
        p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cell"))
    })
}
#[cfg(not(target_arch = "wasm32"))]
fn destination(output: &NativeFileOutput) -> Result<PathBuf, DeliveryError> {
    output.validate()?;
    let path = Path::new(&output.path);
    let parent = path
        .parent()
        .ok_or_else(|| DeliveryError::new("destination", "output parent is missing"))?
        .canonicalize()
        .map_err(|e| DeliveryError::new("destination", e))?;
    if parent.to_str().is_none() || project_path(&parent) {
        return Err(DeliveryError::new(
            "destination",
            "publication output must be outside .cell projects with a UTF-8 parent",
        ));
    }
    if let Ok(target) = path.canonicalize() {
        if project_path(&target) || target.is_dir() {
            return Err(DeliveryError::new(
                "destination",
                "publication output resolves into a .cell project or directory",
            ));
        }
    }
    Ok(parent.join(path.file_name().expect("validated filename")))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn stage_with_context(
    output: NativeFileOutput,
    bytes: &[u8],
    context: &cell_storage::OperationContext,
) -> Result<StagedFile, DeliveryError> {
    use std::io::Write;
    context
        .check(bytes.len() as u64)
        .map_err(DeliveryError::from_storage)?;
    let destination = destination(&output)?;
    let temporary =
        destination.with_file_name(format!(".cell-publication-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| DeliveryError::new("stage", e))?;
    let mut staged = StagedFile {
        output,
        destination,
        temporary: Some(temporary.clone()),
        bytes: bytes.len() as u64,
        sha256: db::BlobId::for_bytes(bytes),
        delivered: false,
        context: context.clone(),
    };
    for chunk in bytes.chunks(64 * 1024) {
        context
            .check(bytes.len() as u64)
            .map_err(DeliveryError::from_storage)?;
        file.write_all(chunk)
            .map_err(|e| DeliveryError::new("stage", e))?;
    }
    context.check(0).map_err(DeliveryError::from_storage)?;
    file.sync_all()
        .map_err(|e| DeliveryError::new("stage", e))?;
    context.check(0).map_err(DeliveryError::from_storage)?;
    // Keep cleanup ownership in the returned guard after the file descriptor closes.
    staged.temporary = Some(temporary);
    Ok(staged)
}
impl StagedFile {
    #[cfg(not(target_arch = "wasm32"))]
    fn receipt(&self) -> DeliveryReceipt {
        DeliveryReceipt {
            output: self.output.path.clone(),
            bytes: self.bytes,
            sha256: self.sha256,
            delivered: self.delivered,
        }
    }
    /// The callback and install are synchronous: a Host must call this at its safe
    /// point, never put a checked candidate back on a worker before installation.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn install(
        &mut self,
        verify: impl FnOnce() -> Result<(), DeliveryCheckError>,
    ) -> Result<DeliveryReceipt, DeliveryError> {
        if self.delivered {
            let mut error = DeliveryError::new(
                "install",
                "candidate has already been delivered; do not replay",
            );
            error.delivered = true;
            error.receipt = Some(self.receipt());
            return Err(error);
        }
        self.context.check(0).map_err(DeliveryError::from_storage)?;
        match verify() {
            Ok(()) => (),
            Err(DeliveryCheckError::Busy) => {
                let mut error = DeliveryError::new("source", "original source is temporarily busy");
                error.busy = true;
                return Err(error);
            }
            Err(error) => return Err(DeliveryError::from_check(error)),
        }
        // Revalidate the anchored external destination. No-clobber is enforced by
        // hard_link itself, not by a racy exists() check followed by replacement.
        if destination(&self.output)? != self.destination {
            return Err(DeliveryError::new(
                "destination",
                "output parent binding changed",
            ));
        }
        self.context.check(0).map_err(DeliveryError::from_storage)?;
        let temporary = self
            .temporary
            .as_ref()
            .expect("undelivered stage owns temporary");
        if self.output.overwrite {
            std::fs::rename(temporary, &self.destination)
        } else {
            std::fs::hard_link(temporary, &self.destination)
        }
        .map_err(|e| {
            if !self.output.overwrite && e.kind() == std::io::ErrorKind::AlreadyExists {
                DeliveryError::new(
                    "install",
                    format!(
                        "{e} (destination already exists; pass `--overwrite` or `overwrite: true` to replace)"
                    ),
                )
            } else {
                DeliveryError::new("install", e)
            }
        })?;
        self.delivered = true;
        if self.output.overwrite {
            self.temporary = None;
        }
        if let Some(path) = self.temporary.as_ref() {
            if let Err(error) = std::fs::remove_file(path) {
                let mut result = DeliveryError::new("cleanup", error);
                result.delivered = true;
                result.receipt = Some(self.receipt());
                return Err(result);
            }
            self.temporary = None;
        }
        #[cfg(unix)]
        if let Err(error) = std::fs::File::open(self.destination.parent().expect("output parent"))
            .and_then(|file| file.sync_all())
        {
            let mut result = DeliveryError::new("sync", error);
            result.delivered = true;
            result.durability_unknown = true;
            result.receipt = Some(self.receipt());
            return Err(result);
        }
        Ok(self.receipt())
    }
}
