mod ui;

fn main() {
    eui_test::runtime::run_app::<ui::EcsDemoUi>("EUI ECS Demo", (960, 600));
}
