//! Windowless product Command measurement host; enabled only in the QA feature.
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let result = std::env::args_os()
        .nth(1)
        .ok_or_else(|| "usage: cell_read_scale_benchmark CONFIG.json".to_owned())
        .and_then(|path| {
            cell_editor::read_scale_benchmark::run_native(std::path::Path::new(&path))
        });
    if let Err(error) = result {
        eprintln!("read-scale failed: {error}");
        std::process::exit(1);
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    panic!(
        "the Native read-scale CLI is unavailable on Web; use the run_web read_scale_command query entry"
    );
}
