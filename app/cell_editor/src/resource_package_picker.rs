//! External file IO only; project reads/writes belong to the project package commands.
use std::sync::{Arc, Mutex};

const MAX_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) struct SelectedPackage {
    pub project: db::ProjectId,
    pub destination: cell_project::ProjectEntryRef,
    pub revision: cell_project::ProjectRevision,
    pub bytes: Vec<u8>,
}

pub(crate) enum PackageFileResult {
    Import(Option<SelectedPackage>),
    Saved(bool),
    Published(bool),
    #[cfg(not(target_arch = "wasm32"))]
    RuntimeSelected(Option<crate::publication_delivery::NativeOutput>),
    #[cfg(not(target_arch = "wasm32"))]
    ResourceSelected(Option<crate::resource_exchange_delivery::NativeOutput>),
}

#[derive(Clone, Copy)]
enum ExportKind {
    Resources,
    Runtime,
}
impl ExportKind {
    fn extension(self) -> &'static str {
        match self {
            Self::Resources => "cellpack",
            Self::Runtime => "cellapp",
        }
    }
    fn file_name(self) -> &'static str {
        match self {
            Self::Resources => "Resources.cellpack",
            Self::Runtime => "Project.cellapp",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Resources => "Cell 资源包",
            Self::Runtime => "Cell 已发布项目",
        }
    }
    fn result(self, saved: bool) -> PackageFileResult {
        match self {
            Self::Resources => PackageFileResult::Saved(saved),
            Self::Runtime => PackageFileResult::Published(saved),
        }
    }
}

#[derive(Default)]
struct State {
    pending: bool,
    result: Option<Result<PackageFileResult, String>>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    test_save_selection: Option<Option<std::path::PathBuf>>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    test_save_requests: usize,
}

#[derive(Default)]
pub(crate) struct ResourcePackagePicker(Arc<Mutex<State>>);

