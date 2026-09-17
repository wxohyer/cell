//! Cache only when the platform provides a high-resolution change stamp as well as
//! identity, size and mtime. Same-length writes with restored mtime must be rehashed.
//! Unsupported/coarse stamps deliberately fall back to content hashing.
use super::FileStamp;
use std::collections::BTreeMap;

// Match the scan entry limit plus the four root metadata files, even after failed scans.
const MAX_OBSERVATIONS: usize = 100_004;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct FileIdentity {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
impl FileIdentity {
    pub(super) fn of(metadata: &std::fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // Zero subsecond ctime may indicate a coarse timestamp filesystem.
            // Do not trade the same-stamp conflict contract for performance there.
            (metadata.ctime_nsec() != 0).then(|| Self {
                device: metadata.dev(),
                inode: metadata.ino(),
                size: metadata.len(),
                modified: (metadata.mtime(), metadata.mtime_nsec()),
                changed: (metadata.ctime(), metadata.ctime_nsec()),
            })
        }
        #[cfg(not(unix))]
        {
            let _ = metadata;
            None
        }
    }
}

#[derive(Default)]
pub(super) struct ScanCache {
    entries: BTreeMap<String, (FileIdentity, FileStamp)>,
    #[cfg(test)]
    pub(super) bytes_read: u64,
}
impl ScanCache {
    pub(super) fn begin_scan(&mut self) {
        #[cfg(test)]
        {
            self.bytes_read = 0;
        }
    }
    pub(super) fn record_read(&mut self, bytes: usize) {
        #[cfg(test)]
        {
            self.bytes_read += bytes as u64;
        }
        #[cfg(not(test))]
        let _ = bytes;
    }
    pub(super) fn get(&self, path: &str, identity: Option<&FileIdentity>) -> Option<FileStamp> {
        let identity = identity?;
        self.entries
            .get(path)
            .filter(|(old, _)| old == identity)
            .map(|(_, hash)| *hash)
    }
    pub(super) fn insert(&mut self, path: String, identity: Option<FileIdentity>, hash: FileStamp) {
        if let Some(identity) = identity {
            if self.entries.len() < MAX_OBSERVATIONS || self.entries.contains_key(&path) {
                self.entries.insert(path, (identity, hash));
            }
        } else {
            self.entries.remove(&path);
        }
    }
    pub(super) fn retain(&mut self, seen: &BTreeMap<String, FileStamp>) {
        self.entries.retain(|path, _| seen.contains_key(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DesktopProjectWatcher, ProjectExternalChangeState};
    use std::fs;

    #[test]
    fn warm_scan_does_not_reread_unchanged_payload_and_still_detects_same_mtime_edit() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("Content")).unwrap();
        let path = tmp.path().join("Content/large.bin");
        fs::write(&path, vec![7u8; 16 * 1024 * 1024]).unwrap();
        let start = std::time::Instant::now();
        let watcher = DesktopProjectWatcher::new(tmp.path()).unwrap();
        let cold = start.elapsed();
        let stamp = fs::metadata(&path).unwrap();
        let start = std::time::Instant::now();
        assert_eq!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::Unchanged
        );
        let warm = start.elapsed();
        let bytes = watcher.observed.lock().unwrap().bytes_read;
        if FileIdentity::of(&stamp).is_some() {
            assert_eq!(bytes, 0);
        }
        eprintln!("external scan 16MiB: cold={cold:?}, warm={warm:?}, warm_bytes={bytes}");
        // mtime and length alone are not sufficient: preserve both deliberately.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        std::io::Write::write_all(&mut file, &[8]).unwrap();
        file.set_times(fs::FileTimes::new().set_modified(stamp.modified().unwrap()))
            .unwrap();
        assert!(matches!(
            watcher.poll(true).unwrap(),
            ProjectExternalChangeState::Conflict { .. }
        ));
        assert_eq!(
            watcher.observed.lock().unwrap().bytes_read,
            16 * 1024 * 1024
        );
        // A cached external image is not acknowledged merely because it was observed.
        assert!(matches!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::ReloadAvailable { .. }
        ));
        fs::remove_file(path).unwrap();
        assert!(matches!(
            watcher.poll(false).unwrap(),
            ProjectExternalChangeState::ReloadAvailable { .. }
        ));
        assert!(watcher.observed.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn interrupted_scans_cannot_grow_the_observation_cache_without_bound() {
        let mut cache = ScanCache::default();
        let identity = FileIdentity {
            device: 1,
            inode: 2,
            size: 3,
            modified: (4, 5),
            changed: (6, 7),
        };
        for index in 0..MAX_OBSERVATIONS + 4 {
            cache.insert(
                index.to_string(),
                Some(identity.clone()),
                FileStamp { hash: [0; 32] },
            );
        }
        assert_eq!(cache.entries.len(), MAX_OBSERVATIONS);
        let updated = FileStamp { hash: [1; 32] };
        cache.insert("0".into(), Some(identity.clone()), updated);
        assert_eq!(cache.get("0", Some(&identity)), Some(updated));
    }

    #[test]
    fn unavailable_identity_never_reuses_or_installs_a_hash() {
        let mut cache = ScanCache::default();
        cache.insert("file".into(), None, FileStamp { hash: [0; 32] });
        assert!(cache.get("file", None).is_none());
        assert!(cache.entries.is_empty());
    }
}
