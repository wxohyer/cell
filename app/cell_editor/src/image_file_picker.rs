//! Platform image selection and bounded reads. The caller imports the complete batch through
//! ProjectCommand; this host adapter never writes project state or follows referenced files.

use cell_project::{ProjectEntryRef, ProjectImportFile};
use db::ProjectId;
use std::{cell::RefCell, rc::Rc};

const MAX_FILES: usize = 32;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BATCH_BYTES: u64 = 128 * 1024 * 1024;
const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "tga", "webp", "gif", "tif", "tiff", "hdr", "exr", "dds", "ktx",
    "ktx2",
];

#[derive(Debug)]
pub struct SelectedImages {
    pub project: ProjectId,
    pub destination: ProjectEntryRef,
    pub files: Vec<ProjectImportFile>,
}

#[derive(Default)]
struct State {
    pending: bool,
    result: Option<Result<Option<SelectedImages>, String>>,
}

#[derive(Default)]
pub struct ImagePicker(Rc<RefCell<State>>);

impl ImagePicker {
    pub fn is_pending(&self) -> bool {
        self.0.borrow().pending
    }

    pub fn poll(&self) -> Option<Result<Option<SelectedImages>, String>> {
        let mut state = self.0.borrow_mut();
        let result = state.result.take()?;
        state.pending = false;
        Some(result)
    }

    pub fn pick(&self, project: ProjectId, destination: ProjectEntryRef) -> bool {
        if self.is_pending() {
            return false;
        }
        self.0.borrow_mut().pending = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.0.borrow_mut().result = Some(pick_native(project, destination));
        }
        #[cfg(target_arch = "wasm32")]
        {
            let state = self.0.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = pick_web(project, destination).await;
                state.borrow_mut().result = Some(result);
            });
        }
        true
    }
}

fn validate_selection<'a>(files: impl IntoIterator<Item = (&'a str, u64)>) -> Result<(), String> {
    let mut count = 0;
    let mut total = 0_u64;
    for (name, size) in files {
        count += 1;
        if count > MAX_FILES {
            return Err("一次最多选择 32 张图片，请分批导入".into());
        }
        let extension = name.rsplit_once('.').map(|(_, value)| value);
        if !extension.is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|supported| supported.eq_ignore_ascii_case(extension))
        }) {
            return Err(format!(
                "不支持所选文件“{name}”；请选择 PNG、JPG、BMP、TGA、WebP、GIF、TIFF、HDR、EXR、DDS 或 KTX 图片"
            ));
        }
        if size > MAX_FILE_BYTES {
            return Err(format!("图片“{name}”超过单文件 64 MiB 导入限制"));
        }
        total = total
            .checked_add(size)
            .filter(|total| *total <= MAX_BATCH_BYTES)
            .ok_or_else(|| "所选图片总量超过 128 MiB，请分批导入".to_string())?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_native(
    project: ProjectId,
    destination: ProjectEntryRef,
) -> Result<Option<SelectedImages>, String> {
    let Some(paths) = rfd::FileDialog::new()
        .set_title("导入图片 · 最多 32 张")
        .add_filter("图片与纹理来源", EXTENSIONS)
        .pick_files()
    else {
        return Ok(None);
    };
    if paths.is_empty() {
        return Ok(None);
    }
    Ok(Some(SelectedImages {
        project,
        destination,
        files: read_native_files(&paths)?,
    }))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_native_files(paths: &[std::path::PathBuf]) -> Result<Vec<ProjectImportFile>, String> {
    use std::{fs::OpenOptions, io::Read};

    if paths.len() > MAX_FILES {
        return Err("一次最多选择 32 张图片，请分批导入".into());
    }
    let mut selected = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "所选图片文件名不是有效的 Unicode 文本".to_string())?
            .to_owned();
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // Open the selected file once: do not follow symlinks or block on a special file.
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = options
            .open(path)
            .map_err(|error| format!("无法打开图片“{name}”：{error}"))?;
        let metadata = file
            .metadata()
            .map_err(|error| format!("无法读取图片“{name}”的信息：{error}"))?;
        if !metadata.is_file() {
            return Err(format!("“{name}”不是普通图片文件"));
        }
        selected.push((name, file, metadata));
    }
    // Reject the whole selection before any payload allocation or read.
    validate_selection(
        selected
            .iter()
            .map(|(name, _, metadata)| (name.as_str(), metadata.len())),
    )?;
    let mut files = Vec::with_capacity(selected.len());
    for (name, mut file, metadata) in selected {
        let size = metadata.len();
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact((size + 1) as usize)
            .map_err(|_| format!("没有足够内存读取图片“{name}”"))?;
        (&mut file)
            .take(size + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("读取图片“{name}”失败：{error}"))?;
        let after = file
            .metadata()
            .map_err(|error| format!("无法复核图片“{name}”的信息：{error}"))?;
        if bytes.len() as u64 != size
            || after.len() != size
            || !after.is_file()
            || metadata.modified().ok() != after.modified().ok()
        {
            return Err(format!("图片“{name}”在读取期间发生变化，请重新选择"));
        }
        files.push(ProjectImportFile { name, bytes });
    }
    Ok(files)
}

