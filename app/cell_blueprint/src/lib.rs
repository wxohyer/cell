use anyhow::Result;

pub fn run() -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        env_logger::init();
        log::info!("cell_blueprint desktop bootstrap started");
    }

    #[cfg(target_arch = "wasm32")]
    {
        console_log::init_with_level(log::Level::Info).unwrap();
        log::info!("cell_blueprint web bootstrap started");
    }

    log::info!("cell_blueprint ready");
    Ok(())
}

pub fn blueprint_status() -> &'static str {
    "cell_blueprint initialized"
}
