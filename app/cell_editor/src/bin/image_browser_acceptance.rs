#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err(
            "usage: cell_image_browser_acceptance <new-project.cell> <new-source-directory>".into(),
        );
    }
    let report = pollster::block_on(cell_editor::image_browser_acceptance::generate(
        std::path::Path::new(&args[0]),
        std::path::Path::new(&args[1]),
    ))?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("image acceptance project generation is a native Host operation");
}
