//! Browser folder selection only. Validation/publication belongs to Project lifecycle commands.
use cell_project::{
    PROJECT_IMPORT_MAX_BYTES, PROJECT_IMPORT_MAX_FILE_BYTES, PROJECT_IMPORT_MAX_FILES,
    ProjectImportFileEntry, ProjectImportRequest,
};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::{JsCast, closure::Closure};

#[derive(Default)]
struct State {
    pending: bool,
    result: Option<Result<Option<ProjectImportRequest>, String>>,
    progress: Option<String>,
}
#[derive(Default)]
pub(crate) struct ProjectImportPicker(Rc<RefCell<State>>);
impl ProjectImportPicker {
    pub fn is_pending(&self) -> bool {
        self.0.borrow().pending
    }
    pub fn poll(&self) -> Option<Result<Option<ProjectImportRequest>, String>> {
        let mut state = self.0.borrow_mut();
        let result = state.result.take()?;
        state.pending = false;
        state.progress = None;
        Some(result)
    }
    pub fn take_progress(&self) -> Option<String> {
        self.0.borrow_mut().progress.take()
    }
    pub fn pick(&self) -> Result<(), String> {
        if self.is_pending() {
            return Err("项目导入正在进行".into());
        }
        let document = web_sys::window()
            .and_then(|w| w.document())
            .ok_or("浏览器页面不可用")?;
        let input: web_sys::HtmlInputElement = document
            .create_element("input")
            .map_err(js_error)?
            .dyn_into()
            .map_err(|e: web_sys::Element| js_error(e.into()))?;
        if !js_sys::Reflect::has(input.as_ref(), &"webkitdirectory".into()).map_err(js_error)? {
            return Err("此浏览器不支持选择项目文件夹，请使用支持目录选择的浏览器".into());
        }
        input.set_type("file");
        input.set_id("cell-project-import-files");
        input.set_multiple(true);
        input
            .set_attribute("webkitdirectory", "")
            .map_err(js_error)?;
        input
            .set_attribute("aria-label", "导入本机 Cell 项目文件夹")
            .map_err(js_error)?;
        input.set_hidden(true);
        let dialog: web_sys::HtmlDialogElement = document
            .create_element("dialog")
            .map_err(js_error)?
            .dyn_into()
            .map_err(|e: web_sys::Element| js_error(e.into()))?;
        dialog.set_id("cell-project-import-dialog");
        dialog
            .set_attribute("aria-labelledby", "cell-project-import-title")
            .map_err(js_error)?;
        dialog
            .set_attribute("aria-describedby", "cell-project-import-help")
            .map_err(js_error)?;
        dialog.set_inner_html(r#"
          <style>
            #cell-project-import-dialog { color:#e1e7ef; background:#1b2027; border:1px solid #3a4554;
              border-radius:10px; padding:28px; width:440px; max-width:calc(100vw - 80px);
              font:14px/1.6 system-ui,sans-serif; box-shadow:0 18px 70px #0009; }
            #cell-project-import-dialog::backdrop { background:#0009; }
            #cell-project-import-dialog h2 { margin:0 0 14px; font-size:20px; }
            #cell-project-import-dialog p { margin:0 0 12px; color:#aab6c7; }
            #cell-project-import-dialog .actions { display:flex; gap:12px; justify-content:flex-end; margin-top:24px; }
            #cell-project-import-dialog button { font:inherit; padding:8px 16px; cursor:pointer;
              border:1px solid #465464; border-radius:5px; background:#262e38; color:#e1e7ef; }
            #cell-project-import-dialog button:focus-visible { outline:2px solid #75c5ff; outline-offset:3px; }
            #cell-project-import-dialog #cell-project-import-choose { background:#39a9ed; border-color:#39a9ed; color:#081b29; }
          </style>
          <h2 id="cell-project-import-title">导入本机项目</h2>
          <div id="cell-project-import-help">
            <p>请选择完整的 <strong>.cell 项目文件夹</strong>。</p>
            <p>选择目录后开始导入。项目将保存在当前浏览器中，可从“打开项目”再次进入。</p>
          </div>
          <div class="actions">
            <button id="cell-project-import-cancel" type="button">取消</button>
            <button id="cell-project-import-choose" type="button" autofocus>选择项目目录…</button>
          </div>
        "#);
        dialog.append_child(&input).map_err(js_error)?;
        let choose: web_sys::HtmlElement = dialog
            .query_selector("#cell-project-import-choose")
            .map_err(js_error)?
            .ok_or("目录选择按钮不可用")?
            .dyn_into()
            .map_err(|e: web_sys::Element| js_error(e.into()))?;
        let cancel_button: web_sys::HtmlElement = dialog
            .query_selector("#cell-project-import-cancel")
            .map_err(js_error)?
            .ok_or("取消按钮不可用")?
            .dyn_into()
            .map_err(|e: web_sys::Element| js_error(e.into()))?;
        let picker_input = input.clone();
        let choose_listener =
            Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                event.stop_propagation();
                // A genuine DOM click renews transient user activation even when the canvas menu
                // command arrived asynchronously. A blocked chooser leaves this visible retry UI.
                picker_input.click();
            });
        choose.set_onclick(Some(choose_listener.as_ref().unchecked_ref()));
        let key_listener = Closure::<dyn FnMut(web_sys::Event)>::new(|event: web_sys::Event| {
            event.stop_propagation()
        });
        dialog
            .add_event_listener_with_callback("keydown", key_listener.as_ref().unchecked_ref())
            .map_err(js_error)?;
        document
            .body()
            .ok_or("浏览器页面不可用")?
            .append_child(&dialog)
            .map_err(js_error)?;
        if let Err(error) = dialog.show_modal() {
            dialog.remove();
            return Err(js_error(error));
        }
        // Keep listeners alive until either the chooser or visible dialog resolves.
        let mut listeners = None;
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            let selected = resolve.clone();
            let changed = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
                let _ = selected.call1(&wasm_bindgen::JsValue::NULL, &true.into());
            });
            let cancelled = resolve.clone();
            let cancel = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                event.prevent_default();
                let _ = cancelled.call1(&wasm_bindgen::JsValue::NULL, &false.into());
            });
            input.set_onchange(Some(changed.as_ref().unchecked_ref()));
            input.set_oncancel(Some(cancel.as_ref().unchecked_ref()));
            dialog.set_oncancel(Some(cancel.as_ref().unchecked_ref()));
            cancel_button.set_onclick(Some(cancel.as_ref().unchecked_ref()));
            listeners = Some((changed, cancel));
        });
        self.0.borrow_mut().pending = true;
        let state = self.0.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let selected = wasm_bindgen_futures::JsFuture::from(promise).await;
            let files = input.files();
            input.set_onchange(None);
            input.set_oncancel(None);
            choose.set_onclick(None);
            cancel_button.set_onclick(None);
            dialog.set_oncancel(None);
            let _ = dialog.remove_event_listener_with_callback(
                "keydown",
                key_listener.as_ref().unchecked_ref(),
            );
            dialog.close();
            dialog.remove();
            drop(listeners);
            drop(choose_listener);
            drop(key_listener);
            let result = match selected {
                Ok(value) if value.as_bool() == Some(true) => match files {
                    Some(files) if files.length() > 0 => read_folder(files, &state).await.map(Some),
                    _ => Ok(None),
                },
                Ok(_) => Ok(None),
                Err(error) => Err(js_error(error)),
            };
            state.borrow_mut().result = Some(result);
        });
        Ok(())
    }
}
fn js_error(error: wasm_bindgen::JsValue) -> String {
    format!("读取项目文件夹失败：{error:?}")
}
async fn read_folder(
    files: web_sys::FileList,
    state: &Rc<RefCell<State>>,
) -> Result<ProjectImportRequest, String> {
    if files.length() as usize > PROJECT_IMPORT_MAX_FILES {
        return Err("项目文件数量超过导入上限".into());
    }
    let mut entries = Vec::new();
    let mut total = 0u64;
    let mut root = None;
    for index in 0..files.length() {
        let file = files.get(index).ok_or("选择的文件已失效")?;
        let path = js_sys::Reflect::get(file.as_ref(), &"webkitRelativePath".into())
            .map_err(js_error)?
            .as_string()
            .ok_or("浏览器未返回目录相对路径")?;
        let (folder, relative) = path
            .split_once('/')
            .ok_or("请选择完整的 .cell 项目文件夹")?;
        if !folder.to_ascii_lowercase().ends_with(".cell") || relative.is_empty() {
            return Err("请选择以 .cell 结尾的完整项目文件夹，而不是 Content 或外层目录".into());
        }
        if root.as_deref().is_some_and(|old| old != folder) {
            return Err("一次只能导入一个项目文件夹".into());
        }
        root = Some(folder.to_owned());
        if !cell_project::project_import_includes_path(relative) {
            continue;
        }
        let size = file.size();
        if !size.is_finite() || size < 0. || size > PROJECT_IMPORT_MAX_FILE_BYTES as f64 {
            return Err(format!("项目文件过大：{relative}"));
        }
        total = total.checked_add(size as u64).ok_or("项目过大")?;
        if total > PROJECT_IMPORT_MAX_BYTES {
            return Err("项目超过 512 MiB 导入上限".into());
        }
        entries.push((relative.to_owned(), file, size as u64));
    }
    if !entries.iter().any(|(p, _, _)| p == "project.json")
        || !entries.iter().any(|(p, _, _)| p == ".cell/HEAD.json")
    {
        return Err(
            "项目不完整：需要 project.json 和隐藏的 .cell 文件夹，请选择整个 .cell 项目目录".into(),
        );
    }
    let count = entries.len();
    let mut request = ProjectImportRequest {
        files: Vec::with_capacity(count),
    };
    for (index, (relative_path, file, size)) in entries.into_iter().enumerate() {
        state.borrow_mut().progress = Some(format!("正在读取项目：{}/{} 个文件", index + 1, count));
        let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
            .await
            .map_err(|error| {
                format!(
                    "项目文件读取失败：{relative_path}。请在桌面端保存后重试。{}",
                    js_error(error)
                )
            })?;
        let array = js_sys::Uint8Array::new(&value);
        if u64::from(array.length()) != size {
            return Err(format!("项目文件读取长度不一致：{relative_path}"));
        }
        request.files.push(ProjectImportFileEntry {
            relative_path,
            bytes: array.to_vec(),
        });
    }
    Ok(request)
}