#[cfg(target_arch = "wasm32")]
async fn pick_web(
    project: ProjectId,
    destination: ProjectEntryRef,
) -> Result<Option<SelectedImages>, String> {
    let Some(selected) = rfd::AsyncFileDialog::new()
        .set_title("导入图片 · 最多 32 张")
        .add_filter("图片与纹理来源", EXTENSIONS)
        .pick_files()
        .await
    else {
        return Ok(None);
    };
    if selected.is_empty() {
        return Ok(None);
    }
    if selected.len() > MAX_FILES {
        return Err("一次最多选择 32 张图片，请分批导入".into());
    }
    let mut entries = Vec::with_capacity(selected.len());
    for file in selected {
        let name = file.file_name();
        let size = file.inner().size();
        if !size.is_finite() || size < 0.0 || size.fract() != 0.0 || size > MAX_FILE_BYTES as f64 {
            return Err(format!("图片“{name}”超过单文件 64 MiB 限制或文件长度无效"));
        }
        entries.push((name, size as u64, file));
    }
    // Browser File objects are immutable. Validate every size before creating any ArrayBuffer.
    validate_selection(entries.iter().map(|(name, size, _)| (name.as_str(), *size)))?;
    let mut files = Vec::with_capacity(entries.len());
    for (name, size, file) in entries {
        let value = wasm_bindgen_futures::JsFuture::from(file.inner().array_buffer())
            .await
            .map_err(|error| format!("读取图片“{name}”失败：{error:?}"))?;
        let array = js_sys::Uint8Array::new(&value);
        if u64::from(array.length()) != size || file.inner().size() != size as f64 {
            return Err(format!("图片“{name}”的长度与已选择文件不一致"));
        }
        files.push(ProjectImportFile {
            name,
            bytes: array.to_vec(),
        });
    }
    Ok(Some(SelectedImages {
        project,
        destination,
        files,
    }))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn selected_native_images_keep_names_and_exact_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("diffuse.PNG");
        let second = directory.path().join("天空.exr");
        std::fs::write(&first, b"png source bytes").unwrap();
        std::fs::write(&second, b"exr source bytes").unwrap();
        let files = read_native_files(&[first, second]).unwrap();
        assert_eq!(
            files,
            vec![
                ProjectImportFile {
                    name: "diffuse.PNG".into(),
                    bytes: b"png source bytes".to_vec(),
                },
                ProjectImportFile {
                    name: "天空.exr".into(),
                    bytes: b"exr source bytes".to_vec(),
                },
            ]
        );
    }

    #[test]
    fn selection_budgets_reject_whole_batches_before_reads() {
        assert!(validate_selection(std::iter::repeat_n(("image.png", 1), 33)).is_err());
        assert!(validate_selection([("image.png", MAX_FILE_BYTES + 1)]).is_err());
        assert!(
            validate_selection([
                ("one.hdr", MAX_FILE_BYTES),
                ("two.dds", MAX_FILE_BYTES),
                ("three.ktx2", 1),
            ])
            .is_err()
        );
        assert!(validate_selection([("ok.webp", 10), ("wrong.txt", 10)]).is_err());
        assert!(
            validate_selection([("one.TIFF", MAX_FILE_BYTES), ("two.KTX2", MAX_FILE_BYTES)])
                .is_ok()
        );
        let directory = tempfile::tempdir().unwrap();
        let paths: Vec<_> = ["one.hdr", "two.exr", "three.dds"]
            .into_iter()
            .map(|name| {
                let path = directory.path().join(name);
                std::fs::File::create(&path)
                    .unwrap()
                    .set_len(MAX_FILE_BYTES)
                    .unwrap();
                path
            })
            .collect();
        assert!(read_native_files(&paths).unwrap_err().contains("128 MiB"));
    }

    #[cfg(unix)]
    #[test]
    fn native_selection_does_not_follow_symbolic_links() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.png");
        let selected = directory.path().join("linked.png");
        std::fs::write(&source, b"source").unwrap();
        std::os::unix::fs::symlink(&source, &selected).unwrap();
        assert!(read_native_files(&[selected]).is_err());
    }
}