impl ResourcePackagePicker {
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn select_next_save_for_test(&self, path: Option<std::path::PathBuf>) {
        let mut state = self.0.lock().unwrap();
        assert!(
            state.test_save_selection.is_none(),
            "one test choice per request"
        );
        state.test_save_selection = Some(path);
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn save_requests_for_test(&self) -> usize {
        self.0.lock().unwrap().test_save_requests
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn hold_pending_for_test(&self) {
        let mut state = self.0.lock().unwrap();
        assert!(!state.pending && state.result.is_none());
        state.pending = true;
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn finish_held_pending_for_test(&self) {
        let mut state = self.0.lock().unwrap();
        assert!(state.pending && state.result.is_none());
        state.result = Some(Ok(PackageFileResult::Saved(false)));
    }
    pub fn is_pending(&self) -> bool {
        self.0.lock().unwrap().pending
    }
    pub fn poll(&self) -> Option<Result<PackageFileResult, String>> {
        let mut state = self.0.lock().unwrap();
        let result = state.result.take()?;
        state.pending = false;
        Some(result)
    }
    pub fn pick(
        &self,
        project: db::ProjectId,
        destination: cell_project::ProjectEntryRef,
        revision: cell_project::ProjectRevision,
    ) {
        if self.is_pending() {
            return;
        }
        self.0.lock().unwrap().pending = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Native dialogs stay on the main thread; reading a large archive does not.
            let path = rfd::FileDialog::new()
                .set_title("导入 Cell 资源包")
                .add_filter("Cell 资源包", &["cellpack"])
                .pick_file();
            if let Some(path) = path {
                self.dispatch_native(move || {
                    read_native(&path).map(|bytes| {
                        PackageFileResult::Import(Some(SelectedPackage {
                            project,
                            destination,
                            revision,
                            bytes,
                        }))
                    })
                });
            } else {
                self.0.lock().unwrap().result = Some(Ok(PackageFileResult::Import(None)));
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let state = self.0.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = pick_web(project, destination, revision).await;
                state.lock().unwrap().result = Some(result);
            });
        }
    }
    pub fn save(&self, bytes: Vec<u8>) {
        self.save_as(bytes, ExportKind::Resources);
    }
    #[cfg(target_arch = "wasm32")]
    pub fn save_runtime(&self, bytes: Vec<u8>) {
        self.save_as(bytes, ExportKind::Runtime);
    }
    /// Native Runtime export chooses a location only. The original Session-bound
    /// artifact and final installation stay with the Controller delivery lane.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn choose_runtime_output(&self) {
        if self.is_pending() {
            return;
        }
        self.0.lock().unwrap().pending = true;
        let choose = || {
            rfd::FileDialog::new()
                .set_title("保存已发布项目（请选择新文件）")
                .set_file_name("Project.cellapp")
                .add_filter("Cell 已发布项目", &["cellapp"])
                .save_file()
        };
        #[cfg(test)]
        let path = {
            let choice = {
                let mut state = self.0.lock().unwrap();
                let choice = state.test_save_selection.take();
                if choice.is_some() {
                    state.test_save_requests += 1;
                }
                choice
            };
            choice.unwrap_or_else(choose)
        };
        #[cfg(not(test))]
        let path = choose();
        let result = path
            .map(|mut path| {
                if path.extension().is_none() {
                    path.set_extension("cellapp");
                }
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("cellapp"))
                {
                    return Err("已发布项目必须保存为 .cellapp 文件".to_owned());
                }
                let path = path
                    .into_os_string()
                    .into_string()
                    .map_err(|_| "发布输出路径必须是 UTF-8，不能使用有损路径".to_owned())?;
                let output = crate::publication_delivery::NativeOutput {
                    path,
                    overwrite: false,
                };
                output.validate().map_err(|error| error.to_string())?;
                Ok(output)
            })
            .transpose()
            .map(PackageFileResult::RuntimeSelected);
        self.0.lock().unwrap().result = Some(result);
    }
    /// Native resource export chooses a location only. The original Session-bound
    /// artifact and final installation stay with the Controller delivery lane.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn choose_resource_output(&self) {
        if self.is_pending() {
            return;
        }
        self.0.lock().unwrap().pending = true;
        let choose = || {
            rfd::FileDialog::new()
                .set_title("保存资源包（请选择新文件）")
                .set_file_name("Resources.cellpack")
                .add_filter("Cell 资源包", &["cellpack"])
                .save_file()
        };
        #[cfg(test)]
        let path = {
            let choice = {
                let mut state = self.0.lock().unwrap();
                let choice = state.test_save_selection.take();
                if choice.is_some() {
                    state.test_save_requests += 1;
                }
                choice
            };
            choice.unwrap_or_else(choose)
        };
        #[cfg(not(test))]
        let path = choose();
        let result = path
            .map(|mut path| {
                if path.extension().is_none() {
                    path.set_extension("cellpack");
                }
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("cellpack"))
                {
                    return Err("资源包必须保存为 .cellpack 文件".to_owned());
                }
                let path = path
                    .into_os_string()
                    .into_string()
                    .map_err(|_| "发布输出路径必须是 UTF-8，不能使用有损路径".to_owned())?;
                let output = crate::resource_exchange_delivery::NativeOutput {
                    path,
                    overwrite: false,
                };
                output.validate().map_err(|error| error.to_string())?;
                Ok(output)
            })
            .transpose()
            .map(PackageFileResult::ResourceSelected);
        self.0.lock().unwrap().result = Some(result);
    }
    fn save_as(&self, bytes: Vec<u8>, kind: ExportKind) {
        if self.is_pending() {
            return;
        }
        self.0.lock().unwrap().pending = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let choose = || {
                rfd::FileDialog::new()
                    .set_title(match kind {
                        ExportKind::Resources => "将资源包保存到项目外",
                        ExportKind::Runtime => "保存已发布项目",
                    })
                    .set_file_name(kind.file_name())
                    .add_filter(kind.label(), &[kind.extension()])
                    .save_file()
            };
            #[cfg(all(test, not(target_arch = "wasm32")))]
            let path = {
                let choice = {
                    let mut state = self.0.lock().unwrap();
                    let choice = state.test_save_selection.take();
                    if choice.is_some() {
                        state.test_save_requests += 1;
                    }
                    choice
                };
                // Unconfigured tests retain the real dialog behavior, never a
                // silent fake success. The one-time seam replaces selection only.
                choice.unwrap_or_else(choose)
            };
            #[cfg(not(test))]
            let path = choose();
            if let Some(mut path) = path {
                if path.extension().is_none() {
                    path.set_extension(kind.extension());
                }
                self.dispatch_native(move || {
                    validate_export_path(&path)?;
                    if matches!(kind, ExportKind::Runtime)
                        && !path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("cellapp"))
                    {
                        return Err("已发布项目必须保存为 .cellapp 文件".into());
                    }
                    write_package_atomically(&path, &bytes)
                        .map_err(|e| format!("保存文件失败：{e}"))?;
                    Ok(kind.result(true))
                });
            } else {
                self.0.lock().unwrap().result = Some(Ok(kind.result(false)));
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let state = self.0.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = save_web(bytes, kind).await;
                state.lock().unwrap().result = Some(result);
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn dispatch_native(
        &self,
        operation: impl FnOnce() -> Result<PackageFileResult, String> + Send + 'static,
    ) {
        let state = self.0.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("cell-resource-package-file".into())
            .spawn(move || {
                let result = operation();
                state.lock().unwrap().result = Some(result);
            })
        {
            self.0.lock().unwrap().result = Some(Err(format!("无法启动资源包文件任务：{error}")));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_native(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if !std::fs::metadata(path)
        .map_err(|e| e.to_string())?
        .is_file()
    {
        return Err("请选择普通资源包文件".into());
    }
    let file = std::fs::File::open(path).map_err(|e| format!("读取资源包失败：{e}"))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("请选择普通资源包文件".into());
    }
    if metadata.len() > MAX_BYTES {
        return Err("资源包超过 512 MiB 输入上限".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("资源包超过 512 MiB 输入上限".into());
    }
    Ok(bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn write_package_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let name = format!(
        ".cell-export-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let temporary = path.with_file_name(name);
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_export_path(path: &std::path::Path) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or("保存位置无效")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if parent.ancestors().any(|p| {
        p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cell"))
    }) {
        return Err("请选择 .cell 项目文件夹以外的位置保存文件".into());
    }
    // Resolve existing targets as well so a symlink cannot write into a project.
    if let Ok(target) = path.canonicalize()
        && target.ancestors().any(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("cell"))
        })
    {
        return Err("保存位置指向项目内部，请选择项目外的位置".into());
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
async fn pick_web(
    project: db::ProjectId,
    destination: cell_project::ProjectEntryRef,
    revision: cell_project::ProjectRevision,
) -> Result<PackageFileResult, String> {
    let Some(file) =
        crate::web_resource_file_dialog::select_file("导入 Cell 资源包", ".cellpack").await?
    else {
        return Ok(PackageFileResult::Import(None));
    };
    let size = file.size();
    if !size.is_finite() || size < 0.0 || size > MAX_BYTES as f64 {
        return Err("资源包超过 512 MiB 输入上限".into());
    }
    let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|e| format!("读取资源包失败：{e:?}"))?;
    let data = js_sys::Uint8Array::new(&value);
    if f64::from(data.length()) != size {
        return Err("资源包读取长度不一致".into());
    }
    Ok(PackageFileResult::Import(Some(SelectedPackage {
        project,
        destination,
        revision,
        bytes: data.to_vec(),
    })))
}

#[cfg(target_arch = "wasm32")]
async fn save_web(bytes: Vec<u8>, kind: ExportKind) -> Result<PackageFileResult, String> {
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    fn error(value: JsValue) -> String {
        format!("资源包下载失败：{value:?}")
    }
    // Every exit, including DOM setup failure and cancellation, removes both the dialog
    // and its Blob URL. A completed download is initiated before this guard is dropped.
    struct DownloadDialog {
        dialog: web_sys::HtmlDialogElement,
        url: String,
    }
    impl Drop for DownloadDialog {
        fn drop(&mut self) {
            self.dialog.close();
            self.dialog.remove();
            let _ = web_sys::Url::revoke_object_url(&self.url);
        }
    }
    let window = web_sys::window().ok_or("浏览器页面不可用")?;
    let document = window.document().ok_or("浏览器页面不可用")?;
    let dialog: web_sys::HtmlDialogElement = document
        .create_element("dialog")
        .map_err(error)?
        .dyn_into()
        .map_err(|value: web_sys::Element| error(value.into()))?;
    dialog.set_id("cell-package-export-dialog");
    dialog
        .set_attribute("aria-labelledby", "cell-package-export-title")
        .map_err(error)?;
    dialog
        .set_attribute("aria-describedby", "cell-package-export-help")
        .map_err(error)?;
    dialog.set_inner_html(r#"
      <style>
        #cell-package-export-dialog { color:#e1e7ef; background:#1b2027; border:1px solid #3a4554;
          border-radius:10px; padding:28px; width:440px; max-width:calc(100vw - 80px);
          font:14px/1.6 system-ui,sans-serif; box-shadow:0 18px 70px #0009; }
        #cell-package-export-dialog::backdrop { background:#0009; }
        #cell-package-export-dialog h2 { margin:0 0 14px; font-size:20px; }
        #cell-package-export-dialog p { margin:0 0 12px; color:#aab6c7; }
        #cell-package-export-dialog .actions { display:flex; gap:12px; justify-content:flex-end; margin-top:24px; }
        #cell-package-export-dialog button, #cell-package-export-dialog a { font:inherit;
          padding:8px 16px; cursor:pointer; border:1px solid #465464; border-radius:5px;
          background:#262e38; color:#e1e7ef; text-decoration:none; }
        #cell-package-export-dialog :focus-visible { outline:2px solid #75c5ff; outline-offset:3px; }
        #cell-package-export-dialog #cell-package-export-download { background:#39a9ed; border-color:#39a9ed; color:#081b29; }
      </style>
      <h2 id="cell-package-export-title">导出资源包</h2>
      <p id="cell-package-export-help">资源包已准备好，包含选中的资源及其依赖。点击下载后，由浏览器保存到本机；请将文件保存在项目文件夹外。</p>
      <div class="actions">
        <button id="cell-package-export-cancel" type="button">取消</button>
        <a id="cell-package-export-download" download="Resources.cellpack" autofocus>下载资源包</a>
      </div>
    "#);
    if matches!(kind, ExportKind::Runtime) {
        if let Some(title) = dialog
            .query_selector("#cell-package-export-title")
            .map_err(error)?
        {
            title.set_text_content(Some("保存已发布项目"));
        }
        if let Some(help) = dialog
            .query_selector("#cell-package-export-help")
            .map_err(error)?
        {
            help.set_text_content(Some("已发布项目已准备好。点击下载保存 .cellapp 文件；未保存的编辑草稿不包含在内。Web 目标包仍需网页运行器加载。"));
        }
    }
    let download: web_sys::HtmlElement = dialog
        .query_selector("#cell-package-export-download")
        .map_err(error)?
        .ok_or("下载按钮不可用")?
        .dyn_into()
        .map_err(|value: web_sys::Element| error(value.into()))?;
    download
        .set_attribute("download", kind.file_name())
        .map_err(error)?;
    if matches!(kind, ExportKind::Runtime) {
        download.set_text_content(Some("下载已发布项目"));
    }
    let cancel_button: web_sys::HtmlElement = dialog
        .query_selector("#cell-package-export-cancel")
        .map_err(error)?
        .ok_or("取消按钮不可用")?
        .dyn_into()
        .map_err(|value: web_sys::Element| error(value.into()))?;
    let url = {
        let parts = js_sys::Array::new();
        parts.push(&js_sys::Uint8Array::from(bytes.as_slice()));
        let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).map_err(error)?;
        web_sys::Url::create_object_url_with_blob(&blob).map_err(error)?
    };
    drop(bytes);
    let guard = DownloadDialog {
        dialog: dialog.clone(),
        url,
    };
    download.set_attribute("href", &guard.url).map_err(error)?;
    document
        .body()
        .ok_or("浏览器页面不可用")?
        .append_child(&dialog)
        .map_err(error)?;
    let key_listener =
        Closure::<dyn FnMut(web_sys::Event)>::new(|event: web_sys::Event| event.stop_propagation());
    dialog
        .add_event_listener_with_callback("keydown", key_listener.as_ref().unchecked_ref())
        .map_err(error)?;
    let mut listeners = None;
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let downloaded = resolve.clone();
        let window = window.clone();
        let clicked = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            event.stop_propagation();
            // Keep the genuine anchor default action and user activation. Wait one browser
            // task before revoking the URL, so the download can acquire the Blob first.
            let complete = downloaded.bind1(&JsValue::NULL, &true.into());
            if window
                .set_timeout_with_callback_and_timeout_and_arguments_0(complete.unchecked_ref(), 0)
                .is_err()
            {
                let _ = downloaded.call1(&JsValue::NULL, &true.into());
            }
        });
        let cancelled = resolve.clone();
        let cancel = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            event.prevent_default();
            event.stop_propagation();
            let _ = cancelled.call1(&JsValue::NULL, &false.into());
        });
        download.set_onclick(Some(clicked.as_ref().unchecked_ref()));
        cancel_button.set_onclick(Some(cancel.as_ref().unchecked_ref()));
        dialog.set_oncancel(Some(cancel.as_ref().unchecked_ref()));
        listeners = Some((clicked, cancel));
    });
    let result = match dialog.show_modal() {
        Ok(()) => wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(error),
        Err(value) => Err(error(value)),
    };
    download.set_onclick(None);
    cancel_button.set_onclick(None);
    dialog.set_oncancel(None);
    let _ = dialog
        .remove_event_listener_with_callback("keydown", key_listener.as_ref().unchecked_ref());
    drop(listeners);
    drop(key_listener);
    drop(guard);
    result.map(|value| kind.result(value.as_bool() == Some(true)))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn resource_package_export_stays_outside_projects() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Demo.cell");
        std::fs::create_dir_all(project.join("Content")).unwrap();
        assert!(validate_export_path(&dir.path().join("Demo.cellpack")).is_ok());
        assert!(validate_export_path(&project.join("Content/Demo.cellpack")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&project, dir.path().join("alias")).unwrap();
            assert!(validate_export_path(&dir.path().join("alias/Demo.cellpack")).is_err());
        }
    }

    #[test]
    fn legacy_package_writer_replaces_complete_file_and_cleans_failed_temporary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Project.cellapp");
        assert!(validate_export_path(&path).is_ok());
        write_package_atomically(&path, b"old complete package").unwrap();
        write_package_atomically(&path, b"new complete package").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new complete package");
        // A failed atomic install cannot remove the pre-existing target or leave
        // a partial package next to it.
        let blocked = dir.path().join("Blocked.cellapp");
        std::fs::create_dir(&blocked).unwrap();
        assert!(write_package_atomically(&blocked, b"candidate").is_err());
        assert!(blocked.is_dir());
        assert_eq!(std::fs::read(&path).unwrap(), b"new complete package");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(matches!(
            ExportKind::Runtime.result(false),
            PackageFileResult::Published(false)
        ));
        let project = dir.path().join("Source.cell");
        std::fs::create_dir(&project).unwrap();
        assert!(validate_export_path(&project.join("Project.cellapp")).is_err());
    }

    #[test]
    fn resource_package_file_worker_preserves_bytes_and_consumes_one_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Resources.cellpack");
        write_package_atomically(&path, b"old archive").unwrap();
        let picker = ResourcePackagePicker::default();
        picker.0.lock().unwrap().pending = true;
        let worker_path = path.clone();
        picker.dispatch_native(move || {
            write_package_atomically(&worker_path, b"new archive")
                .map_err(|error| error.to_string())?;
            assert_eq!(read_native(&worker_path)?, b"new archive");
            Ok(PackageFileResult::Saved(true))
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(result) = picker.poll() {
                assert!(matches!(result, Ok(PackageFileResult::Saved(true))));
                break;
            }
            assert!(picker.is_pending());
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(!picker.is_pending());
        assert!(picker.poll().is_none());
        assert_eq!(std::fs::read(path).unwrap(), b"new archive");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn resource_package_file_read_rejects_non_files_and_oversize() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_native(dir.path()).is_err());
        let path = dir.path().join("oversize.cellpack");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(read_native(&path).unwrap_err().contains("512 MiB"));
    }
}
