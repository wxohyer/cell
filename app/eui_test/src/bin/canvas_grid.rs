use eui_test::{grid_canvas::GridCanvasUi, runtime};

fn main() {
    runtime::run_app::<GridCanvasUi>("Canvas Grid 测试", (1280, 720));
}
