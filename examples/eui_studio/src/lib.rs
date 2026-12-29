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
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn take_web_bundled_fonts() -> Option<WebBundledFonts> {
    WEB_BUNDLED_FONTS.with(|slot| slot.borrow_mut().take())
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
        set_startup_status("fonts", "正在加载字体资源…");
        let urls = [
            "./fonts/Inter-Regular.ttf",
            "./fonts/Inter-SemiBold.ttf",
            "./fonts/JetBrainsMono-Regular.ttf",
            "./fonts/JetBrainsMono-SemiBold.ttf",
            "./fonts/NotoSansSC-Regular.ttf",
        ];
        let mut results: Vec<Result<Vec<u8>, String>> = Vec::with_capacity(urls.len());
        // Parallel fetch via Promise::all so all fonts load in one RTT without embedding in WASM.
        let promises = js_sys::Array::new();
        for url in urls {
            promises.push(&window.fetch_with_str(url));
        }
        let responses = match wasm_bindgen_futures::JsFuture::from(js_sys::Promise::all(&promises)).await {
            Ok(val) => js_sys::Array::from(&val),
            Err(err) => {
                set_startup_status("font-error", &format!("字体资源加载失败: {err:?}"));
                return;
            }
        };
        let buf_promises = js_sys::Array::new();
        for (i, url) in urls.iter().enumerate() {
            use wasm_bindgen::JsCast;
            let resp: Result<web_sys::Response, _> = responses.get(i as u32).dyn_into();
            match resp {
                Ok(r) if r.ok() => match r.array_buffer() {
                    Ok(p) => {
                        buf_promises.push(&p);
                    }
                    Err(err) => {
                        set_startup_status("font-error", &format!("读取字体缓冲失败 {url}: {err:?}"));
                        return;
                    }
                },
                Ok(r) => {
                    set_startup_status("font-error", &format!("字体 HTTP {}：{url}", r.status()));
                    return;
                }
                Err(_) => {
                    set_startup_status("font-error", &format!("无效的字体响应：{url}"));
                    return;
                }
            }
        }
        let buffers = match wasm_bindgen_futures::JsFuture::from(js_sys::Promise::all(&buf_promises)).await {
            Ok(val) => js_sys::Array::from(&val),
            Err(err) => {
                set_startup_status("font-error", &format!("字体字节读取失败: {err:?}"));
                return;
            }
        };
        for i in 0..urls.len() {
            results.push(Ok(js_sys::Uint8Array::new(&buffers.get(i as u32)).to_vec()));
        }
        let mut iter = results.into_iter().filter_map(Result::ok);
        let (Some(inter_regular), Some(inter_semibold), Some(jb_mono_regular), Some(jb_mono_semibold), Some(noto_sans_sc_regular)) =
            (iter.next(), iter.next(), iter.next(), iter.next(), iter.next())
        else {
            set_startup_status("font-error", "字体资源数量不匹配");
            return;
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
        let _ = run_app::<EuiStudio>(
            WindowSpec::new("EUI Studio — 声明式组件库与演练场", (1600, 1000))
                .with_min_size(960, 680)
                .with_title_bar_overlay(),
        );
    });
    Ok(())
}
