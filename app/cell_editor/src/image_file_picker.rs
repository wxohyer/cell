//! Platform source selection and bounded reads. The caller imports the complete batch through
//! ProjectCommand; this host adapter never writes project state or follows referenced files.

use cell_project::{ProjectEntryRef, ProjectImportFile};
use db::ProjectId;
use std::{cell::RefCell, rc::Rc};

pub(crate) const MAX_FILES: usize = 32;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BATCH_BYTES: u64 = 128 * 1024 * 1024;
const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "tga", "webp", "gif", "tif", "tiff", "hdr", "exr", "dds", "ktx",
    "ktx2", "svg",
];

#[derive(Clone, Copy)]
pub(crate) struct SourcePolicy {
    title: &'static str,
    label: &'static str,
    pub(crate) extensions: &'static [&'static str],
    pub(crate) max_files: usize,
    max_file_bytes: u64,
    max_batch_bytes: u64,
}

pub(crate) const fn single_resource_source(
    extensions: &'static [&'static str],
    max_file_bytes: u64,
) -> SourcePolicy {
    SourcePolicy {
        title: "",
        label: "",
        extensions,
        max_files: 1,
        max_file_bytes,
        max_batch_bytes: max_file_bytes,
    }
}

impl SourcePolicy {
    /// Cap raw V3 resources before opening a byte buffer. Legacy and local
    /// preview sources still use their own decoder limits.
    pub(crate) const fn for_document_import(mut self, document: bool) -> Self {
        if document {
            let resource = cell_project::PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64;
            let batch = cell_project::PROJECT_DOCUMENT_IMPORT_MAX_BYTES as u64;
            if self.max_file_bytes > resource {
                self.max_file_bytes = resource;
            }
            if self.max_batch_bytes > batch {
                self.max_batch_bytes = batch;
            }
        }
        self
    }

