//! Bounded external-file input. Project acceptance belongs to the shared import command.
use cell_storage::CancellationToken;
use std::sync::{Arc, Mutex};

const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct SelectedFunctionPackage {
    pub project: db::ProjectId,
    pub destination: cell_project::ProjectEntryRef,
    pub revision: cell_project::ProjectRevision,
    pub name: String,
    pub bytes: Vec<u8>,
}

type PickResult = Result<Option<SelectedFunctionPackage>, String>;
#[derive(Default)]
struct State {
    pending: bool,
    cancellation: CancellationToken,
    result: Option<PickResult>,
}

#[derive(Default)]
pub(crate) struct FunctionPackagePicker(Arc<Mutex<State>>);
impl FunctionPackagePicker {
    pub fn is_pending(&self) -> bool {
        self.0.lock().unwrap().pending
    }
    pub fn poll(&self) -> Option<PickResult> {
        let mut state = self.0.lock().unwrap();
        let result = state.result.take()?;
        state.pending = false;
        Some(if state.cancellation.is_cancelled() {
            Ok(None)
        } else {
            result
        })
    }
    pub fn cancel(&self) {
        self.0.lock().unwrap().cancellation.cancel();
    }
    pub fn pick(
        &self,
        project: db::ProjectId,
        destination: cell_project::ProjectEntryRef,
        revision: cell_project::ProjectRevision,
    ) {
        let cancellation = {
            let mut state = self.0.lock().unwrap();
            if state.pending {
                return;
            }
            state.pending = true;
            state.cancellation = CancellationToken::default();
            state.cancellation.clone()
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Native dialog creation remains on the UI thread; only bounded FD reads run here.
            let path = rfd::FileDialog::new()
                .set_title("导入外部函数包")
                .add_filter("Cell 函数包", &["cellfn"])
                .pick_file();
            let Some(path) = path else {
                self.0.lock().unwrap().result = Some(Ok(None));
                return;
            };
            let state = self.0.clone();
            let worker = std::thread::Builder::new()
                .name("cell-function-package-file".into())
                .spawn(move || {
                    let result = (|| {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .ok_or("函数包文件名无效")?
                            .to_owned();
                        let bytes = read_native(&path, &cancellation)?;
                        Ok(Some(SelectedFunctionPackage {
                            project,
                            destination,
                            revision,
                            name,
                            bytes,
                        }))
                    })();
                    state.lock().unwrap().result = Some(result);
                });
            if let Err(error) = worker {
                self.0.lock().unwrap().result = Some(Err(format!("无法启动函数包读取：{error}")));
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let state = self.0.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = pick_web(project, destination, revision, cancellation).await;
                state.lock().unwrap().result = Some(result);
            });
        }
    }
}
impl Drop for FunctionPackagePicker {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn check_cancel(cancellation: &CancellationToken) -> Result<(), String> {
    if cancellation.is_cancelled() {
        Err("函数包读取已取消".into())
    } else {
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read_native(
    path: &std::path::Path,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, String> {
    use std::io::Read;
    check_cancel(cancellation)?;
    if !std::fs::metadata(path)
        .map_err(|e| e.to_string())?
        .is_file()
    {
        return Err("请选择普通 .cellfn 文件".into());
    }
    let mut file = std::fs::File::open(path).map_err(|e| format!("读取函数包失败：{e}"))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("请选择普通 .cellfn 文件".into());
    }
    if metadata.len() == 0 || metadata.len() > MAX_BYTES {
        return Err("函数包必须非空且不超过 16 MiB".into());
    }
    let expected = metadata.len() as usize;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(expected)
        .map_err(|_| "无法分配函数包读取缓冲区")?;
    let mut chunk = [0u8; 64 * 1024];
    loop {
        check_cancel(cancellation)?;
        let limit = chunk.len().min(expected.saturating_sub(bytes.len()) + 1);
        let read = file.read(&mut chunk[..limit]).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        if bytes.len() + read > expected {
            return Err("函数包在读取期间增长，请重新选择".into());
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    check_cancel(cancellation)?;
    if bytes.len() != expected {
        return Err("函数包在读取期间截断，请重新选择".into());
    }
    Ok(bytes)
}

#[cfg(target_arch = "wasm32")]
async fn pick_web(
    project: db::ProjectId,
    destination: cell_project::ProjectEntryRef,
    revision: cell_project::ProjectRevision,
    cancellation: CancellationToken,
) -> PickResult {
    let Some(file) =
        crate::web_resource_file_dialog::select_file("导入外部函数包", ".cellfn").await?
    else {
        return Ok(None);
    };
    check_cancel(&cancellation)?;
    let size = file.size();
    if !size.is_finite() || size <= 0.0 || size > MAX_BYTES as f64 {
        return Err("函数包必须非空且不超过 16 MiB".into());
    }
    let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|e| format!("读取函数包失败：{e:?}"))?;
    check_cancel(&cancellation)?;
    let bytes = js_sys::Uint8Array::new(&value);
    if f64::from(bytes.length()) != size {
        return Err("函数包读取长度不一致".into());
    }
    Ok(Some(SelectedFunctionPackage {
        project,
        destination,
        revision,
        name: file.name(),
        bytes: bytes.to_vec(),
    }))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn function_package_file_read_is_bounded_and_cancellable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.cellfn");
        let token = CancellationToken::default();
        assert!(read_native(dir.path(), &token).is_err());
        std::fs::write(&path, b"bounded package input").unwrap();
        assert_eq!(
            read_native(&path, &token).unwrap(),
            b"bounded package input"
        );
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(read_native(&path, &token).unwrap_err().contains("16 MiB"));
        token.cancel();
        assert!(read_native(&path, &token).unwrap_err().contains("取消"));
    }
    #[test]
    fn cancelled_picker_discards_result_and_consumes_receipt_once() {
        let picker = FunctionPackagePicker::default();
        {
            let mut state = picker.0.lock().unwrap();
            state.pending = true;
            state.result = Some(Err("late read failure".into()));
        }
        picker.cancel();
        assert!(matches!(picker.poll(), Some(Ok(None))));
        assert!(!picker.is_pending());
        assert!(picker.poll().is_none());
    }
}
