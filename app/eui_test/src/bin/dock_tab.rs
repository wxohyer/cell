use eui_test::{dock::DockTabUi, runtime};

fn main() {
    runtime::run_app::<DockTabUi>("Dock 面板与标签页测试", (1200, 720));
}