    pub(crate) fn accepts_name(self, name: &str) -> bool {
        name.rsplit_once('.').is_some_and(|(_, extension)| {
            self.extensions
                .iter()
                .any(|supported| supported.eq_ignore_ascii_case(extension))
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn is_audio_source(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| AUDIO.accepts_name(name))
}

pub(crate) fn is_image_source(name: &str) -> bool {
    IMAGES.accepts_name(name)
}

pub(crate) const IMAGES: SourcePolicy = SourcePolicy {
    title: "导入图片 · 最多 32 张",
    label: "图片与纹理来源",
    extensions: EXTENSIONS,
    max_files: MAX_FILES,
    max_file_bytes: MAX_FILE_BYTES,
    max_batch_bytes: MAX_BATCH_BYTES,
};

const HDR_TEXTURE: SourcePolicy = SourcePolicy {
    title: "导入 HDR 纹理 · 选择一个 HDR 或 EXR 文件",
    label: "HDR 纹理来源",
    extensions: &["hdr", "exr"],
    max_files: 1,
    max_file_bytes: MAX_FILE_BYTES,
    max_batch_bytes: MAX_BATCH_BYTES,
};
pub(crate) const GAUSSIAN: SourcePolicy = SourcePolicy {
    title: "导入高斯模型 · 选择一个 PLY、SPLAT 或 KSPLAT 文件",
    label: "高斯模型来源",
    extensions: &["ply", "splat", "ksplat"],
    max_files: 1,
    max_file_bytes: 128 * 1024 * 1024,
    max_batch_bytes: 128 * 1024 * 1024,
};
pub(crate) const AUDIO: SourcePolicy = SourcePolicy {
    title: "导入声音 · WAV / MP3 / OGG · 最多 8 个",
    label: "声音来源",
    extensions: &["wav", "mp3", "ogg"],
    max_files: 8,
    max_file_bytes: 64 * 1024 * 1024,
    max_batch_bytes: 128 * 1024 * 1024,
};

#[derive(Debug)]
pub struct SelectedImages {
    pub project: ProjectId,
    pub destination: ProjectEntryRef,
    pub files: Vec<ProjectImportFile>,
}

type SelectionResult = Result<Option<SelectedImages>, String>;

#[derive(Default)]
struct State {
    pending: bool,
    result: Option<SelectionResult>,
    #[cfg(not(target_arch = "wasm32"))]
    drop_read: Option<std::sync::mpsc::Receiver<SelectionResult>>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    next_native_paths: Option<Vec<std::path::PathBuf>>,
}

pub struct SourcePicker {
    state: Rc<RefCell<State>>,
    policy: SourcePolicy,
}

pub type ImagePicker = SourcePicker;

impl Default for SourcePicker {
    fn default() -> Self {
        Self {
            state: Rc::default(),
            policy: IMAGES,
        }
    }
}

impl SourcePicker {
    pub fn hdr_texture() -> Self {
        Self {
            state: Rc::default(),
            policy: HDR_TEXTURE,
        }
    }
    pub fn audio() -> Self {
        Self {
            state: Rc::default(),
            policy: AUDIO,
        }
    }
    pub fn gaussian() -> Self {
        Self {
            state: Rc::default(),
            policy: GAUSSIAN,
        }
    }

    #[cfg(test)]
    pub(crate) fn complete_cancel_for_test(&self) {
        let mut state = self.state.borrow_mut();
        state.pending = true;
        state.result = Some(Ok(None));
    }
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn select_native_paths_for_test(&self, paths: Vec<std::path::PathBuf>) {
        self.state.borrow_mut().next_native_paths = Some(paths);
    }

    pub fn is_pending(&self) -> bool {
        self.state.borrow().pending
    }

    pub fn poll(&self) -> Option<Result<Option<SelectedImages>, String>> {
        let mut state = self.state.borrow_mut();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(read) = &state.drop_read {
            use std::sync::mpsc::TryRecvError;
            state.result = Some(match read.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("声音文件读取任务意外结束".into()),
            });
            state.drop_read = None;
        }
        let result = state.result.take()?;
        state.pending = false;
        Some(result)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_dropped_audio(
        &self,
        project: ProjectId,
        destination: ProjectEntryRef,
        paths: &[std::path::PathBuf],
        overflow: bool,
        document: bool,
    ) -> Result<(), String> {
        if self.is_pending() {
            return Err("声音导入正在进行，请稍候".into());
        }
        if overflow || paths.is_empty() || paths.len() > AUDIO.max_files {
            return Err(format!("一次请选择 1 到 {} 个声音文件", AUDIO.max_files));
        }
        if !paths.iter().all(|path| is_audio_source(path)) {
            return Err("声音拖放仅接受 WAV、MP3、OGG，请将其他文件分开拖放".into());
        }
        let policy = AUDIO.for_document_import(document);
        let paths = paths.to_owned();
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("cell-audio-drop".into())
            .spawn(move || {
                let result = read_native_sources(&paths, policy).map(|files| {
                    Some(SelectedImages {
                        project,
                        destination,
                        files,
                    })
                });
                let _ = send.send(result);
            })
            .map_err(|error| format!("无法开始读取声音文件：{error}"))?;
        let mut state = self.state.borrow_mut();
        state.pending = true;
        state.drop_read = Some(recv);
        Ok(())
    }

    #[cfg(target_arch = "wasm32")]
    pub fn read_dropped_audio_web(
        &self,
        project: ProjectId,
        destination: ProjectEntryRef,
        dropped: web_sys::FileList,
        document: bool,
    ) -> Result<(), String> {
        if self.is_pending() {
            return Err("声音导入正在进行，请稍候".into());
        }
        if dropped.length() == 0 || dropped.length() as usize > AUDIO.max_files {
            return Err(format!("一次请选择 1 到 {} 个声音文件", AUDIO.max_files));
        }
        // Only the drop callback has access to DataTransfer's files. Keep immutable File
        // handles, never materialize their bytes before the existing batch checks.
        let files = (0..dropped.length())
            .map(|index| {
                dropped
                    .item(index)
                    .ok_or_else(|| "无法读取拖放文件列表".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.state.borrow_mut().pending = true;
        let state = self.state.clone();
        let policy = AUDIO.for_document_import(document);
        wasm_bindgen_futures::spawn_local(async move {
            let result = read_web_sources(files, policy).await.map(|files| {
                Some(SelectedImages {
                    project,
                    destination,
                    files,
                })
            });
            state.borrow_mut().result = Some(result);
        });
        Ok(())
    }

    pub fn pick(&self, project: ProjectId, destination: ProjectEntryRef, document: bool) -> bool {
        if self.is_pending() {
            return false;
        }
        self.state.borrow_mut().pending = true;
        let policy = self.policy.for_document_import(document);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            let mut state = self.state.borrow_mut();
            if let Some(paths) = state.next_native_paths.take() {
                state.result = Some(read_native_sources(&paths, policy).map(|files| {
                    Some(SelectedImages {
                        project,
                        destination,
                        files,
                    })
                }));
                return true;
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.state.borrow_mut().result = Some(pick_native(project, destination, policy));
        }
        #[cfg(target_arch = "wasm32")]
        {
            let state = self.state.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = pick_web(project, destination, policy).await;
                state.borrow_mut().result = Some(result);
            });
        }
        true
    }
}

pub(crate) fn validate_document_preview_sizes(files: &[ProjectImportFile]) -> Result<(), String> {
    let limit = cell_project::PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64;
    let batch = cell_project::PROJECT_DOCUMENT_IMPORT_MAX_BYTES as u64;
    let mut total = 0u64;
    for file in files {
        total = check_source_size(&file.name, file.bytes.len() as u64, total, limit, batch)?;
    }
    Ok(())
}

fn check_source_size(
    name: &str,
    size: u64,
    total: u64,
    max_file_bytes: u64,
    max_batch_bytes: u64,
) -> Result<u64, String> {
    if size > max_file_bytes {
        return Err(format!(
            "文件“{name}”超过单文件 {} MiB 导入限制",
            max_file_bytes / (1024 * 1024)
        ));
    }
    total
        .checked_add(size)
        .filter(|total| *total <= max_batch_bytes)
        .ok_or_else(|| {
            format!(
                "所选文件总量超过 {} MiB，请分批导入",
                max_batch_bytes / (1024 * 1024)
            )
        })
}

fn validate_sources<'a>(
    files: impl IntoIterator<Item = (&'a str, u64)>,
    policy: SourcePolicy,
) -> Result<(), String> {
    let mut count = 0;
    let mut total = 0_u64;
    for (name, size) in files {
        count += 1;
        if count > policy.max_files {
            return Err(format!(
                "一次最多选择 {} 个文件，请分批导入",
                policy.max_files
            ));
        }
        if !policy.accepts_name(name) {
            return Err(format!(
                "不支持所选文件“{name}”；支持的来源格式：{}",
                policy.extensions.join("、")
            ));
        }
        if cell_graphics::svg::has_svg_extension(name)
            && size > cell_graphics::svg::MAX_SOURCE_BYTES as u64
        {
            return Err(format!("SVG 文件“{name}”超过 1 MiB 导入限制"));
        }
        total = check_source_size(
            name,
            size,
            total,
            policy.max_file_bytes,
            policy.max_batch_bytes,
        )?;
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_native(
    project: ProjectId,
    destination: ProjectEntryRef,
    policy: SourcePolicy,
) -> Result<Option<SelectedImages>, String> {
    let dialog = rfd::FileDialog::new()
        .set_title(policy.title)
        .add_filter(policy.label, policy.extensions);
    let Some(paths) = (if policy.max_files == 1 {
        dialog.pick_file().map(|path| vec![path])
    } else {
        dialog.pick_files()
    }) else {
        return Ok(None);
    };
    if paths.is_empty() {
        return Ok(None);
    }
    Ok(Some(SelectedImages {
        project,
        destination,
        files: read_native_sources(&paths, policy)?,
    }))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_model_environment(
    path: std::path::PathBuf,
) -> Result<ProjectImportFile, String> {
    read_native_sources(&[path], HDR_TEXTURE)?
        .pop()
        .ok_or_else(|| "请选择一个 HDR 环境文件".into())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_native_sources(
    paths: &[std::path::PathBuf],
    policy: SourcePolicy,
) -> Result<Vec<ProjectImportFile>, String> {
    use std::{fs::OpenOptions, io::Read};

    if paths.len() > policy.max_files {
        return Err(format!(
            "一次最多选择 {} 个文件，请分批导入",
            policy.max_files
        ));
    }
    let mut selected = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "所选文件名不是有效的 Unicode 文本".to_string())?
            .to_owned();
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // Open the selected file once: do not follow symlinks or block on a special file.
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_OPEN_REPARSE_POINT: inspect the link itself instead of its target.
            options.custom_flags(0x0020_0000);
        }
        let file = options
            .open(path)
            .map_err(|error| format!("无法打开文件“{name}”：{error}"))?;
        let metadata = file
            .metadata()
            .map_err(|error| format!("无法读取文件“{name}”的信息：{error}"))?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(format!("“{name}”不是普通文件"));
        }
        selected.push((name, file, metadata));
    }
    // Reject the whole selection before any payload allocation or read.
    validate_sources(
        selected
            .iter()
            .map(|(name, _, metadata)| (name.as_str(), metadata.len())),
        policy,
    )?;
    let mut files = Vec::with_capacity(selected.len());
    for (name, mut file, metadata) in selected {
        let size = metadata.len();
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact((size + 1) as usize)
            .map_err(|_| format!("没有足够内存读取文件“{name}”"))?;
        (&mut file)
            .take(size + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("读取文件“{name}”失败：{error}"))?;
        let after = file
            .metadata()
            .map_err(|error| format!("无法复核文件“{name}”的信息：{error}"))?;
        if bytes.len() as u64 != size
            || after.len() != size
            || !after.is_file()
            || metadata.modified().ok() != after.modified().ok()
        {
            return Err(format!("文件“{name}”在读取期间发生变化，请重新选择"));
        }
        files.push(ProjectImportFile { name, bytes });
    }
    Ok(files)
}

#[cfg(target_arch = "wasm32")]
async fn pick_web(
    project: ProjectId,
    destination: ProjectEntryRef,
    policy: SourcePolicy,
) -> Result<Option<SelectedImages>, String> {
    let Some(selected) = (if policy.max_files == 1 {
        let accept = policy
            .extensions
            .iter()
            .map(|extension| format!(".{extension}"))
            .collect::<Vec<_>>()
            .join(",");
        crate::web_resource_file_dialog::select_file(policy.title, &accept)
            .await?
            .map(|file| vec![file])
    } else {
        rfd::AsyncFileDialog::new()
            .set_title(policy.title)
            .add_filter(policy.label, policy.extensions)
            .pick_files()
            .await
            .map(|files| files.into_iter().map(|file| file.inner().clone()).collect())
    }) else {
        return Ok(None);
    };
    if selected.is_empty() {
        return Ok(None);
    }
    let files = read_web_sources(selected, policy).await?;
    Ok(Some(SelectedImages {
        project,
        destination,
        files,
    }))
}

#[cfg(target_arch = "wasm32")]
pub(crate) async fn pick_model_environment() -> Result<Option<ProjectImportFile>, String> {
    let Some(file) = crate::web_resource_file_dialog::select_file_with_help(
        "选择 HDR 预览环境",
        ".hdr,.exr",
        "选择 Radiance HDR 或 OpenEXR 全景图作为当前模型的光照环境。",
    )
    .await?
    else {
        return Ok(None);
    };
    Ok(read_web_sources(vec![file], HDR_TEXTURE).await?.pop())
}

#[cfg(target_arch = "wasm32")]
pub(crate) async fn read_web_sources(
    selected: Vec<web_sys::File>,
    policy: SourcePolicy,
) -> Result<Vec<ProjectImportFile>, String> {
    if selected.len() > policy.max_files {
        return Err(format!(
            "一次最多选择 {} 个文件，请分批导入",
            policy.max_files
        ));
    }
    let mut entries = Vec::with_capacity(selected.len());
    for file in selected {
        let name = file.name();
        let size = file.size();
        if !size.is_finite() || size < 0.0 || size.fract() != 0.0 || size > 9_007_199_254_740_991.0
        {
            return Err(format!("文件“{name}”的长度无效"));
        }
        entries.push((name, size as u64, file));
    }
    // Browser File objects are immutable. Validate every size before creating any ArrayBuffer.
    validate_sources(
        entries.iter().map(|(name, size, _)| (name.as_str(), *size)),
        policy,
    )?;
    let mut files = Vec::with_capacity(entries.len());
    for (name, size, file) in entries {
        let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
            .await
            .map_err(|error| format!("读取文件“{name}”失败：{error:?}"))?;
        let array = js_sys::Uint8Array::new(&value);
        if u64::from(array.length()) != size || file.size() != size as f64 {
            return Err(format!("文件“{name}”的长度与已选择文件不一致"));
        }
        files.push(ProjectImportFile {
            name,
            bytes: array.to_vec(),
        });
    }
    Ok(files)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn validate_selection<'a>(
        files: impl IntoIterator<Item = (&'a str, u64)>,
    ) -> Result<(), String> {
        validate_sources(files, IMAGES)
    }

    fn read_native_files(paths: &[std::path::PathBuf]) -> Result<Vec<ProjectImportFile>, String> {
        read_native_sources(paths, IMAGES)
    }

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
    fn svg_uses_the_source_limit_before_reading() {
        let max = cell_graphics::svg::MAX_SOURCE_BYTES as u64;
        assert!(validate_selection([("circuit.SVG", max)]).is_ok());
        assert!(
            validate_selection([("circuit.svg", max + 1)])
                .unwrap_err()
                .contains("1 MiB")
        );
        assert!(validate_selection([("photo.png", max + 1)]).is_ok());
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

    #[test]
    fn gaussian_selection_preserves_source_and_enforces_single_file_budget() {
        assert!(validate_sources([("capture.PLY", GAUSSIAN.max_file_bytes)], GAUSSIAN).is_ok());
        assert!(validate_sources([("capture.KSPLAT", GAUSSIAN.max_file_bytes)], GAUSSIAN).is_ok());
        assert!(
            validate_sources([("capture.splat", GAUSSIAN.max_file_bytes + 1)], GAUSSIAN).is_err()
        );
        assert!(validate_sources([("one.ply", 1), ("two.splat", 1)], GAUSSIAN).is_err());
        assert!(validate_sources([("mesh.glb", 1)], GAUSSIAN).is_err());
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("capture.ksplat");
        std::fs::write(&source, b"opaque source bytes").unwrap();
        let files = read_native_sources(std::slice::from_ref(&source), GAUSSIAN).unwrap();
        assert_eq!(
            files,
            vec![ProjectImportFile {
                name: "capture.ksplat".into(),
                bytes: b"opaque source bytes".to_vec(),
            }]
        );
        std::fs::File::create(&source)
            .unwrap()
            .set_len(GAUSSIAN.max_file_bytes + 1)
            .unwrap();
        assert!(
            read_native_sources(&[source], GAUSSIAN)
                .unwrap_err()
                .contains("128 MiB")
        );
        assert!(read_native_sources(&[directory.path().to_owned()], GAUSSIAN).is_err());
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
        let gaussian_link = directory.path().join("linked.ply");
        std::os::unix::fs::symlink(&source, &gaussian_link).unwrap();
        assert!(read_native_sources(&[gaussian_link], GAUSSIAN).is_err());
    }
}

#[cfg(test)]
mod document_limits_tests {
    use super::*;

    #[test]
    fn document_input_policies_cap_only_the_selected_v3_project() {
        const MIB: u64 = 1 << 20;
        let max = cell_project::PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64;
        for (name, policy) in [
            ("voice.wav", AUDIO),
            ("photo.png", IMAGES),
            ("scan.splat", GAUSSIAN),
        ] {
            assert!(validate_sources([(name, max)], policy.for_document_import(true)).is_ok());
            let error =
                validate_sources([(name, max + 1)], policy.for_document_import(true)).unwrap_err();
            assert!(error.contains(name) && error.contains("48 MiB"));
            assert!(validate_sources([(name, max + 1)], policy.for_document_import(false)).is_ok());
        }
        let limit = cell_project::PROJECT_DOCUMENT_IMPORT_MAX_BYTES as u64;
        let policy = AUDIO.for_document_import(true);
        assert!(
            validate_sources(
                [("a.wav", max), ("b.wav", max), ("c.wav", limit - 2 * max)],
                policy
            )
            .is_ok()
        );
        assert!(
            validate_sources(
                [
                    ("a.wav", max),
                    ("b.wav", max),
                    ("c.wav", limit - 2 * max + 1)
                ],
                policy
            )
            .unwrap_err()
            .contains("128 MiB")
        );
        assert!(
            validate_sources([("figure.svg", MIB + 1)], IMAGES.for_document_import(true))
                .unwrap_err()
                .contains("SVG")
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn desktop_source_metadata_rejects_the_whole_over_budget_batch() {
        let directory = tempfile::tempdir().unwrap();
        let paths = [
            directory.path().join("short.wav"),
            directory.path().join("too large.wav"),
        ];
        std::fs::write(&paths[0], [0; 1]).unwrap();
        std::fs::File::create(&paths[1])
            .unwrap()
            .set_len(cell_project::PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64 + 1)
            .unwrap();
        let error = read_native_sources(&paths, AUDIO.for_document_import(true)).unwrap_err();
        assert!(error.contains("too large.wav") && error.contains("48 MiB"));
    }
}
