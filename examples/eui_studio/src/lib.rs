pub mod code_block;
pub mod declarative_assemble;
pub mod frame_effects_lab;
pub mod inspect_tool;
pub mod pages;
pub mod registry;
pub mod shell;
pub mod studio_widgets;
pub mod surface_lab;

#[cfg(test)]
mod tests;

use eui_winit::{WindowSpec, run_app};
use shell::EuiStudio;

#[cfg(target_arch = "wasm32")]
pub(crate) struct WebBundledFonts {
    pub inter_regular: Vec<u8>,
    pub inter_semibold: Vec<u8>,
    pub jb_mono_regular: Vec<u8>,
    pub jb_mono_semibold: Vec<u8>,
    pub noto_sans_sc_regular: Vec<u8>,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static WEB_BUNDLED_FONTS: std::cell::RefCell<Option<WebBundledFonts>> =
        const { std::cell::RefCell::new(None) };
    static WEB_ICON_PACK: std::cell::RefCell<Option<cell_icons::IconPack>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn take_web_bundled_fonts() -> Option<WebBundledFonts> {
    WEB_BUNDLED_FONTS.with(|slot| slot.borrow_mut().take())
}

pub(crate) fn load_builtin_icon_pack() -> Result<cell_icons::IconPack, cell_icons::IconError> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        cell_icons::builtin::pack()
    }
    #[cfg(target_arch = "wasm32")]
    {
        WEB_ICON_PACK.with(|slot| {
            slot.borrow().clone().ok_or_else(|| {
                cell_icons::IconError::Missing("web icon pack not loaded yet".into())
            })
        })
    }
}

#[cfg(target_arch = "wasm32")]
fn set_startup_status(stage: &str, text: &str) {
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Some(el) = doc.get_element_by_id("workbench-startup-status") {
            let _ = el.set_attribute("data-stage", stage);
        }
        if let Some(el) = doc.get_element_by_id("workbench-startup-status-text") {
            el.set_text_content(Some(text));
        }
    }
}

#[cfg(target_arch = "wasm32")]
async fn fetch_urls_parallel(
    window: &web_sys::Window,
    urls: &[String],
) -> Result<Vec<Vec<u8>>, String> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    let promises = js_sys::Array::new();
    for url in urls {
        promises.push(&window.fetch_with_str(url));
    }
    let responses = JsFuture::from(js_sys::Promise::all(&promises))
        .await
        .map_err(|err| format!("fetch batch failed: {err:?}"))?;
    let responses = js_sys::Array::from(&responses);
    let buf_promises = js_sys::Array::new();
    for (i, url) in urls.iter().enumerate() {
        let resp: web_sys::Response = responses
            .get(i as u32)
            .dyn_into()
            .map_err(|_| format!("invalid Response for {url}"))?;
        if !resp.ok() {
            return Err(format!("HTTP {} for {url}", resp.status()));
        }
        let p = resp
            .array_buffer()
            .map_err(|err| format!("array_buffer failed for {url}: {err:?}"))?;
        buf_promises.push(&p);
    }
    let buffers = JsFuture::from(js_sys::Promise::all(&buf_promises))
        .await
        .map_err(|err| format!("array_buffer await failed: {err:?}"))?;
    let buffers = js_sys::Array::from(&buffers);
    let mut out = Vec::with_capacity(urls.len());
    for i in 0..urls.len() {
        out.push(js_sys::Uint8Array::new(&buffers.get(i as u32)).to_vec());
    }
    Ok(out)
}

