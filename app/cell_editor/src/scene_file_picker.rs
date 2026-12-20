//! Platform file selection and bounded byte reading; no project mutation happens here.
use std::{cell::RefCell, rc::Rc};

pub struct SelectedGltf {
    pub project: db::ProjectId,
    pub destination: Option<cell_project::ProjectEntryRef>,
    pub source: crate::gltf_source::GltfSource,
}

#[derive(Default)]
struct State {
    pending: bool,
    result: Option<Result<Option<SelectedGltf>, String>>,
}

#[derive(Default)]
pub struct GltfPicker(Rc<RefCell<State>>);

impl GltfPicker {
    pub fn is_pending(&self) -> bool {
        self.0.borrow().pending
    }

    pub fn poll(&self) -> Option<Result<Option<SelectedGltf>, String>> {
        let mut state = self.0.borrow_mut();
        let result = state.result.take()?;
        state.pending = false;
        Some(result)
    }

    pub fn pick(&self, project: db::ProjectId) -> bool {
        self.pick_into(project, None)
    }

    pub fn pick_into(
        &self,
        project: db::ProjectId,
        destination: Option<cell_project::ProjectEntryRef>,
    ) -> bool {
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
    destination: Option<cell_project::ProjectEntryRef>,
) -> Result<Option<SelectedGltf>, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_title("导入 glTF / GLB 模型")
        .add_filter("glTF 2.0", &["glb", "gltf"])
        .pick_file()
    else {
        return Ok(None);
    };
    Ok(Some(SelectedGltf {
        project,
        destination,
        source: crate::gltf_source::GltfSource::read_native(&path)?,
    }))
}

#[cfg(target_arch = "wasm32")]
async fn pick_web(
    project: db::ProjectId,
    destination: Option<cell_project::ProjectEntryRef>,
) -> Result<Option<SelectedGltf>, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("导入 glTF / GLB 模型")
        .add_filter("glTF 2.0", &["glb", "gltf"])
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
    Ok(Some(SelectedGltf {
        project,
        destination,
        source: crate::gltf_source::GltfSource::self_contained(array.to_vec(), file.file_name()),
    }))
}
