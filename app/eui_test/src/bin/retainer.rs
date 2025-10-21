use eui_test::{retainer::RetainerTestUi, runtime};

fn main() {
    runtime::run_app::<RetainerTestUi>("RetainerPanel 缓存测试", (960, 600));
}
