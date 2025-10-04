use eframe::egui::{self, Color32};

pub struct CellApp {
    counter: i32,
    last_message: String,
}

impl CellApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            counter: 0,
            last_message: String::from("Ready"),
        }
    }
}

impl eframe::App for CellApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
            ui.heading("Cell MVP");
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("-1").clicked() {
                    self.counter -= 1;
                    self.last_message = format!("Counter decreased to {}", self.counter);
                }
                ui.label(format!("Counter: {}", self.counter));
                if ui.button("+1").clicked() {
                    self.counter += 1;
                    self.last_message = format!("Counter increased to {}", self.counter);
                }
            });

            if ui.button("Log message").clicked() {
                log::info!("User clicked log button at counter {}", self.counter);
                self.last_message = format!("Logged at {}", self.counter);
            }

            ui.separator();
            ui.colored_label(Color32::LIGHT_BLUE, &self.last_message);
        });
    }
}
