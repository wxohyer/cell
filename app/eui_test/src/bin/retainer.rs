use eui_test::{retainer::RetainerUi, runtime};

fn main() {
    runtime::run_app::<RetainerUi>("RetainerPanel 缓存捕捉测试", (1280, 720));
}
