mod runtime;
mod ui;

fn main() {
    runtime::run_app::<ui::EcsDemoUi>("EUI ECS Demo", (960, 600));
}
