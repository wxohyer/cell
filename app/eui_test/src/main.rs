use eui_test::{runtime, ui::TestUi};

fn main() {
    runtime::run_app::<TestUi>("EUI 控件测试", (1100, 700));
}
