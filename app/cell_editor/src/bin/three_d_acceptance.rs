#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 2 || args[0] != "s1" {
        return Err("usage: cell_3d_acceptance s1 <acceptance-output-directory>".into());
    }
    let path = pollster::block_on(cell_editor::three_d_acceptance::generate_s1(
        std::path::Path::new(&args[1]),
    ))?;
    println!("{}", path.display());
    Ok(())
}
#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("acceptance project generation is a native Host operation");
}
