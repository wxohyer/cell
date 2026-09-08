//! Platform file selection and bounded byte reading; no project mutation happens here.
use std::{cell::RefCell, rc::Rc};

pub struct SelectedGlb {
    pub project: db::ProjectId,
    pub source_name: String,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
struct State {
    pending: bool,
    result: Option<Result<Option<SelectedGlb>, String>>,
}

#[derive(Default)]
pub struct GlbPicker(Rc<RefCell<State>>);

impl GlbPicker {
    pub fn is_pending(&self) -> bool {
        self.0.borrow().pending
    }

    pub fn poll(&self) -> Option<Result<Option<SelectedGlb>, String>> {
        let mut state = self.0.borrow_mut();
        let result = state.result.take()?;
        state.pending = false;
        Some(result)
    }

    pub fn pick(&self, project: db::ProjectId) -> bool {
        if self.is_pending() {
            return false;
        }
        self.0.borrow_mut().pending = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.0.borrow_mut().result = Some(pick_native(project));
        }
        #[cfg(target_arch = "wasm32")]
        {
            let state = self.0.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = pick_web(project).await;
                state.borrow_mut().result = Some(result);
            });
        }
        true
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_native(project: db::ProjectId) -> Result<Option<SelectedGlb>, String> {
    use std::io::Read;
    let Some(path) = rfd::FileDialog::new()
        .set_title("导入静态 GLB 模型")
        .add_filter("glTF Binary", &["glb"])
        .pick_file()
    else {
        return Ok(None);
    };
    let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(scene_editor::MAX_SELF_CONTAINED_GLB_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > scene_editor::MAX_SELF_CONTAINED_GLB_BYTES {
        return Err("模型文件超过 64 MiB 导入限制".into());
    }
    let source_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    Ok(Some(SelectedGlb {
        project,
        source_name,
        bytes,
    }))
}

#[cfg(target_arch = "wasm32")]
async fn pick_web(project: db::ProjectId) -> Result<Option<SelectedGlb>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("导入静态 GLB 模型")
        .add_filter("glTF Binary", &["glb"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let size = file.inner().size();
    if !size.is_finite() || size < 0. || size > scene_editor::MAX_SELF_CONTAINED_GLB_BYTES as f64 {
        return Err("模型文件超过 64 MiB 导入限制".into());
    }
    // rfd's convenience read has no preallocation budget or rejection result. Read the already
    // size-checked immutable File's ArrayBuffer directly, and propagate a failed browser read.
    let value = wasm_bindgen_futures::JsFuture::from(file.inner().array_buffer())
        .await
        .map_err(|e| format!("读取模型失败：{e:?}"))?;
    let array = js_sys::Uint8Array::new(&value);
    if u64::from(array.length()) > scene_editor::MAX_SELF_CONTAINED_GLB_BYTES
        || f64::from(array.length()) != size
    {
        return Err("模型文件长度与已选择文件不一致".into());
    }
    Ok(Some(SelectedGlb {
        project,
        source_name: file.file_name(),
        bytes: array.to_vec(),
    }))
}
