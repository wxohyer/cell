mod main_frame;
mod preview;
mod runtime;

fn main() {
    runtime::run_app::<main_frame::MainFrameLayout>(
        "MainFrame - EUI Declarative Layout Validation",
        (1280, 800),
    );
}
