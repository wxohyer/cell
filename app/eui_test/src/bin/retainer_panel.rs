use eui_test::{retainer::RetainerPanelUi, runtime};

fn main() {
    runtime::run_app::<RetainerPanelUi>("RetainerPanel 缓存测试", (1200, 720));
}
