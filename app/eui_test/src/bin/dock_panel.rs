#[path = "../dock_ui.rs"]
mod dock_ui;
#[path = "../runtime.rs"]
mod runtime;

use dock_ui::DockUi;
use runtime::run_app;

fn main() {
    env_logger::init();

    run_app("Dock Panel & Tab 测试", (1180, 720), DockUi::new);
}
