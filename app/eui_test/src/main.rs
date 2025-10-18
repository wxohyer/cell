mod runtime;
mod ui;

use runtime::run_app;
use ui::TestUi;

fn main() {
    env_logger::init();

    run_app("EUI 控件测试", (800, 480), TestUi::new);
}
