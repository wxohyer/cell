use eui_test::{retainer::RetainerCacheUi, runtime};

fn main() {
    runtime::run_app::<RetainerCacheUi>("RetainerPanel 缓存捕获测试", (1200, 720));
}
