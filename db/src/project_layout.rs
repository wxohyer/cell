use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{AssetId, ProjectId};

pub const PROJECT_FORMAT: &str = "cell-project-refs";
pub const PROJECT_FORMAT_VERSION: u32 = 4;

/// Sole on-disk project bootstrap. Settings live in the HEAD-selected CAS graph.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectBootstrap {
    pub format: String,
    pub version: u32,
    pub project: ProjectId,
}
impl ProjectBootstrap {
    pub fn new(project: ProjectId) -> Self {
        Self {
            format: PROJECT_FORMAT.into(),
            version: PROJECT_FORMAT_VERSION,
            project,
        }
    }
    pub fn validate(&self) -> Result<(), ProjectLayoutError> {
        if self.format != PROJECT_FORMAT || self.version != PROJECT_FORMAT_VERSION {
            return Err(ProjectLayoutError::UnsupportedFormat(format!(
                "{}/{}",
                self.format, self.version
            )));
        }
        Ok(())
    }
}

pub const WORKSPACE_EXTENSION: &str = "cell";
pub const ARCHIVE_EXTENSION: &str = "cellarchive";
pub const PACKAGE_EXTENSION: &str = "cellpack";

const MANIFEST_FILE: &str = "project.json";
const CONTENT_DIRECTORY: &str = "Content";
const INTERNAL_DIRECTORY: &str = ".cell";
#[cfg(not(target_arch = "wasm32"))]
const REQUIRED_CONTENT_DIRECTORIES: &[&str] = &[
    "UI",
    "Blueprints",
    "Documents",
    "Scenes",
    "Assets/Images",
    "Assets/Fonts",
    "Assets/Models",
    "Assets/Materials",
    "Assets/Audio",
];
#[cfg(not(target_arch = "wasm32"))]
const REQUIRED_INTERNAL_DIRECTORIES: &[&str] = &["objects", "refs", "journal"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectContainerKind {
    WorkspaceDirectory,
    EditableArchive,
    PublishedPackage,
}

impl ProjectContainerKind {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::WorkspaceDirectory => WORKSPACE_EXTENSION,
            Self::EditableArchive => ARCHIVE_EXTENSION,
            Self::PublishedPackage => PACKAGE_EXTENSION,
        }
    }

    pub const fn supports_in_place_editing(self) -> bool {
        matches!(self, Self::WorkspaceDirectory)
    }

    pub const fn preserves_editable_source(self) -> bool {
        !matches!(self, Self::PublishedPackage)
    }

    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        match path.as_ref().extension().and_then(|value| value.to_str()) {
            Some(WORKSPACE_EXTENSION) => Some(Self::WorkspaceDirectory),
            Some(ARCHIVE_EXTENSION) => Some(Self::EditableArchive),
            Some(PACKAGE_EXTENSION) => Some(Self::PublishedPackage),
            _ => None,
        }
    }
}

/// First explicitly migrated envelope; content and history codecs stay unchanged.
pub const PROJECT_CAPABILITY_FORMAT_VERSION: u32 = 2;
pub const UI_AUTHOR_DELTA_CAPABILITY: &str = "cell.project.ui-author-delta.v1";

