#![allow(dead_code)]
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectExternalChangeState {
    Unchanged,
    ReloadAvailable { paths: Vec<String> },
    Conflict { paths: Vec<String> },
}

pub struct DesktopProjectWatcher {
    root: PathBuf,
    baseline: BTreeMap<String, FileStamp>,
    // Observed hashes are a disposable IO cache, never the accepted author baseline.
    observed: Mutex<ScanCache>,
}

impl DesktopProjectWatcher {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, ProjectExternalChangeError> {
        let root = root.into();
        let mut observed = ScanCache::default();
        let baseline = scan(&root, &mut observed)?;
        Ok(Self {
            root,
            baseline,
            observed: Mutex::new(observed),
        })
    }

    pub fn poll(
        &self,
        dirty: bool,
    ) -> Result<ProjectExternalChangeState, ProjectExternalChangeError> {
        let mut observed = self
            .observed
            .lock()
            .map_err(|_| std::io::Error::other("project observation cache poisoned"))?;
        let current = scan(&self.root, &mut observed)?;
        let paths = changed_paths(&self.baseline, &current);
        if paths.is_empty() {
            Ok(ProjectExternalChangeState::Unchanged)
        } else if dirty {
            Ok(ProjectExternalChangeState::Conflict { paths })
        } else {
            Ok(ProjectExternalChangeState::ReloadAvailable { paths })
        }
    }

    /// Advances only paths whose exact images were published by our transaction.
    /// A subsequent external edit (even back to the old bytes) remains detectable.
    pub fn acknowledge(&mut self, receipt: &crate::ProjectPublicationReceipt) {
        for (path, hash) in &receipt.paths {
            if path != ".cell/HEAD.json" && path != "project.json" && !path.starts_with("Content/")
            {
                continue;
            }
            match hash {
                Some(hash) => {
                    self.baseline.insert(
                        path.clone(),
                        FileStamp {
                            hash: *hash.as_bytes(),
                        },
                    );
                }
                None => {
                    self.baseline.remove(path);
                }
            }
        }
        if let Some(hash) = receipt.head_storage_image {
            self.baseline.insert(
                crate::publication::PROJECT_HEAD_PATH.into(),
                FileStamp {
                    hash: *hash.as_bytes(),
                },
            );
        }
    }

    pub(crate) fn initialize_from_publication(
        &mut self,
        receipt: &crate::ProjectPublicationReceipt,
    ) {
        // `new` already captured the complete on-disk image.  A publication receipt
        // may legitimately contain only the paths written by the last transaction;
        // dropping every other Content entry would turn a partial receipt into a
        // false ReloadAvailable report on the first poll.  Reconcile only the exact
        // images present in the receipt, leaving unlisted paths at their scanned
        // baseline.  A listed path that changed after publication remains detectable
        // because acknowledge replaces its baseline with the published image.
        self.acknowledge(receipt);
    }

    #[cfg(test)]
    pub fn refresh(&mut self) -> Result<(), ProjectExternalChangeError> {
        let observed = self
            .observed
            .get_mut()
            .map_err(|_| std::io::Error::other("project observation cache poisoned"))?;
        self.baseline = scan(&self.root, observed)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileStamp {
    hash: [u8; 32],
}

#[path = "external_hash_cache.rs"]
mod hash_cache;
use hash_cache::{FileIdentity, ScanCache};

fn scan(
    root: &Path,
    cache: &mut ScanCache,
) -> Result<BTreeMap<String, FileStamp>, ProjectExternalChangeError> {
    cache.begin_scan();
    let mut files = BTreeMap::new();
    for relative in [
        "project.json",
        ".cell/HEAD.json",
        ".cell/catalog.json",
        ".cell/session/resource-state.json",
    ] {
        insert_file(root, &root.join(relative), &mut files, cache)?;
    }
    scan_directory(root, &root.join("Content"), &mut files, cache)?;
    cache.retain(&files);
    Ok(files)
}

fn scan_directory(
    root: &Path,
    directory: &Path,
    files: &mut BTreeMap<String, FileStamp>,
    cache: &mut ScanCache,
) -> Result<(), ProjectExternalChangeError> {
    let mut pending = vec![(directory.to_owned(), 0usize)];
    let mut count = 0;
    while let Some((directory, depth)) = pending.pop() {
        let metadata = match fs::symlink_metadata(&directory) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        if metadata.file_type().is_symlink() {
            return Err(ProjectExternalChangeError::PathEscape(directory));
        }
        if depth > 256 {
            return Err(ProjectExternalChangeError::ScanLimit);
        }
        for entry in fs::read_dir(directory)? {
            count += 1;
            if count > 100_000 {
                return Err(ProjectExternalChangeError::ScanLimit);
            }
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                pending.push((entry.path(), depth + 1));
            } else {
                insert_file(root, &entry.path(), files, cache)?;
            }
        }
    }
    Ok(())
}

fn insert_file(
    root: &Path,
    path: &Path,
    files: &mut BTreeMap<String, FileStamp>,
    cache: &mut ScanCache,
) -> Result<(), ProjectExternalChangeError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(ProjectExternalChangeError::PathEscape(path.to_owned()));
    }
    let relative = path
        .strip_prefix(root)
        .map_err(|_| ProjectExternalChangeError::PathEscape(path.to_owned()))?
        .to_string_lossy()
        .replace('\\', "/");
    let identity = FileIdentity::of(&metadata);
    if let Some(stamp) = cache.get(&relative, identity.as_ref()) {
        files.insert(relative, stamp);
        return Ok(());
    }
    let mut file = fs::File::open(path)?;
    if identity.is_some() && FileIdentity::of(&file.metadata()?) != identity {
        return Err(std::io::Error::other("file replaced during external scan").into());
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let len = file.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        cache.record_read(len);
        hash.update(&buffer[..len]);
    }
    // Never cache an observation spanning a concurrent write or path replacement.
    let after = fs::symlink_metadata(path)?;
    if !after.is_file() || after.file_type().is_symlink() {
        return Err(ProjectExternalChangeError::PathEscape(path.to_owned()));
    }
    if identity.is_some()
        && (FileIdentity::of(&file.metadata()?) != identity || FileIdentity::of(&after) != identity)
    {
        return Err(std::io::Error::other("file changed during external scan").into());
    }
    let stamp = FileStamp {
        hash: hash.finalize().into(),
    };
    cache.insert(relative.clone(), identity, stamp);
    files.insert(relative, stamp);
    Ok(())
}

