use app::CellApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    env_logger::init();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([960.0, 640.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Cell",
        native_options,
        Box::new(|cc| Box::new(CellApp::new(cc))),
    )
}
