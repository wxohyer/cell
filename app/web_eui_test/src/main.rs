#[cfg(target_arch = "wasm32")]
use std::sync::Arc;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::spawn_local;
#[cfg(target_arch = "wasm32")]
use web_sys::HtmlCanvasElement;
#[cfg(target_arch = "wasm32")]
use winit::{dpi::PhysicalSize, event_loop::EventLoop, window::WindowBuilder};

#[cfg(target_arch = "wasm32")]
fn start_web() {
    console_error_panic_hook::set_once();
    console_log::init_with_level(log::Level::Info).ok();

    let event_loop = EventLoop::new().expect("failed to create event loop");

    let window = {
        use winit::platform::web::WindowBuilderExtWebSys;

        let document = web_sys::window()
            .expect("window not available")
            .document()
            .expect("document not available");
        let canvas = document
            .get_element_by_id("canvas")
            .expect("missing canvas element")
            .dyn_into::<HtmlCanvasElement>()
            .expect("element with id=canvas is not a canvas");

        Arc::new(
            WindowBuilder::new()
                .with_canvas(Some(canvas))
                .with_inner_size(PhysicalSize::new(800, 480))
                .with_title("EUI 控件测试")
                .build(&event_loop)
                .expect("failed to build window"),
        )
    };

    spawn_local(async move {
        if let Err(err) = eui_test::run(event_loop, window).await {
            log::error!("event loop exited with error: {err}");
        }
    });
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn start() {
    start_web();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}
