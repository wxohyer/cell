#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen(start))]
pub fn start() {
    #[cfg(target_arch = "wasm32")]
    eui_test::web_runtime::run_app::<eui_test::ui::TestUi>("EUI 控件测试", (800, 480));

    #[cfg(not(target_arch = "wasm32"))]
    eui_test::runtime::run_app::<eui_test::ui::TestUi>("EUI 控件测试", (800, 480));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    start();
}

#[cfg(target_arch = "wasm32")]
fn main() {}