#[cfg(target_arch = "wasm32")]
async fn fetch_web_icon_pack(
    window: &web_sys::Window,
    manifest_bytes: Vec<u8>,
) -> Result<cell_icons::IconPack, String> {
    let manifest_json = std::str::from_utf8(&manifest_bytes)
        .map_err(|err| format!("icon manifest UTF-8 error: {err}"))?;
    let value: serde_json::Value = serde_json::from_str(manifest_json)
        .map_err(|err| format!("icon manifest JSON error: {err}"))?;
    let mut seen = std::collections::BTreeSet::<String>::new();
    if let Some(icons) = value.get("icons").and_then(|v| v.as_array()) {
        for entry in icons {
            if let Some(path) = entry
                .get("source")
                .and_then(|s| s.get("path"))
                .and_then(|p| p.as_str())
            {
                seen.insert(path.to_owned());
            }
            if let Some(variants) = entry.get("variants").and_then(|v| v.as_array()) {
                for variant in variants {
                    if let Some(path) = variant
                        .get("source")
                        .and_then(|s| s.get("path"))
                        .and_then(|p| p.as_str())
                    {
                        seen.insert(path.to_owned());
                    }
                }
            }
        }
    }
    let paths: Vec<String> = seen.into_iter().collect();
    let mut map = std::collections::HashMap::<String, std::sync::Arc<[u8]>>::with_capacity(paths.len());
    // Bounded concurrency avoids overwhelming browser connection pools on HTTP/1.1.
    const BATCH_SIZE: usize = 24;
    for chunk in paths.chunks(BATCH_SIZE) {
        let urls: Vec<String> = chunk
            .iter()
            .map(|p| format!("./icons/cell/{p}"))
            .collect();
        let blobs = fetch_urls_parallel(window, &urls).await?;
        for (path, bytes) in chunk.iter().zip(blobs) {
            map.insert(path.clone(), std::sync::Arc::from(bytes));
        }
    }
    cell_icons::IconPack::from_manifest(manifest_json, |path| {
        map.get(path)
            .cloned()
            .ok_or_else(|| cell_icons::IconError::Missing(path.to_owned()))
    })
    .map_err(|err| format!("icon pack validation failed: {err}"))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn run() -> anyhow::Result<()> {
    run_app::<EuiStudio>(
        WindowSpec::new("EUI Studio — 声明式组件库与演练场", (1600, 1000))
            .with_min_size(960, 680)
            .with_title_bar_overlay(),
    )
}

#[cfg(target_arch = "wasm32")]
pub fn run() -> anyhow::Result<()> {
    wasm_bindgen_futures::spawn_local(async move {
        let Some(window) = web_sys::window() else {
            return;
        };
        set_startup_status("fonts", "正在加载字体与图标资源…");
        let initial_urls = [
            "./fonts/Inter-Regular.ttf".to_owned(),
            "./fonts/Inter-SemiBold.ttf".to_owned(),
            "./fonts/JetBrainsMono-Regular.ttf".to_owned(),
            "./fonts/JetBrainsMono-SemiBold.ttf".to_owned(),
            "./fonts/NotoSansSC-Regular.ttf".to_owned(),
            "./icons/cell/manifest.json".to_owned(),
        ];
        let mut initial = match fetch_urls_parallel(&window, &initial_urls).await {
            Ok(v) => v.into_iter(),
            Err(err) => {
                set_startup_status("font-error", &format!("资源加载失败: {err}"));
                return;
            }
        };
        let (
            Some(inter_regular),
            Some(inter_semibold),
            Some(jb_mono_regular),
            Some(jb_mono_semibold),
            Some(noto_sans_sc_regular),
            Some(icon_manifest),
        ) = (
            initial.next(),
            initial.next(),
            initial.next(),
            initial.next(),
            initial.next(),
            initial.next(),
        )
        else {
            set_startup_status("font-error", "启动资源数量不匹配");
            return;
        };
        let icon_pack = match fetch_web_icon_pack(&window, icon_manifest).await {
            Ok(pack) => pack,
            Err(err) => {
                set_startup_status("font-error", &format!("图标包加载失败: {err}"));
                return;
            }
        };
        WEB_BUNDLED_FONTS.with(|slot| {
            *slot.borrow_mut() = Some(WebBundledFonts {
                inter_regular,
                inter_semibold,
                jb_mono_regular,
                jb_mono_semibold,
                noto_sans_sc_regular,
            });
        });
        WEB_ICON_PACK.with(|slot| {
            *slot.borrow_mut() = Some(icon_pack);
        });
        let _ = run_app::<EuiStudio>(
            WindowSpec::new("EUI Studio — 声明式组件库与演练场", (1600, 1000))
                .with_min_size(960, 680)
                .with_title_bar_overlay(),
        );
    });
    Ok(())
}
