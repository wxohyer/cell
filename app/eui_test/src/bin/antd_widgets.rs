use eui_test::{antd::AntdWidgetsUi, runtime};

fn main() {
    runtime::run_app::<AntdWidgetsUi>("Ant Design 风格组件测试", (960, 640));
}
