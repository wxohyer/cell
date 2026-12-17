//! Browser file selection only. A visible modal renews user activation through a real
//! DOM button; no canvas callback opens the native chooser implicitly.
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

fn error(value: JsValue) -> String {
    format!("文件选择失败：{value:?}")
}

pub(crate) async fn select_file(
    title: &str,
    accept: &str,
) -> Result<Option<web_sys::File>, String> {
    select_file_with_help(
        title,
        accept,
        "请选择本机文件。选择后开始读取并导入到当前项目。",
    )
    .await
}

pub(crate) async fn select_file_with_help(
    title: &str,
    accept: &str,
    help: &str,
) -> Result<Option<web_sys::File>, String> {
    Ok(select_files_impl(title, accept, help, false)
        .await?
        .and_then(|mut files| files.pop()))
}

pub(crate) async fn select_files(
    title: &str,
    accept: &str,
    help: &str,
) -> Result<Option<Vec<web_sys::File>>, String> {
    select_files_impl(title, accept, help, true).await
}

async fn select_files_impl(
    title: &str,
    accept: &str,
    help: &str,
    multiple: bool,
) -> Result<Option<Vec<web_sys::File>>, String> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or("浏览器页面不可用")?;
    if document
        .get_element_by_id("cell-resource-file-dialog")
        .is_some()
    {
        return Err("请先完成或取消当前文件选择".into());
    }
    let dialog: web_sys::HtmlDialogElement = document
        .create_element("dialog")
        .map_err(error)?
        .dyn_into()
        .map_err(|value: web_sys::Element| error(value.into()))?;
    dialog.set_id("cell-resource-file-dialog");
    dialog
        .set_attribute("aria-labelledby", "cell-resource-file-title")
        .map_err(error)?;
    dialog
        .set_attribute("aria-describedby", "cell-resource-file-help")
        .map_err(error)?;
    dialog.set_inner_html(r#"
      <style>
        #cell-resource-file-dialog { color:#e1e7ef; background:#1b2027; border:1px solid #3a4554;
          border-radius:10px; padding:28px; width:440px; max-width:calc(100vw - 80px);
          font:14px/1.6 system-ui,sans-serif; box-shadow:0 18px 70px #0009; }
        #cell-resource-file-dialog::backdrop { background:#0009; }
        #cell-resource-file-dialog h2 { margin:0 0 14px; font-size:20px; }
        #cell-resource-file-dialog p { margin:0 0 12px; color:#aab6c7; }
        #cell-resource-file-dialog .actions { display:flex; gap:12px; justify-content:flex-end; margin-top:24px; }
        #cell-resource-file-dialog button { font:inherit; padding:8px 16px; cursor:pointer;
          border:1px solid #465464; border-radius:5px; background:#262e38; color:#e1e7ef; }
        #cell-resource-file-dialog button:focus-visible { outline:2px solid #75c5ff; outline-offset:3px; }
        #cell-resource-file-dialog #cell-resource-file-choose { background:#39a9ed; border-color:#39a9ed; color:#081b29; }
      </style>
      <h2 id="cell-resource-file-title"></h2>
      <p id="cell-resource-file-help"></p>
      <div class="actions">
        <button id="cell-resource-file-cancel" type="button">取消</button>
        <button id="cell-resource-file-choose" type="button" autofocus>选择文件…</button>
      </div>
    "#);
    dialog
        .query_selector("#cell-resource-file-title")
        .map_err(error)?
        .ok_or("文件选择标题不可用")?
        .set_text_content(Some(title));
    dialog
        .query_selector("#cell-resource-file-help")
        .map_err(error)?
        .ok_or("文件选择说明不可用")?
        .set_text_content(Some(help));
    let choose: web_sys::HtmlElement = dialog
        .query_selector("#cell-resource-file-choose")
        .map_err(error)?
        .ok_or("文件选择按钮不可用")?
        .dyn_into()
        .map_err(|value: web_sys::Element| error(value.into()))?;
    let cancel_button: web_sys::HtmlElement = dialog
        .query_selector("#cell-resource-file-cancel")
        .map_err(error)?
        .ok_or("取消按钮不可用")?
        .dyn_into()
        .map_err(|value: web_sys::Element| error(value.into()))?;
    let input: web_sys::HtmlInputElement = document
        .create_element("input")
        .map_err(error)?
        .dyn_into()
        .map_err(|value: web_sys::Element| error(value.into()))?;
    input.set_id("cell-resource-file-input");
    input.set_type("file");
    input.set_accept(accept);
    input.set_multiple(multiple);
    input.set_hidden(true);
    dialog.append_child(&input).map_err(error)?;
    let picker_input = input.clone();
    let choose_listener =
        Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            event.stop_propagation();
            picker_input.click();
        });
    let key_listener =
        Closure::<dyn FnMut(web_sys::Event)>::new(|event: web_sys::Event| event.stop_propagation());
    let mut listeners = None;
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let selected = resolve.clone();
        let changed = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            event.stop_propagation();
            let _ = selected.call1(&JsValue::NULL, &true.into());
        });
        let cancelled = resolve.clone();
        let cancel = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            event.prevent_default();
            event.stop_propagation();
            let _ = cancelled.call1(&JsValue::NULL, &false.into());
        });
        input.set_onchange(Some(changed.as_ref().unchecked_ref()));
        input.set_oncancel(Some(cancel.as_ref().unchecked_ref()));
        dialog.set_oncancel(Some(cancel.as_ref().unchecked_ref()));
        cancel_button.set_onclick(Some(cancel.as_ref().unchecked_ref()));
        listeners = Some((changed, cancel));
    });
    choose.set_onclick(Some(choose_listener.as_ref().unchecked_ref()));
    // No await until every callback is installed. Cleanup is shared by successful selection,
    // cancellation, modal setup errors and rejected browser promises.
    let result = async {
        dialog
            .add_event_listener_with_callback("keydown", key_listener.as_ref().unchecked_ref())
            .map_err(error)?;
        document
            .body()
            .ok_or("浏览器页面不可用")?
            .append_child(&dialog)
            .map_err(error)?;
        dialog.show_modal().map_err(error)?;
        let result = wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(error)?;
        if result.as_bool() != Some(true) {
            return Ok(None);
        }
        let Some(files) = input.files() else {
            return Ok(None);
        };
        // Only acquire a bounded set of immutable handles. The import policy checks
        // each byte extent and the batch budget before allocating an ArrayBuffer.
        let max = if multiple {
            crate::image_file_picker::MAX_FILES
        } else {
            1
        };
        if files.length() as usize > max {
            return Err(format!("一次最多选择 {max} 个文件，请分批导入"));
        }
        Ok(Some(
            (0..files.length()).filter_map(|i| files.get(i)).collect(),
        ))
    }
    .await;
    choose.set_onclick(None);
    cancel_button.set_onclick(None);
    input.set_onchange(None);
    input.set_oncancel(None);
    dialog.set_oncancel(None);
    let _ = dialog
        .remove_event_listener_with_callback("keydown", key_listener.as_ref().unchecked_ref());
    dialog.close();
    dialog.remove();
    drop(listeners);
    drop(choose_listener);
    drop(key_listener);
    result
}