fn changed_paths(
    before: &BTreeMap<String, FileStamp>,
    after: &BTreeMap<String, FileStamp>,
) -> Vec<String> {
    before
        .keys()
        .chain(after.keys())
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|path| before.get(path) != after.get(path))
        .collect()
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectExternalChangeError {
    #[error("project external-change scan failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("project watcher path escaped root: {0}")]
    PathEscape(PathBuf),
    #[error("project watcher exceeds 100000 entries or depth 256")]
    ScanLimit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledging_own_writes_preserves_concurrent_and_same_stamp_changes() {
        let temporary = tempfile::tempdir().unwrap();
        let content = temporary.path().join("Content");
        fs::create_dir(&content).unwrap();
        fs::write(content.join("a"), b"old").unwrap();
        fs::write(content.join("b"), b"old").unwrap();
        let mut watcher = DesktopProjectWatcher::new(temporary.path()).unwrap();
        let stamp = fs::metadata(content.join("b")).unwrap().modified().unwrap();
        fs::write(content.join("b"), b"new").unwrap();
        fs::File::options()
            .write(true)
            .open(content.join("b"))
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(stamp))
            .unwrap();
        // a was committed to "new", then an external editor put the old bytes back.
        watcher.acknowledge(&crate::ProjectPublicationReceipt {
            paths: BTreeMap::from([("Content/a".into(), Some(db::BlobId::for_bytes(b"new")))]),
            ..Default::default()
        });
        assert_eq!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::ReloadAvailable {
                paths: vec!["Content/a".into(), "Content/b".into()],
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_content_without_following_it() {
        let temporary = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), temporary.path().join("Content")).unwrap();
        assert!(matches!(
            DesktopProjectWatcher::new(temporary.path()),
            Err(ProjectExternalChangeError::PathEscape(_))
        ));
    }

    #[test]
    fn detects_clean_reload_and_dirty_conflict_without_watching_journal_noise() {
        let temporary = tempfile::tempdir().unwrap();
        fs::create_dir_all(temporary.path().join("Content/Scenes")).unwrap();
        fs::create_dir_all(temporary.path().join(".cell/session")).unwrap();
        fs::write(temporary.path().join("project.json"), "project").unwrap();
        fs::write(temporary.path().join(".cell/catalog.json"), "catalog").unwrap();
        fs::write(
            temporary.path().join(".cell/session/resource-state.json"),
            "state",
        )
        .unwrap();
        let mut watcher = DesktopProjectWatcher::new(temporary.path()).unwrap();
        fs::write(temporary.path().join("Content/Scenes/Main.scene"), "scene").unwrap();

        assert!(matches!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::ReloadAvailable { .. }
        ));
        assert!(matches!(
            watcher.poll(true).unwrap(),
            ProjectExternalChangeState::Conflict { .. }
        ));
        watcher.refresh().unwrap();
        fs::create_dir_all(temporary.path().join(".cell/journal/commits/noise")).unwrap();
        fs::write(
            temporary
                .path()
                .join(".cell/journal/commits/noise/commit.json"),
            "noise",
        )
        .unwrap();
        assert_eq!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::Unchanged
        );
    }

    #[test]
    fn partial_publication_receipt_preserves_unlisted_content_baseline() {
        let temporary = tempfile::tempdir().unwrap();
        let content = temporary.path().join("Content");
        fs::create_dir(&content).unwrap();
        fs::write(content.join("kept.cell"), b"kept").unwrap();
        fs::write(content.join("written.cell"), b"written").unwrap();

        let mut watcher = DesktopProjectWatcher::new(temporary.path()).unwrap();
        watcher.initialize_from_publication(&crate::ProjectPublicationReceipt {
            paths: BTreeMap::from([(
                "Content/written.cell".into(),
                Some(db::BlobId::for_bytes(b"written")),
            )]),
            ..Default::default()
        });

        assert_eq!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::Unchanged
        );

        fs::write(content.join("written.cell"), b"external").unwrap();
        assert_eq!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::ReloadAvailable {
                paths: vec!["Content/written.cell".into()],
            }
        );
    }
}
