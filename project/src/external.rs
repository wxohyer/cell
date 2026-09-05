use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectExternalChangeState {
    Unchanged,
    ReloadAvailable { paths: Vec<String> },
    Conflict { paths: Vec<String> },
}

pub struct DesktopProjectWatcher {
    root: PathBuf,
    baseline: BTreeMap<String, FileStamp>,
}

impl DesktopProjectWatcher {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, ProjectExternalChangeError> {
        let root = root.into();
        let baseline = scan(&root)?;
        Ok(Self { root, baseline })
    }

    pub fn poll(
        &self,
        dirty: bool,
    ) -> Result<ProjectExternalChangeState, ProjectExternalChangeError> {
        let current = scan(&self.root)?;
        let paths = changed_paths(&self.baseline, &current);
        if paths.is_empty() {
            Ok(ProjectExternalChangeState::Unchanged)
        } else if dirty {
            Ok(ProjectExternalChangeState::Conflict { paths })
        } else {
            Ok(ProjectExternalChangeState::ReloadAvailable { paths })
        }
    }

    pub fn refresh(&mut self) -> Result<(), ProjectExternalChangeError> {
        self.baseline = scan(&self.root)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileStamp {
    len: u64,
    modified_nanos: u128,
}

fn scan(root: &Path) -> Result<BTreeMap<String, FileStamp>, ProjectExternalChangeError> {
    let mut files = BTreeMap::new();
    for relative in [
        "project.json",
        ".cell/HEAD.json",
        ".cell/catalog.json",
        ".cell/session/resource-state.json",
    ] {
        insert_file(root, &root.join(relative), &mut files)?;
    }
    scan_directory(root, &root.join("Content"), &mut files)?;
    Ok(files)
}

fn scan_directory(
    root: &Path,
    directory: &Path,
    files: &mut BTreeMap<String, FileStamp>,
) -> Result<(), ProjectExternalChangeError> {
    if !directory.exists() {
        return Ok(());
    }
    let mut entries = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            scan_directory(root, &path, files)?;
        } else {
            insert_file(root, &path, files)?;
        }
    }
    Ok(())
}

fn insert_file(
    root: &Path,
    path: &Path,
    files: &mut BTreeMap<String, FileStamp>,
) -> Result<(), ProjectExternalChangeError> {
    if !path.exists() {
        return Ok(());
    }
    let metadata = fs::metadata(path)?;
    let relative = path
        .strip_prefix(root)
        .map_err(|_| ProjectExternalChangeError::PathEscape(path.to_owned()))?
        .to_string_lossy()
        .replace('\\', "/");
    let modified_nanos = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ProjectExternalChangeError::Clock)?
        .as_nanos();
    files.insert(
        relative,
        FileStamp {
            len: metadata.len(),
            modified_nanos,
        },
    );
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
    #[error("project file timestamp predates the Unix epoch")]
    Clock,
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
