use crate::CellApp;
use eframe::WebRunner;
use log::LevelFilter;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    eframe::WebLogger::init(LevelFilter::Debug).ok();

    spawn_local(async move {
        let web_options = eframe::WebOptions::default();
        WebRunner::new()
            .start(
                "cell_canvas",
                web_options,
                Box::new(|cc| Box::new(CellApp::new(cc))),
            )
            .await
            .expect("failed to start eframe");
    });

    Ok(())
}
