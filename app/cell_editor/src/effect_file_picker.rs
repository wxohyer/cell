//! Narrow platform selection adapter. It returns bounded source bytes, never writes a project.
use std::{cell::RefCell, rc::Rc};
pub(crate) struct SelectedEffect {
    pub project: db::ProjectId,
    pub destination: cell_project::ProjectEntryRef,
    pub name: String,
    pub bytes: Vec<u8>,
}
#[derive(Default)]
struct State {
    pending: bool,
    result: Option<Result<Option<SelectedEffect>, String>>,
}
#[derive(Default)]
pub(crate) struct EffectPicker(Rc<RefCell<State>>);
impl EffectPicker {
    pub fn is_pending(&self) -> bool {
        self.0.borrow().pending
    }
    pub fn poll(&self) -> Option<Result<Option<SelectedEffect>, String>> {
        let mut state = self.0.borrow_mut();
        let result = state.result.take()?;
        state.pending = false;
        Some(result)
    }
    pub fn pick(&self, project: db::ProjectId, destination: cell_project::ProjectEntryRef) -> bool {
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
#[cfg(not(target_arch = "wasm32"))]
fn pick_native(
    project: db::ProjectId,
    destination: cell_project::ProjectEntryRef,
) -> Result<Option<SelectedEffect>, String> {
    use std::io::Read;
    let Some(path) = rfd::FileDialog::new()
        .set_title("导入特效 · 引用当前项目中的 Texture / Model 资源")
        .add_filter("Cell Effect", &["celleffect"])
        .pick_file()
    else {
        return Ok(None);
    };
    let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let limit = cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64;
    if file.metadata().map_err(|e| e.to_string())?.len() > limit {
        return Err("特效文件超过1MiB".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("特效文件读取时超过预算".into());
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("文件名不是UTF-8")?
        .to_owned();
    Ok(Some(SelectedEffect {
        project,
        destination,
        name,
        bytes,
    }))
}
#[cfg(target_arch = "wasm32")]
async fn pick_web(
    project: db::ProjectId,
    destination: cell_project::ProjectEntryRef,
) -> Result<Option<SelectedEffect>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("导入 Cell Effect")
        .add_filter("Cell Effect", &["celleffect"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let size = file.inner().size();
    if !size.is_finite() || size < 0. || size > cell_3d::asset::MAX_DESCRIPTOR_BYTES as f64 {
        return Err("特效文件超过1MiB".into());
    }
    let value = wasm_bindgen_futures::JsFuture::from(file.inner().array_buffer())
        .await
        .map_err(|e| format!("读取特效失败：{e:?}"))?;
    let array = js_sys::Uint8Array::new(&value);
    if f64::from(array.length()) != size {
        return Err("读取长度与选择的文件不一致".into());
    }
    Ok(Some(SelectedEffect {
        project,
        destination,
        name: file.file_name(),
        bytes: array.to_vec(),
    }))
}
