#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !(2..=4).contains(&args.len())
        || !matches!(
            args[0].as_str(),
            "s1" | "s5"
                | "s6"
                | "s7"
                | "s9"
                | "s10"
                | "petrol-engine"
                | "effects"
                | "effects-reference"
        )
        || (args.len() == 4 && args[0] != "effects")
        || (matches!(args[0].as_str(), "effects" | "effects-reference") && args.len() < 3)
        || ((args[0] == "s9" || args[0] == "s10" || args[0] == "petrol-engine") && args.len() != 3)
    {
        return Err("usage: cell_3d_acceptance <s1|s5|s6|s7> <acceptance-output-directory> | s9 <output> <source-directory> | s10 <output> <engine-cell-v3-directory> | petrol-engine <output> <animated-glb> | effects <output> <animated-glb> [interop-directory] | effects-reference <output> <animated-glb>".into());
    }
    let output = std::path::Path::new(&args[1]);
    let path = if args[0] == "effects-reference" {
        pollster::block_on(cell_editor::effect_acceptance::generate_reference_effects(
            output,
            std::path::Path::new(&args[2]),
        ))?
    } else if args[0] == "effects" {
        pollster::block_on(cell_editor::effect_acceptance::generate_effects_acceptance(
            output,
            std::path::Path::new(&args[2]),
            args.get(3).map(std::path::Path::new),
        ))?
    } else if args[0] == "petrol-engine" {
        pollster::block_on(
            cell_editor::three_d_acceptance::generate_petrol_engine_courseware(
                output,
                std::path::Path::new(&args[2]),
            ),
        )?
    } else if args[0] == "s10" {
        pollster::block_on(cell_editor::three_d_acceptance::generate_engine_mvp(
            output,
            std::path::Path::new(&args[2]),
        ))?
    } else if args[0] == "s9" {
        pollster::block_on(cell_editor::three_d_acceptance::generate_model_library(
            output,
            std::path::Path::new(&args[2]),
        ))?
    } else if args[0] == "s7" {
        pollster::block_on(cell_editor::three_d_acceptance::generate_s7(output))?
    } else if args[0] == "s6" {
        pollster::block_on(cell_editor::three_d_acceptance::generate_s6(output))?
    } else if args[0] == "s5" {
        pollster::block_on(cell_editor::three_d_acceptance::generate_s5(output))?
    } else {
        pollster::block_on(cell_editor::three_d_acceptance::generate_s1(output))?
    };
    println!("{}", path.display());
    Ok(())
}
#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("acceptance project generation is a native Host operation");
}