/// Supported capability sets are deliberately closed. Future phases extend this
/// registry rather than treating an unfamiliar requirement as optional metadata.
pub fn validate_envelope_capabilities(
    version: u32,
    capabilities: Option<&[String]>,
) -> Result<(), String> {
    match (version, capabilities) {
        (PROJECT_FORMAT_VERSION, None) => Ok(()),
        (PROJECT_FORMAT_VERSION, Some(_)) => {
            Err("reference baseline v4 has no capability envelope".into())
        }
        (1, None) => Ok(()),
        (PROJECT_CAPABILITY_FORMAT_VERSION, Some(values))
            if values.len() == 1 && values[0] == UI_AUTHOR_DELTA_CAPABILITY =>
        {
            Ok(())
        }
        (1, Some(_)) => Err("legacy envelope cannot require capabilities".into()),
        (PROJECT_CAPABILITY_FORMAT_VERSION, None) => {
            Err("required_capabilities is mandatory for envelope v2".into())
        }
        (PROJECT_CAPABILITY_FORMAT_VERSION, Some(_)) => {
            Err("unknown, duplicate, unsorted or incomplete required capabilities".into())
        }
        _ => Err("unsupported project envelope version".into()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub format: String,
    pub format_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_capabilities: Option<Vec<String>>,
    pub project_id: ProjectId,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub version: String,
    #[serde(default = "crate::project_settings::default_project_icon")]
    pub icon: String,
    /// Enables path tracing in project model previews. Missing on older projects means off.
    #[serde(default)]
    pub raytracing_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub entrypoints: BTreeMap<String, AssetId>,
    /// Opaque extension data is round-tripped; settings commands never interpret it.
    #[serde(default, flatten)]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl ProjectManifest {
    pub fn new(project_id: ProjectId, name: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            format: PROJECT_FORMAT.to_owned(),
            format_version: PROJECT_FORMAT_VERSION,
            required_capabilities: None,
            project_id,
            name: name.into(),
            author: String::new(),
            description: String::new(),
            version: String::new(),
            icon: crate::project_settings::default_project_icon(),
            raytracing_enabled: false,
            created_at: now,
            updated_at: now,
            entrypoints: BTreeMap::new(),
            extensions: BTreeMap::new(),
        }
    }

    pub fn set_entrypoint(&mut self, role: impl Into<String>, asset_id: AssetId) {
        self.entrypoints.insert(role.into(), asset_id);
        self.updated_at = Utc::now();
    }

    pub fn settings(&self) -> crate::ProjectSettings {
        crate::ProjectSettings {
            name: self.name.clone(),
            author: self.author.clone(),
            description: self.description.clone(),
            version: self.version.clone(),
            icon: self.icon.clone(),
            raytracing_enabled: self.raytracing_enabled,
            main: self.entrypoints.get("main").copied(),
        }
    }

    pub fn apply_settings(&mut self, settings: &crate::ProjectSettings) {
        self.name.clone_from(&settings.name);
        self.author.clone_from(&settings.author);
        self.description.clone_from(&settings.description);
        self.version.clone_from(&settings.version);
        self.icon.clone_from(&settings.icon);
        self.raytracing_enabled = settings.raytracing_enabled;
        match settings.main {
            Some(asset) => {
                self.entrypoints.insert("main".into(), asset);
            }
            None => {
                self.entrypoints.remove("main");
            }
        }
    }

    pub fn validate(&self) -> Result<(), ProjectLayoutError> {
        self.settings()
            .validate()
            .map_err(ProjectLayoutError::InvalidManifest)?;
        if self.format != PROJECT_FORMAT {
            return Err(ProjectLayoutError::UnsupportedFormat(self.format.clone()));
        }
        if self.format_version != PROJECT_FORMAT_VERSION {
            return Err(ProjectLayoutError::UnsupportedVersion {
                expected: PROJECT_FORMAT_VERSION,
                actual: self.format_version,
            });
        }
        validate_envelope_capabilities(self.format_version, self.required_capabilities.as_deref())
            .map_err(ProjectLayoutError::InvalidManifest)?;
        if self.name.trim().is_empty() {
            return Err(ProjectLayoutError::InvalidManifest(
                "project name cannot be empty".to_owned(),
            ));
        }
        if self
            .entrypoints
            .keys()
            .any(|role| !is_valid_entrypoint_role(role))
        {
            return Err(ProjectLayoutError::InvalidManifest(
                "entrypoint roles must use non-empty letters, digits, `-`, `_`, or `.`".to_owned(),
            ));
        }
        if self.extensions.keys().any(|key| {
            matches!(
                key.as_str(),
                "format"
                    | "format_version"
                    | "required_capabilities"
                    | "project_id"
                    | "name"
                    | "author"
                    | "description"
                    | "version"
                    | "icon"
                    | "created_at"
                    | "updated_at"
                    | "entrypoints"
            )
        }) {
            return Err(ProjectLayoutError::InvalidManifest(
                "extension shadows a reserved manifest field".into(),
            ));
        }
        Ok(())
    }
}

fn is_valid_entrypoint_role(role: &str) -> bool {
    !role.is_empty()
        && role.len() <= 128
        && role
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_' | b'.'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectLayout {
    root: PathBuf,
}

impl ProjectLayout {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, ProjectLayoutError> {
        let root = root.into();
        validate_workspace_path(&root)?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(MANIFEST_FILE)
    }

    pub fn content_root(&self) -> PathBuf {
        self.root.join(CONTENT_DIRECTORY)
    }

    pub fn ui_root(&self) -> PathBuf {
        self.content_root().join("UI")
    }

    pub fn blueprints_root(&self) -> PathBuf {
        self.content_root().join("Blueprints")
    }

    pub fn documents_root(&self) -> PathBuf {
        self.content_root().join("Documents")
    }

    pub fn scenes_root(&self) -> PathBuf {
        self.content_root().join("Scenes")
    }

    /// Root to mount as `project://` for `ResourceRepository`.
    pub fn resource_storage_root(&self) -> PathBuf {
        self.root.join(INTERNAL_DIRECTORY)
    }

    pub fn catalog_path(&self) -> PathBuf {
        self.resource_storage_root().join("catalog.json")
    }

    pub fn objects_root(&self) -> PathBuf {
        self.resource_storage_root().join("objects")
    }
}

#[derive(Clone, Debug)]
#[cfg(not(target_arch = "wasm32"))]
pub struct ProjectWorkspace {
    layout: ProjectLayout,
    manifest: ProjectManifest,
}

/// An unpublished workspace assembled beside its final destination.
///
/// Dropping this value removes the staging directory. `publish` is the only
/// operation that makes the workspace visible at its final `.cell` path.
#[cfg(not(target_arch = "wasm32"))]
pub struct StagedProjectWorkspace {
    destination: ProjectLayout,
    staged_layout: ProjectLayout,
    manifest: ProjectManifest,
    directory: tempfile::TempDir,
}

#[cfg(not(target_arch = "wasm32"))]
impl ProjectWorkspace {
    /// Creates a new editable workspace without overwriting an existing path.
    ///
    /// The directory is assembled beside the destination and renamed into place,
    /// so callers never observe a partially initialized project.
    pub fn create(
        root: impl Into<PathBuf>,
        manifest: ProjectManifest,
    ) -> Result<Self, ProjectLayoutError> {
        Self::stage(root, manifest)?.publish()
    }

    /// Builds the complete workspace topology without publishing the final
    /// path. Higher layers can initialize and validate their repositories in
    /// this staging root before committing it atomically.
    pub fn stage(
        root: impl Into<PathBuf>,
        manifest: ProjectManifest,
    ) -> Result<StagedProjectWorkspace, ProjectLayoutError> {
        manifest.validate()?;
        let destination = ProjectLayout::new(root)?;
        if destination.root().exists() {
            return Err(ProjectLayoutError::AlreadyExists(
                destination.root().to_owned(),
            ));
        }

        let parent = non_empty_parent(destination.root());
        fs::create_dir_all(parent)?;
        let directory = tempfile::Builder::new()
            .prefix(".cell-project-")
            .tempdir_in(parent)?;
        materialize(directory.path(), &manifest)?;
        let staged_layout = ProjectLayout {
            root: directory.path().to_owned(),
        };

        Ok(StagedProjectWorkspace {
            destination,
            staged_layout,
            manifest,
            directory,
        })
    }

    pub fn open(root: impl Into<PathBuf>) -> Result<Self, ProjectLayoutError> {
        Self::open_current(root)
    }

    fn open_current(root: impl Into<PathBuf>) -> Result<Self, ProjectLayoutError> {
        Self::open_with_manifest_reader(root, |path| {
            fs::read(path).map_err(ProjectLayoutError::from)
        })
    }

    /// Reuse the same topology, format and Manifest validation with a caller's
    /// raw byte reader. The callback does not replace project authority and does
    /// not certify the allocations made by Serde or Manifest validation.
    /// No limit is inferred from project-settings readers on a different path.
    pub fn open_with_manifest_reader(
        root: impl Into<PathBuf>,
        reader: impl FnMut(&Path) -> Result<Vec<u8>, ProjectLayoutError>,
    ) -> Result<Self, ProjectLayoutError> {
        let layout = ProjectLayout::new(root)?;
        Self::open_layout_with_manifest_reader(layout, reader)
    }

    /// Open an existing retained creation directory without taking cleanup
    /// ownership. This validates location and bootstrap identity only; the
    /// owning Project must separately verify its original publication plan.
    pub fn open_retained_creation(
        root: impl Into<PathBuf>,
        destination: &Path,
        expected: ProjectId,
    ) -> Result<Self, ProjectLayoutError> {
        let root = root.into();
        validate_workspace_path(destination)?;
        let staging_name = root.file_name().and_then(|name| name.to_str());
        if !staging_name.is_some_and(|name| name.starts_with(".cell-project-") && name.len() > 14)
            || fs::canonicalize(non_empty_parent(&root))?
                != fs::canonicalize(non_empty_parent(destination))?
        {
            return Err(ProjectLayoutError::InvalidWorkspacePath(root));
        }
        Self::open_creation_layout(ProjectLayout { root }, expected)
    }

    /// Validate a published creation target using the same bounded identity
    /// view as retained staging, without trusting locator-supplied identity.
    pub fn open_creation_target(
        root: impl Into<PathBuf>,
        expected: ProjectId,
    ) -> Result<Self, ProjectLayoutError> {
        Self::open_creation_layout(ProjectLayout::new(root)?, expected)
    }

    fn open_creation_layout(
        layout: ProjectLayout,
        expected: ProjectId,
    ) -> Result<Self, ProjectLayoutError> {
        let metadata = fs::symlink_metadata(layout.root())?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(ProjectLayoutError::ExpectedDirectory(
                layout.root().to_owned(),
            ));
        }
        // A retained locator must not redirect the bootstrap or publication
        // directories outside the candidate through a substituted symlink.
        let mut paths = vec![
            layout.manifest_path(),
            layout.content_root(),
            layout.resource_storage_root(),
        ];
        paths.extend(
            REQUIRED_CONTENT_DIRECTORIES
                .iter()
                .map(|path| layout.content_root().join(path)),
        );
        paths.extend(
            REQUIRED_INTERNAL_DIRECTORIES
                .iter()
                .map(|path| layout.resource_storage_root().join(path)),
        );
        for path in paths {
            if fs::symlink_metadata(&path)?.file_type().is_symlink() {
                return Err(ProjectLayoutError::InvalidWorkspacePath(path));
            }
        }
        let workspace = Self::open_layout_with_manifest_reader(layout, |path| {
            use std::io::Read;
            let file = fs::File::open(path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() || metadata.len() > 64 * 1024 {
                return Err(ProjectLayoutError::InvalidManifest(
                    "retained bootstrap size/type".into(),
                ));
            }
            // The original bootstrap bound is checked before allocation, then
            // the shared decoder rechecks actual length and canonical bytes.
            let mut bytes = Vec::with_capacity(metadata.len() as usize);
            file.take(64 * 1024 + 1).read_to_end(&mut bytes)?;
            Ok(bytes)
        })?;
        if workspace.manifest.project_id != expected {
            return Err(ProjectLayoutError::InvalidManifest(
                "retained creation project identity".into(),
            ));
        }
        Ok(workspace)
    }

    /// Publish a verified retained creation without ever owning its cleanup.
    /// Project must keep its actual writer capability across this operation.
    /// In particular, an error must not delete either directory.
    pub fn publish_retained_creation(self, destination: &Path) -> Result<Self, ProjectLayoutError> {
        let checked = Self::open_retained_creation(
            self.layout.root().to_owned(),
            destination,
            self.manifest.project_id,
        )?;
        let target = ProjectLayout::new(destination.to_owned())?;
        if fs::symlink_metadata(destination).is_ok() {
            return Err(ProjectLayoutError::AlreadyExists(destination.to_owned()));
        }
        let uncertain = |phase, rename_confirmed, error| ProjectLayoutError::PublicationUncertain {
            phase,
            rename_confirmed,
            retained: if rename_confirmed {
                destination.to_owned()
            } else {
                checked.layout.root().to_owned()
            },
            destination: destination.to_owned(),
            error: Box::new(error),
        };
        sync_workspace(&checked.layout)
            .map_err(|error| uncertain(WorkspacePublicationPhase::StagingSync, false, error))?;
        publish_directory(checked.layout.root(), destination).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                ProjectLayoutError::AlreadyExists(destination.to_owned())
            } else {
                uncertain(WorkspacePublicationPhase::Rename, false, error.into())
            }
        })?;
        sync_parent(destination)
            .map_err(|error| uncertain(WorkspacePublicationPhase::ParentSync, true, error))?;
        Ok(Self {
            layout: target,
            manifest: checked.manifest,
        })
    }

    /// Re-ACK only the containing directory barrier after a validated creation
    /// rename. Existence alone is never an acknowledgement of that barrier.
    pub fn sync_creation_parent(&self) -> Result<(), ProjectLayoutError> {
        sync_parent(self.layout.root())
    }

    fn open_layout_with_manifest_reader(
        layout: ProjectLayout,
        mut reader: impl FnMut(&Path) -> Result<Vec<u8>, ProjectLayoutError>,
    ) -> Result<Self, ProjectLayoutError> {
        if !layout.root().is_dir() {
            return Err(ProjectLayoutError::MissingRequiredPath(
                layout.root().to_owned(),
            ));
        }

        require_file(&layout.manifest_path())?;
        require_directory(&layout.content_root())?;
        require_directory(&layout.resource_storage_root())?;
        for relative in REQUIRED_CONTENT_DIRECTORIES {
            require_directory(&layout.content_root().join(relative))?;
        }
        for relative in REQUIRED_INTERNAL_DIRECTORIES {
            require_directory(&layout.resource_storage_root().join(relative))?;
        }

        let bytes = reader(&layout.manifest_path())?;
        if bytes.len() > 64 * 1024 {
            return Err(ProjectLayoutError::Io(std::io::Error::other(
                "project bootstrap exceeds budget",
            )));
        }
        let bootstrap: ProjectBootstrap = serde_json::from_slice(&bytes)?;
        bootstrap.validate()?;
        if serde_json::to_vec(&bootstrap)? != bytes {
            return Err(ProjectLayoutError::Io(std::io::Error::other(
                "project bootstrap is not canonical",
            )));
        }
        // A layout view carries identity only. Project loads actual settings from
        // the same validated HEAD before exposing a Session to the Host.
        let manifest = ProjectManifest::new(bootstrap.project, "Project");
        Ok(Self { layout, manifest })
    }

    pub fn layout(&self) -> &ProjectLayout {
        &self.layout
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl StagedProjectWorkspace {
    pub fn layout(&self) -> &ProjectLayout {
        &self.staged_layout
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    /// Retain an unresolved creation directory for exact outcome reconciliation.
    /// Never discard an Intent/candidate merely because its caller lost an ACK.
    /// Preserve even when the creation guard still has strong owners. This
    /// only changes cleanup ownership; it does not publish or claim success.
    pub fn preserve_on_drop(&mut self) -> PathBuf {
        self.directory.disable_cleanup(true);
        self.directory.path().to_owned()
    }

    pub fn preserve(self) -> PathBuf {
        self.directory.keep()
    }

    pub fn publish(self) -> Result<ProjectWorkspace, ProjectLayoutError> {
        let mut this = self;
        if this.destination.root().exists() {
            let retained = this.preserve_on_drop();
            let destination = this.destination.root().to_owned();
            return Err(ProjectLayoutError::PublicationUncertain {
                phase: WorkspacePublicationPhase::Rename,
                rename_confirmed: false,
                retained,
                destination: destination.clone(),
                error: Box::new(ProjectLayoutError::AlreadyExists(destination)),
            });
        }
        if let Err(error) = sync_workspace(&this.staged_layout) {
            let retained = this.preserve_on_drop();
            return Err(ProjectLayoutError::PublicationUncertain {
                phase: WorkspacePublicationPhase::StagingSync,
                rename_confirmed: false,
                retained,
                destination: this.destination.root().to_owned(),
                error: Box::new(error),
            });
        }
        if let Err(error) = publish_directory(this.directory.path(), this.destination.root()) {
            let retained = this.preserve_on_drop();
            let error = if error.kind() == std::io::ErrorKind::AlreadyExists {
                ProjectLayoutError::AlreadyExists(this.destination.root().to_owned())
            } else {
                error.into()
            };
            return Err(ProjectLayoutError::PublicationUncertain {
                phase: WorkspacePublicationPhase::Rename,
                rename_confirmed: false,
                retained,
                destination: this.destination.root().to_owned(),
                error: Box::new(error),
            });
        }
        if let Err(error) = sync_parent(this.destination.root()) {
            // The rename returned success; no root.exists heuristic converts
            // an unacknowledged parent barrier into Created.
            this.directory.disable_cleanup(true);
            return Err(ProjectLayoutError::PublicationUncertain {
                phase: WorkspacePublicationPhase::ParentSync,
                rename_confirmed: true,
                retained: this.destination.root().to_owned(),
                destination: this.destination.root().to_owned(),
                error: Box::new(error),
            });
        }
        Ok(ProjectWorkspace {
            layout: this.destination,
            manifest: this.manifest,
        })
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn publish_directory(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // Both APIs atomically refuse an existing destination, including an empty
    // directory created after validation by a concurrent creator.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn publish_directory(from: &Path, to: &Path) -> std::io::Result<()> {
    // Windows directory rename refuses an existing destination.
    fs::rename(from, to)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "linux",
    windows,
    target_arch = "wasm32"
)))]
fn publish_directory(_from: &Path, _to: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "atomic directory publication is unavailable on this platform",
    ))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspacePublicationPhase {
    StagingSync,
    Rename,
    ParentSync,
}

