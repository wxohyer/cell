//! Optional caller-owned numerical admission for known Project read layouts.
//!
//! The port owns no ledger, Project permission or author state. A successful
//! call covers only the declared layout, not future/JSON/native private heaps.
use std::{fmt, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectReadAdmissionPhase {
    ProviderControl,
    WorkspaceManifestBytes,
    HeadBytes,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectReadAdmissionError {
    Overflow,
    BudgetExceeded,
    Unavailable,
}
impl fmt::Display for ProjectReadAdmissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Overflow => "project read admission layout overflow",
            Self::BudgetExceeded => "project known read layout exceeds caller budget",
            Self::Unavailable => "project read admission is unavailable",
        })
    }
}
impl std::error::Error for ProjectReadAdmissionError {}
/// A trusted, pure numerical callback. Project callers must invoke it outside
/// registry/session/cache owner locks and before the corresponding allocation.
/// Implementations retain their existing lifetime/limit authority; no receipt
/// Box, payload registration, permission or complete-budget certificate is added.
pub trait ProjectReadAdmission: Send + Sync + 'static {
    fn reserve_known_layout(
        &self,
        phase: ProjectReadAdmissionPhase,
        known_upper_bytes: u64,
    ) -> Result<(), ProjectReadAdmissionError>;
}
/// Opaque clone of one actual port allocation. New wraps the caller's existing
/// Arc without allocating a second owner. Caller admits that Arc/control layout
/// before construction; this handle cannot introspect an arbitrary adapter heap.
#[derive(Clone)]
pub struct ProjectReadAdmissionHandle {
    port: Arc<dyn ProjectReadAdmission>,
}
impl ProjectReadAdmissionHandle {
    pub fn new(port: Arc<dyn ProjectReadAdmission>) -> Self {
        Self { port }
    }
    pub fn same_handle(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.port, &other.port)
    }
    pub fn reserve_known_layout(
        &self,
        phase: ProjectReadAdmissionPhase,
        known_upper_bytes: u64,
    ) -> Result<(), ProjectReadAdmissionError> {
        self.port.reserve_known_layout(phase, known_upper_bytes)
    }
}
impl fmt::Debug for ProjectReadAdmissionHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProjectReadAdmissionHandle { opaque_port }")
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    #[cfg(test)]
    use super::*;
    #[cfg(test)]
    use std::{
        fs::{File, Metadata},
        io::{self, Read},
        path::Path,
    };

    #[cfg(test)]
    #[derive(Debug)]
    pub(crate) enum FiniteFdReadError {
        Io(io::Error),
        Admission(ProjectReadAdmissionError),
        InputCap { actual: u64, cap: u64 },
        AddressSpace { bytes: u64 },
        Allocation { bytes: usize },
        Grown { initial: u64 },
        Truncated { initial: u64 },
        MetadataChanged { initial: u64, final_len: u64 },
        Capacity { requested: usize, actual: usize },
        NotRegularFile,
    }
    #[cfg(test)]
    impl fmt::Display for FiniteFdReadError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Io(e) => fmt::Display::fmt(e, f),
                Self::Admission(e) => fmt::Display::fmt(e, f),
                Self::InputCap { actual, cap } => {
                    write!(f, "project raw input {actual} exceeds original cap {cap}")
                }
                Self::AddressSpace { bytes } => {
                    write!(f, "project raw input {bytes} exceeds address space")
                }
                Self::Allocation { bytes } => {
                    write!(f, "project raw buffer allocation failed for {bytes} bytes")
                }
                Self::Grown { initial } => {
                    write!(f, "project raw file grew beyond initial {initial} bytes")
                }
                Self::Truncated { initial } => write!(
                    f,
                    "project raw file was truncated below initial {initial} bytes"
                ),
                Self::MetadataChanged { initial, final_len } => write!(
                    f,
                    "project raw file metadata changed during {initial}-byte read (final {final_len})"
                ),
                Self::Capacity { requested, actual } => write!(
                    f,
                    "project raw capacity {actual} exceeds declared {requested}"
                ),
                Self::NotRegularFile => f.write_str("finite project read requires a regular file"),
            }
        }
    }
    #[cfg(test)]
    impl std::error::Error for FiniteFdReadError {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            match self {
                Self::Io(e) => Some(e),
                Self::Admission(e) => Some(e),
                _ => None,
            }
        }
    }
    #[cfg(test)]
    impl From<io::Error> for FiniteFdReadError {
        fn from(error: io::Error) -> Self {
            Self::Io(error)
        }
    }
    // Conservative known value layouts, not OS File/runtime/allocator internals.
    #[cfg(test)]
    fn known_raw_layout(bytes: u64) -> Result<(usize, u64), FiniteFdReadError> {
        let controls = std::mem::size_of::<Vec<u8>>() as u64
            + std::mem::size_of::<File>() as u64
            + 2 * std::mem::size_of::<Metadata>() as u64
            + std::mem::size_of::<u8>() as u64;
        let upper = bytes
            .checked_add(controls)
            .ok_or(FiniteFdReadError::Admission(
                ProjectReadAdmissionError::Overflow,
            ))?;
        let len = usize::try_from(bytes)
            .ok()
            .filter(|n| *n <= isize::MAX as usize)
            .ok_or(FiniteFdReadError::AddressSpace { bytes })?;
        Ok((len, upper))
    }
    /// None preserves the former fs::read behavior, including its original cap
    /// placement in callers. Some uses one FD's metadata and never read_to_end.
    /// The optional input cap is only an existing caller policy (e.g. HEAD64KiB).
    #[cfg(test)]
    pub(crate) fn finite_fd_read(
        path: &Path,
        phase: ProjectReadAdmissionPhase,
        admission: Option<&ProjectReadAdmissionHandle>,
        input_cap: Option<u64>,
    ) -> Result<Vec<u8>, FiniteFdReadError> {
        let Some(admission) = admission else {
            return std::fs::read(path).map_err(Into::into);
        };
        read_impl(path, phase, admission, input_cap, || Ok(()))
    }
    #[cfg(test)]
    fn read_impl(
        path: &Path,
        phase: ProjectReadAdmissionPhase,
        admission: &ProjectReadAdmissionHandle,
        input_cap: Option<u64>,
        before_read: impl FnOnce() -> io::Result<()>,
    ) -> Result<Vec<u8>, FiniteFdReadError> {
        // Reject known special paths first. On Unix a swapped FIFO must also
        // not block open before its actual FD metadata can be checked.
        if !std::fs::metadata(path)?.is_file() {
            return Err(FiniteFdReadError::NotRegularFile);
        }
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)?
        };
        #[cfg(not(unix))]
        let mut file = File::open(path)?;
        let initial = file.metadata()?;
        if !initial.is_file() {
            return Err(FiniteFdReadError::NotRegularFile);
        }
        let bytes = initial.len();
        if let Some(cap) = input_cap
            && bytes > cap
        {
            return Err(FiniteFdReadError::InputCap { actual: bytes, cap });
        }
        let (len, upper) = known_raw_layout(bytes)?;
        admission
            .reserve_known_layout(phase, upper)
            .map_err(FiniteFdReadError::Admission)?;
        let mut result = Vec::new();
        result
            .try_reserve_exact(len)
            .map_err(|_| FiniteFdReadError::Allocation { bytes: len })?;
        if result.capacity() != len {
            return Err(FiniteFdReadError::Capacity {
                requested: len,
                actual: result.capacity(),
            });
        }
        result.resize(len, 0);
        before_read()?;
        if let Err(error) = file.read_exact(&mut result) {
            return Err(if error.kind() == io::ErrorKind::UnexpectedEof {
                FiniteFdReadError::Truncated { initial: bytes }
            } else {
                FiniteFdReadError::Io(error)
            });
        }
        let mut extra = [0u8; 1];
        if file.read(&mut extra)? != 0 {
            return Err(FiniteFdReadError::Grown { initial: bytes });
        }
        let final_metadata = file.metadata()?;
        let modified_changed = match (initial.modified(), final_metadata.modified()) {
            (Ok(before), Ok(after)) => before != after,
            _ => false,
        };
        if final_metadata.len() != bytes || modified_changed {
            return Err(FiniteFdReadError::MetadataChanged {
                initial: bytes,
                final_len: final_metadata.len(),
            });
        }
        Ok(result)
    }

    #[cfg(test)]
    mod tests {
        #[cfg(test)]
    use super::*;
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        struct Port {
            cap: u64,
            called: AtomicUsize,
            requested: AtomicU64,
        }
        impl ProjectReadAdmission for Port {
            fn reserve_known_layout(
                &self,
                _: ProjectReadAdmissionPhase,
                bytes: u64,
            ) -> Result<(), ProjectReadAdmissionError> {
                self.called.fetch_add(1, Ordering::Relaxed);
                self.requested.store(bytes, Ordering::Relaxed);
                if bytes > self.cap {
                    Err(ProjectReadAdmissionError::BudgetExceeded)
                } else {
                    Ok(())
                }
            }
        }
        fn fixture(bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
            let root = "/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v06a21/tmp";
            std::fs::create_dir_all(root).unwrap();
            let dir = tempfile::Builder::new()
                .prefix("finite-read-")
                .tempdir_in(root)
                .unwrap();
            let path = dir.path().join("raw");
            std::fs::write(&path, bytes).unwrap();
            (dir, path)
        }
        fn make_port(cap: u64) -> (Arc<Port>, ProjectReadAdmissionHandle) {
            let port = Arc::new(Port {
                cap,
                called: AtomicUsize::new(0),
                requested: AtomicU64::new(0),
            });
            let handle = ProjectReadAdmissionHandle::new(port.clone());
            (port, handle)
        }
        #[test]
        fn exact_quota_and_one_less_refuse_before_read_or_buffer_work() {
            let (_dir, path) = fixture(b"0123456789");
            let (_, upper) = known_raw_layout(10).unwrap();
            let (port, handle) = make_port(upper);
            assert_eq!(
                finite_fd_read(
                    &path,
                    ProjectReadAdmissionPhase::WorkspaceManifestBytes,
                    Some(&handle),
                    None
                )
                .unwrap(),
                b"0123456789"
            );
            assert_eq!(port.requested.load(Ordering::Relaxed), upper);
            let (_, denied) = make_port(upper - 1);
            let touched = AtomicUsize::new(0);
            assert!(matches!(
                read_impl(
                    &path,
                    ProjectReadAdmissionPhase::WorkspaceManifestBytes,
                    &denied,
                    None,
                    || {
                        touched.fetch_add(1, Ordering::Relaxed);
                        Ok(())
                    }
                ),
                Err(FiniteFdReadError::Admission(
                    ProjectReadAdmissionError::BudgetExceeded
                ))
            ));
            assert_eq!(touched.load(Ordering::Relaxed), 0);
        }
        #[test]
        fn actual_fd_growth_and_truncation_are_rejected_without_delay() {
            let (_dir, path) = fixture(b"abc");
            let (_, handle) = make_port(u64::MAX);
            assert!(matches!(
                read_impl(
                    &path,
                    ProjectReadAdmissionPhase::HeadBytes,
                    &handle,
                    None,
                    || {
                        let mut writer = std::fs::OpenOptions::new().append(true).open(&path)?;
                        std::io::Write::write_all(&mut writer, b"d")
                    }
                ),
                Err(FiniteFdReadError::Grown { .. })
            ));
            std::fs::write(&path, b"abc").unwrap();
            assert!(matches!(
                read_impl(
                    &path,
                    ProjectReadAdmissionPhase::HeadBytes,
                    &handle,
                    None,
                    || {
                        std::fs::OpenOptions::new()
                            .write(true)
                            .open(&path)?
                            .set_len(1)
                    }
                ),
                Err(FiniteFdReadError::Truncated { .. })
            ));
        }
        #[test]
        fn none_is_original_fs_read_and_manifest_has_no_new_head_cap() {
            let bytes = vec![b'x'; 65537];
            let (_dir, path) = fixture(&bytes);
            assert_eq!(
                finite_fd_read(
                    &path,
                    ProjectReadAdmissionPhase::WorkspaceManifestBytes,
                    None,
                    Some(65536)
                )
                .unwrap(),
                std::fs::read(&path).unwrap()
            );
            let (port, handle) = make_port(u64::MAX);
            assert_eq!(
                finite_fd_read(
                    &path,
                    ProjectReadAdmissionPhase::WorkspaceManifestBytes,
                    Some(&handle),
                    None
                )
                .unwrap(),
                bytes
            );
            let called = port.called.load(Ordering::Relaxed);
            assert!(matches!(
                finite_fd_read(
                    &path,
                    ProjectReadAdmissionPhase::HeadBytes,
                    Some(&handle),
                    Some(65536)
                ),
                Err(FiniteFdReadError::InputCap { .. })
            ));
            assert_eq!(port.called.load(Ordering::Relaxed), called);
        }
        #[test]
        fn empty_file_and_original_head_exact_cap_are_accepted() {
            let (_dir, path) = fixture(&[]);
            let (_, handle) = make_port(u64::MAX);
            assert!(
                finite_fd_read(
                    &path,
                    ProjectReadAdmissionPhase::HeadBytes,
                    Some(&handle),
                    Some(65536)
                )
                .unwrap()
                .is_empty()
            );
            std::fs::write(&path, vec![0; 65536]).unwrap();
            assert_eq!(
                finite_fd_read(
                    &path,
                    ProjectReadAdmissionPhase::HeadBytes,
                    Some(&handle),
                    Some(65536)
                )
                .unwrap()
                .len(),
                65536
            );
        }
        #[test]
        fn same_length_metadata_change_is_detected_after_exact_read() {
            let (_dir, path) = fixture(b"stable-size");
            let (_, handle) = make_port(u64::MAX);
            assert!(matches!(
                read_impl(
                    &path,
                    ProjectReadAdmissionPhase::WorkspaceManifestBytes,
                    &handle,
                    None,
                    || {
                        std::fs::OpenOptions::new()
                            .write(true)
                            .open(&path)?
                            .set_times(std::fs::FileTimes::new().set_modified(
                                std::time::SystemTime::UNIX_EPOCH
                                    + std::time::Duration::from_secs(12345),
                            ))
                    }
                ),
                Err(FiniteFdReadError::MetadataChanged { .. })
            ));
        }
        #[test]
        fn strict_directory_and_unix_fifo_reject_before_port_or_read() {
            let (dir, path) = fixture(b"regular");
            let (port, handle) = make_port(u64::MAX);
            assert!(matches!(
                finite_fd_read(
                    dir.path(),
                    ProjectReadAdmissionPhase::HeadBytes,
                    Some(&handle),
                    None
                ),
                Err(FiniteFdReadError::NotRegularFile)
            ));
            #[cfg(unix)]
            {
                let fifo = path.with_extension("fifo");
                assert!(
                    std::process::Command::new("mkfifo")
                        .arg(&fifo)
                        .status()
                        .unwrap()
                        .success()
                );
                assert!(matches!(
                    finite_fd_read(
                        &fifo,
                        ProjectReadAdmissionPhase::HeadBytes,
                        Some(&handle),
                        None
                    ),
                    Err(FiniteFdReadError::NotRegularFile)
                ));
            }
            assert_eq!(port.called.load(Ordering::Relaxed), 0);
        }
        #[test]
        fn overflow_and_address_space_forecast_fail_without_read_or_port_call() {
            let (port, handle) = make_port(u64::MAX);
            for bytes in [u64::MAX, isize::MAX as u64 + 1] {
                let before_buffer_allocation = known_raw_layout(bytes).and_then(|(_, upper)| {
                    handle
                        .reserve_known_layout(ProjectReadAdmissionPhase::HeadBytes, upper)
                        .map_err(FiniteFdReadError::Admission)
                });
                assert!(before_buffer_allocation.is_err());
            }
            assert_eq!(port.called.load(Ordering::Relaxed), 0);
            assert!(matches!(
                known_raw_layout(u64::MAX),
                Err(FiniteFdReadError::Admission(
                    ProjectReadAdmissionError::Overflow
                ))
            ));
            assert!(matches!(
                known_raw_layout(isize::MAX as u64 + 1),
                Err(FiniteFdReadError::AddressSpace { .. })
            ));
        }
    }
}
#[cfg(test)]
mod tests {
    #[cfg(test)]
    use super::*;
    struct Port;
    impl ProjectReadAdmission for Port {
        fn reserve_known_layout(
            &self,
            _: ProjectReadAdmissionPhase,
            _: u64,
        ) -> Result<(), ProjectReadAdmissionError> {
            Ok(())
        }
    }
    #[test]
    fn same_handle_is_actual_allocation_not_caller_identity() {
        let actual = Arc::new(Port);
        let first = ProjectReadAdmissionHandle::new(actual.clone());
        let alias = first.clone();
        let same_arc = ProjectReadAdmissionHandle::new(actual);
        let different = ProjectReadAdmissionHandle::new(Arc::new(Port));
        assert!(first.same_handle(&alias) && first.same_handle(&same_arc));
        assert!(!first.same_handle(&different));
    }
    #[test]
    fn numerical_port_is_portable_and_does_not_create_per_read_owner() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<ProjectReadAdmissionHandle>();
        let handle = ProjectReadAdmissionHandle::new(Arc::new(Port));
        handle
            .reserve_known_layout(ProjectReadAdmissionPhase::ProviderControl, 0)
            .unwrap();
        assert_eq!(
            std::mem::size_of::<ProjectReadAdmissionHandle>(),
            std::mem::size_of::<Arc<dyn ProjectReadAdmission>>()
        );
    }
}
