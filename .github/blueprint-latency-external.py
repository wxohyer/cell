from pathlib import Path
p=Path('project/src/external.rs')
s=p.read_text()
s=s.replace('use std::path::{Path, PathBuf};','use std::path::{Path, PathBuf};\nuse std::sync::Mutex;')
s=s.replace('    baseline: BTreeMap<String, FileStamp>,','    baseline: BTreeMap<String, FileStamp>,\n    // Observed hashes are a disposable IO cache, never the accepted author baseline.\n    observed: Mutex<ScanCache>,')
s=s.replace('        let baseline = scan(&root)?;\n        Ok(Self { root, baseline })','''        let mut observed = ScanCache::default();
        let baseline = scan(&root, &mut observed)?;
        Ok(Self { root, baseline, observed: Mutex::new(observed) })''')
s=s.replace('        let current = scan(&self.root)?;','''        let mut observed = self.observed.lock().map_err(|_| {
            std::io::Error::other("project observation cache poisoned")
        })?;
        let current = scan(&self.root, &mut observed)?;''')
s=s.replace('        self.baseline = scan(&self.root)?;','''        let observed = self.observed.get_mut().map_err(|_| {
            std::io::Error::other("project observation cache poisoned")
        })?;
        self.baseline = scan(&self.root, observed)?;''')
s=s.replace('fn scan(root: &Path) -> Result<BTreeMap<String, FileStamp>, ProjectExternalChangeError> {','''#[path = "external_hash_cache.rs"]
mod hash_cache;
use hash_cache::{FileIdentity, ScanCache};

fn scan(root: &Path, cache: &mut ScanCache) -> Result<BTreeMap<String, FileStamp>, ProjectExternalChangeError> {
    cache.begin_scan();''')
s=s.replace('insert_file(root, &root.join(relative), &mut files)?;', 'insert_file(root, &root.join(relative), &mut files, cache)?;')
s=s.replace('scan_directory(root, &root.join("Content"), &mut files)?;', 'scan_directory(root, &root.join("Content"), &mut files, cache)?;\n    cache.retain(&files);')
s=s.replace('    files: &mut BTreeMap<String, FileStamp>,\n)', '    files: &mut BTreeMap<String, FileStamp>,\n    cache: &mut ScanCache,\n)')
s=s.replace('insert_file(root, &entry.path(), files)?;', 'insert_file(root, &entry.path(), files, cache)?;')
s=s.replace('    let mut file = fs::File::open(path)?;', '''    let identity = FileIdentity::of(&metadata);
    if let Some(stamp) = cache.get(&relative, identity.as_ref()) {
        files.insert(relative, stamp);
        return Ok(());
    }
    let mut file = fs::File::open(path)?;
    if identity.is_some() && FileIdentity::of(&file.metadata()?) != identity {
        return Err(std::io::Error::other("file replaced during external scan").into());
    }''')
s=s.replace('        hash.update(&buffer[..len]);', '        cache.record_read(len);\n        hash.update(&buffer[..len]);')
s=s.replace('''    files.insert(
        relative,
        FileStamp {
            hash: hash.finalize().into(),
        },
    );''', '''    // Never cache an observation spanning a concurrent write or path replacement.
    let after = fs::symlink_metadata(path)?;
    if !after.is_file() || after.file_type().is_symlink() {
        return Err(ProjectExternalChangeError::PathEscape(path.to_owned()));
    }
    if identity.is_some() && (FileIdentity::of(&file.metadata()?) != identity
        || FileIdentity::of(&after) != identity) {
        return Err(std::io::Error::other("file changed during external scan").into());
    }
    let stamp = FileStamp { hash: hash.finalize().into() };
    cache.insert(relative.clone(), identity, stamp);
    files.insert(relative, stamp);''')
p.write_text(s)