#[derive(Debug, Error)]
pub enum ProjectLayoutError {
    #[error(
        "workspace publication requires reconciliation ({phase:?}, rename confirmed={rename_confirmed}): {error}"
    )]
    PublicationUncertain {
        phase: WorkspacePublicationPhase,
        rename_confirmed: bool,
        retained: PathBuf,
        destination: PathBuf,
        error: Box<ProjectLayoutError>,
    },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("project manifest JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("editable project workspace must end with `.{WORKSPACE_EXTENSION}`: {0:?}")]
    InvalidWorkspacePath(PathBuf),
    #[error("project path already exists and will not be overwritten: {0:?}")]
    AlreadyExists(PathBuf),
    #[error("required project path is missing: {0:?}")]
    MissingRequiredPath(PathBuf),
    #[error("required project directory is not a directory: {0:?}")]
    ExpectedDirectory(PathBuf),
    #[error("unsupported project format: {0}")]
    UnsupportedFormat(String),
    #[error("unsupported project format version {actual}; expected {expected}")]
    UnsupportedVersion { expected: u32, actual: u32 },
    #[error("invalid project manifest: {0}")]
    InvalidManifest(String),
}

fn validate_workspace_path(path: &Path) -> Result<(), ProjectLayoutError> {
    let has_name = path.file_stem().is_some_and(|name| !name.is_empty());
    let has_extension = path
        .extension()
        .is_some_and(|extension| extension == WORKSPACE_EXTENSION);
    if has_name && has_extension {
        Ok(())
    } else {
        Err(ProjectLayoutError::InvalidWorkspacePath(path.to_owned()))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn non_empty_parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

#[cfg(not(target_arch = "wasm32"))]
fn materialize(root: &Path, manifest: &ProjectManifest) -> Result<(), ProjectLayoutError> {
    let content = root.join(CONTENT_DIRECTORY);
    let internal = root.join(INTERNAL_DIRECTORY);
    for relative in REQUIRED_CONTENT_DIRECTORIES {
        fs::create_dir_all(content.join(relative))?;
    }
    for relative in REQUIRED_INTERNAL_DIRECTORIES {
        fs::create_dir_all(internal.join(relative))?;
    }

    let json = serde_json::to_vec(&ProjectBootstrap::new(manifest.project_id))?;
    fs::write(root.join(MANIFEST_FILE), json)?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn sync_workspace(layout: &ProjectLayout) -> Result<(), ProjectLayoutError> {
    // Windows FlushFileBuffers requires write access. File::open creates a
    // read-only handle, even for the manifest we just wrote while staging.
    fs::OpenOptions::new()
        .write(true)
        .open(layout.manifest_path())?
        .sync_all()?;
    #[cfg(unix)]
    {
        fs::File::open(layout.content_root())?.sync_all()?;
        fs::File::open(layout.resource_storage_root())?.sync_all()?;
        fs::File::open(layout.root())?.sync_all()?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn sync_parent(path: &Path) -> Result<(), ProjectLayoutError> {
    #[cfg(unix)]
    fs::File::open(non_empty_parent(path))?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn require_file(path: &Path) -> Result<(), ProjectLayoutError> {
    if path.is_file() {
        Ok(())
    } else {
        Err(ProjectLayoutError::MissingRequiredPath(path.to_owned()))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn require_directory(path: &Path) -> Result<(), ProjectLayoutError> {
    if path.is_dir() {
        Ok(())
    } else if path.exists() {
        Err(ProjectLayoutError::ExpectedDirectory(path.to_owned()))
    } else {
        Err(ProjectLayoutError::MissingRequiredPath(path.to_owned()))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    use super::*;

    fn manifest() -> ProjectManifest {
        let mut generator = SequenceIdGenerator::default();
        ProjectManifest::new(generator.generate(), "Topology Lab")
    }

    // 固定wire字段与顺序的独立oracle，不调用被测bootstrap serializer。
    fn canonical_bootstrap_bytes(project: ProjectId) -> Vec<u8> {
        format!(r#"{{"format":"cell-project-refs","version":4,"project":"{project}"}}"#)
            .into_bytes()
    }

    fn assert_bootstrap(bytes: &[u8], project: ProjectId) {
        assert_eq!(bytes, canonical_bootstrap_bytes(project));
        let fields: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        let object = fields.as_object().unwrap();
        assert_eq!(object.len(), 3);
        let mut keys = object.keys().map(String::as_str).collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(keys, vec!["format", "project", "version"]);
        assert_eq!(object["format"], "cell-project-refs");
        assert_eq!(object["version"], 4);
        assert_eq!(object["project"], project.to_string());
    }

    fn assert_identity(view: &ProjectManifest, project: ProjectId) {
        assert_eq!(view.project_id, project);
        assert_eq!(view.format, "cell-project-refs");
        assert_eq!(view.format_version, 4);
        assert_eq!(view.required_capabilities, None);
    }

    #[test]
    fn reference_v4_bootstrap_and_manifest_round_trip() {
        let mut expected = manifest();
        let mut generator = SequenceIdGenerator::new(10);
        expected.set_entrypoint("main", generator.generate());
        expected.extensions.insert(
            "vendor.note".into(),
            serde_json::json!({ "source": "round-trip" }),
        );
        assert_eq!(PROJECT_FORMAT_VERSION, 4);
        assert_identity(&expected, expected.project_id);
        expected.validate().unwrap();
        let manifest_bytes = serde_json::to_vec(&expected).unwrap();
        let manifest_wire: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
        assert_eq!(manifest_wire["format_version"], 4);
        assert!(manifest_wire.get("required_capabilities").is_none());
        let decoded: ProjectManifest = serde_json::from_slice(&manifest_bytes).unwrap();
        decoded.validate().unwrap();
        assert_eq!(decoded, expected);

        let bootstrap = ProjectBootstrap::new(expected.project_id);
        bootstrap.validate().unwrap();
        let bootstrap_bytes = serde_json::to_vec(&bootstrap).unwrap();
        assert_bootstrap(&bootstrap_bytes, expected.project_id);
        let decoded: ProjectBootstrap = serde_json::from_slice(&bootstrap_bytes).unwrap();
        decoded.validate().unwrap();
        assert_eq!(decoded, bootstrap);
    }

    #[test]
    fn reference_v3_manifest_is_rejected_before_workspace_creation() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("OldReference.cell");
        let mut wire = serde_json::to_value(manifest()).unwrap();
        wire["format_version"] = serde_json::json!(3);
        let old: ProjectManifest = serde_json::from_value(wire).unwrap();
        assert!(matches!(
            ProjectWorkspace::create(&root, old),
            Err(ProjectLayoutError::UnsupportedVersion {
                expected: 4,
                actual: 3
            })
        ));
        assert!(!root.exists());
        assert_eq!(fs::read_dir(temporary.path()).unwrap().count(), 0);
        assert!(validate_envelope_capabilities(3, None).is_err());
        assert!(validate_envelope_capabilities(4, None).is_ok());
    }

    #[test]
    fn creates_and_opens_the_workspace_layout() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("TopologyLab.cell");
        let expected = manifest();

        let created = ProjectWorkspace::create(&root, expected.clone()).unwrap();
        assert_eq!(created.manifest(), &expected);
        assert!(created.layout().ui_root().is_dir());
        assert!(created.layout().blueprints_root().is_dir());
        assert!(created.layout().documents_root().is_dir());
        assert!(created.layout().scenes_root().is_dir());
        assert!(created.layout().objects_root().is_dir());
        assert!(!created.layout().catalog_path().exists());

        let opened = ProjectWorkspace::open(&root).unwrap();
        assert_identity(opened.manifest(), expected.project_id);
        assert_bootstrap(
            &fs::read(opened.layout().manifest_path()).unwrap(),
            expected.project_id,
        );
        assert_eq!(opened.layout().resource_storage_root(), root.join(".cell"));
    }

    #[test]
    fn optional_manifest_reader_reuses_validation_and_refuses_without_writes() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("ReaderBoundary.cell");
        let expected = manifest();
        let created = ProjectWorkspace::create(&root, expected.clone()).unwrap();
        let path = created.layout().manifest_path();
        let before = fs::read(&path).unwrap();
        assert_bootstrap(&before, expected.project_id);
        let mut calls = 0;
        let opened = ProjectWorkspace::open_with_manifest_reader(&root, |requested| {
            assert_eq!(requested, path);
            calls += 1;
            Ok(before.clone())
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_identity(opened.manifest(), expected.project_id);
        assert_bootstrap(
            &fs::read(opened.layout().manifest_path()).unwrap(),
            expected.project_id,
        );
        let refused = ProjectWorkspace::open_with_manifest_reader(&root, |_| {
            Err(std::io::Error::other("caller raw-read quota refused").into())
        });
        assert!(matches!(refused, Err(ProjectLayoutError::Io(ref e))
            if e.to_string() == "caller raw-read quota refused"));
        assert_eq!(fs::read(path).unwrap(), before);

        let mut missing_calls = 0;
        assert!(
            ProjectWorkspace::open_with_manifest_reader(
                temporary.path().join("Missing.cell"),
                |_| {
                    missing_calls += 1;
                    Ok(Vec::new())
                }
            )
            .is_err()
        );
        assert_eq!(missing_calls, 0, "topology validation precedes the reader");
    }

    #[test]
    fn bootstrap_reader_rejects_oversize_unknown_and_noncanonical_inputs() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("ReaderExtensions.cell");
        let mut expected = manifest();
        expected.extensions.insert(
            "vendor.large".into(),
            serde_json::Value::String("x".repeat(70 * 1024)),
        );
        let created = ProjectWorkspace::create(&root, expected.clone()).unwrap();
        // Manifest扩展不进入layout bootstrap；此处验证的是bootstrap读取限额。
        assert_eq!(created.manifest().extensions, expected.extensions);
        let path = created.layout().manifest_path();
        let bytes = fs::read(&path).unwrap();
        assert_bootstrap(&bytes, expected.project_id);
        assert!(bytes.len() < 1024);
        let opened =
            ProjectWorkspace::open_with_manifest_reader(&root, |_| Ok(bytes.clone())).unwrap();
        assert_identity(opened.manifest(), expected.project_id);
        let mut oversized = bytes.clone();
        oversized.resize(64 * 1024 + 1, b' ');
        assert!(
            matches!(ProjectWorkspace::open_with_manifest_reader(&root, |_| Ok(oversized.clone())),
            Err(ProjectLayoutError::Io(ref error)) if error.to_string() == "project bootstrap exceeds budget")
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);

        let identity = expected.project_id;
        let invalid = [
            format!(
                r#"{{"format":"cell-project-refs","version":4,"project":"{identity}","vendor.large":"x"}}"#
            ),
            format!(" {}", String::from_utf8(bytes.clone()).unwrap()),
            format!(r#"{{"project":"{identity}","version":4,"format":"cell-project-refs"}}"#),
            format!(r#"{{"format":"cell-project-refs","version":1,"project":"{identity}"}}"#),
            format!(r#"{{"format":"unknown","version":4,"project":"{identity}"}}"#),
            format!(r#"{{"format":"cell-project-refs","version":2,"project":"{identity}"}}"#),
            format!(r#"{{"format":"cell-project-refs","version":3,"project":"{identity}"}}"#),
            format!(r#"{{"format":"cell-project-refs","version":5,"project":"{identity}"}}"#),
        ];
        for (case, raw) in invalid.into_iter().enumerate() {
            let rejected =
                ProjectWorkspace::open_with_manifest_reader(&root, |_| Ok(raw.as_bytes().to_vec()));
            match case {
                0 => assert!(
                    matches!(rejected, Err(ProjectLayoutError::Json(_))),
                    "unknown field must fail strict bootstrap decoding"
                ),
                1 | 2 => assert!(
                    matches!(rejected, Err(ProjectLayoutError::Io(ref error)) if error.to_string() == "project bootstrap is not canonical")
                ),
                3..=7 => assert!(matches!(
                    rejected,
                    Err(ProjectLayoutError::UnsupportedFormat(_))
                )),
                _ => unreachable!(),
            }
            assert_eq!(
                fs::read(&path).unwrap(),
                bytes,
                "reader refusal must not rewrite the stored bootstrap"
            );
        }
    }

    #[test]
    fn bootstrap_reader_rejects_missing_duplicate_and_malformed_headers() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("StrictHeaders.cell");
        let expected = manifest();
        let created = ProjectWorkspace::create(&root, expected.clone()).unwrap();
        let path = created.layout().manifest_path();
        let before = fs::read(&path).unwrap();
        let identity = expected.project_id;
        let invalid = [
            format!(r#"{{"version":4,"project":"{identity}"}}"#),
            format!(r#"{{"format":"cell-project-refs","project":"{identity}"}}"#),
            r#"{"format":"cell-project-refs","version":4}"#.into(),
            format!(
                r#"{{"format":"cell-project-refs","version":4,"version":4,"project":"{identity}"}}"#
            ),
            format!(r#"{{"format":"cell-project-refs","version":"4","project":"{identity}"}}"#),
            r#"{"format":"cell-project-refs","version":4,"project":null}"#.into(),
            r#"{"format":"cell-project-refs","version":4,"project":"invalid-id"}"#.into(),
        ];
        for raw in invalid {
            assert!(matches!(
                ProjectWorkspace::open_with_manifest_reader(&root, |_| Ok(raw.as_bytes().to_vec())),
                Err(ProjectLayoutError::Json(_))
            ));
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn opening_reference_v3_bootstrap_refuses_without_migration() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("OldBootstrap.cell");
        let expected = manifest();
        let created = ProjectWorkspace::create(&root, expected.clone()).unwrap();
        let path = created.layout().manifest_path();
        let identity = expected.project_id;
        let old = format!(r#"{{"format":"cell-project-refs","version":3,"project":"{identity}"}}"#);
        fs::write(&path, old.as_bytes()).unwrap();
        assert!(matches!(
            ProjectWorkspace::open(&root),
            Err(ProjectLayoutError::UnsupportedFormat(ref format))
                if format == "cell-project-refs/3"
        ));
        assert_eq!(fs::read(path).unwrap(), old.as_bytes());
    }

    #[test]
    fn refuses_invalid_extensions_and_existing_destinations() {
        let temporary = tempfile::tempdir().unwrap();
        let invalid = temporary.path().join("TopologyLab.zip");
        assert!(matches!(
            ProjectWorkspace::create(invalid, manifest()),
            Err(ProjectLayoutError::InvalidWorkspacePath(_))
        ));

        let existing = temporary.path().join("Existing.cell");
        fs::create_dir(&existing).unwrap();
        assert!(matches!(
            ProjectWorkspace::create(existing, manifest()),
            Err(ProjectLayoutError::AlreadyExists(_))
        ));
    }

    #[test]
    fn staged_workspace_is_invisible_until_publish_and_cleans_up_on_drop() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Staged.cell");
        let staged = ProjectWorkspace::stage(&root, manifest()).unwrap();
        let staging_root = staged.layout().root().to_owned();

        assert!(!root.exists());
        assert!(staging_root.is_dir());
        drop(staged);
        assert!(!root.exists());
        assert!(!staging_root.exists());
    }

    #[test]
    fn staged_publication_flushes_manifest_without_changing_its_bytes() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Flushed.cell");
        let expected = manifest();
        let staged = ProjectWorkspace::stage(&root, expected.clone()).unwrap();
        let before = fs::read(staged.layout().manifest_path()).unwrap();
        assert_bootstrap(&before, expected.project_id);
        assert!(!root.exists());

        let published = staged.publish().unwrap();

        assert_eq!(
            fs::read(published.layout().manifest_path()).unwrap(),
            before
        );
        assert_eq!(published.manifest(), &expected);
        assert_identity(
            ProjectWorkspace::open(&root).unwrap().manifest(),
            expected.project_id,
        );
    }

    #[cfg(windows)]
    #[test]
    fn manifest_flush_propagates_write_access_denial() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Denied.cell");
        let staged = ProjectWorkspace::stage(&root, manifest()).unwrap();
        let path = staged.layout().manifest_path();
        let original = fs::metadata(&path).unwrap().permissions();
        let mut read_only = original.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&path, read_only).unwrap();

        let result = sync_workspace(staged.layout());
        fs::set_permissions(&path, original).unwrap();

        assert!(matches!(
            result,
            Err(ProjectLayoutError::Io(error))
                if error.kind() == std::io::ErrorKind::PermissionDenied
        ));
        assert!(!root.exists());
    }

    #[test]
    fn staged_workspace_publish_refuses_a_late_destination() {
        let artifacts = PathBuf::from(
            "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/db-late-target",
        );
        fs::create_dir_all(&artifacts).unwrap();
        let persistent = tempfile::tempdir_in(&artifacts).unwrap().keep();
        let root = persistent.join("Raced.cell");
        let expected = manifest();
        let staged = ProjectWorkspace::stage(&root, expected.clone()).unwrap();
        let original_staging = staged.layout().root().to_owned();
        let original_bootstrap = fs::read(staged.layout().manifest_path()).unwrap();
        fs::create_dir(&root).unwrap();
        let sentinel = root.join("foreign-sentinel.bin");
        fs::write(&sentinel, b"late destination must not be overwritten").unwrap();

        let result = staged.publish();
        let summary = match &result {
            Err(error) => format!("{error:?}"),
            Ok(_) => "unexpected successful publication".into(),
        };
        fs::write(persistent.join("publication-error.txt"), summary).unwrap();
        println!(
            "db late destination persistent root={}",
            persistent.display()
        );
        let Err(ProjectLayoutError::PublicationUncertain {
            phase,
            rename_confirmed,
            retained,
            destination,
            error,
        }) = result
        else {
            panic!(
                "complete staged candidate must remain available after late destination refusal"
            );
        };
        assert_eq!(phase, WorkspacePublicationPhase::Rename);
        assert!(!rename_confirmed);
        assert_eq!(destination, root);
        assert!(matches!(*error, ProjectLayoutError::AlreadyExists(ref path) if *path == root));
        assert!(root.is_dir());
        assert_eq!(
            fs::read(&sentinel).unwrap(),
            b"late destination must not be overwritten"
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert_eq!(retained, original_staging);
        assert!(retained.is_dir());
        assert_eq!(
            fs::read(retained.join(MANIFEST_FILE)).unwrap(),
            original_bootstrap
        );
        assert_bootstrap(&original_bootstrap, expected.project_id);
        let reopened =
            ProjectWorkspace::open_retained_creation(&retained, &root, expected.project_id)
                .unwrap();
        assert_identity(reopened.manifest(), expected.project_id);
    }

    #[test]
    fn current_manifest_rejects_legacy_capability_envelopes() {
        let current = manifest();
        assert_eq!(current.format_version, 4);
        assert_eq!(current.required_capabilities, None);
        current.validate().unwrap();
        // 当前单一格式拒绝旧v2，即使旧capability集合本身精确合法。
        for capabilities in [
            Some(vec![UI_AUTHOR_DELTA_CAPABILITY.into()]),
            None,
            Some(vec![]),
            Some(vec!["unknown.capability".into()]),
            Some(vec![
                UI_AUTHOR_DELTA_CAPABILITY.into(),
                UI_AUTHOR_DELTA_CAPABILITY.into(),
            ]),
        ] {
            let mut invalid = current.clone();
            invalid.format_version = PROJECT_CAPABILITY_FORMAT_VERSION;
            invalid.required_capabilities = capabilities;
            assert!(matches!(
                invalid.validate(),
                Err(ProjectLayoutError::UnsupportedVersion {
                    expected: 4,
                    actual: 2
                })
            ));
        }
        for capabilities in [
            vec![],
            vec![UI_AUTHOR_DELTA_CAPABILITY.into()],
            vec!["unknown.capability".into()],
            vec![
                UI_AUTHOR_DELTA_CAPABILITY.into(),
                UI_AUTHOR_DELTA_CAPABILITY.into(),
            ],
        ] {
            let mut invalid = current.clone();
            invalid.required_capabilities = Some(capabilities);
            assert!(
                matches!(
                    invalid.validate(),
                    Err(ProjectLayoutError::InvalidManifest(_))
                ),
                "current version cannot require old capabilities"
            );
        }
    }

    #[test]
    fn validates_manifest_format_and_entrypoint_roles() {
        for version in [0, 1, 2, 3, 5, u32::MAX] {
            let mut invalid_version = manifest();
            invalid_version.format_version = version;
            assert!(matches!(
                invalid_version.validate(),
                Err(ProjectLayoutError::UnsupportedVersion { expected: 4, actual })
                    if actual == version
            ));
        }

        let mut generator = SequenceIdGenerator::new(10);
        let mut invalid_role = manifest();
        invalid_role.set_entrypoint("main ui", generator.generate());
        assert!(matches!(
            invalid_role.validate(),
            Err(ProjectLayoutError::InvalidManifest(_))
        ));
    }

    #[test]
    fn identifies_the_three_container_kinds() {
        assert_eq!(
            ProjectContainerKind::from_path("Demo.cell"),
            Some(ProjectContainerKind::WorkspaceDirectory)
        );
        assert_eq!(
            ProjectContainerKind::from_path("Demo.cellarchive"),
            Some(ProjectContainerKind::EditableArchive)
        );
        assert_eq!(
            ProjectContainerKind::from_path("Demo.cellpack"),
            Some(ProjectContainerKind::PublishedPackage)
        );
        assert!(ProjectContainerKind::WorkspaceDirectory.supports_in_place_editing());
        assert!(!ProjectContainerKind::EditableArchive.supports_in_place_editing());
        assert!(ProjectContainerKind::EditableArchive.preserves_editable_source());
        assert!(!ProjectContainerKind::PublishedPackage.preserves_editable_source());
    }
}
