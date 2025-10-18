use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use log::info;

fn main() -> Result<()> {
    env_logger::init();
    let output_override = parse_args()?;
    pollster::block_on(run(output_override))
}

fn parse_args() -> Result<Option<PathBuf>> {
    let mut args = env::args().skip(1);

    if let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                std::process::exit(0);
            }
            "-o" | "--output" => {
                let path = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--output expects a path"))?;
                if args.next().is_some() {
                    bail!("unexpected trailing arguments");
                }
                return Ok(Some(PathBuf::from(path)));
            }
            other => {
                if args.next().is_some() {
                    bail!("unexpected trailing arguments");
                }
                return Ok(Some(PathBuf::from(other)));
            }
        }
    }

    Ok(None)
}

fn print_usage() {
    println!("Usage: cargo run -p altas --example pipeline [--output <dir>]");
    println!("\nWhen no output directory is provided the generated assets are written to");
    println!("{}/target/ui-preview", env!("CARGO_MANIFEST_DIR"));
}

fn default_output_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/ui-preview")
}

async fn run(output_override: Option<PathBuf>) -> Result<()> {
    info!("Generating gradient textures into render/assets/gradients ...");
    render::assets::generate_gradients()
        .await
        .context("failed to generate gradients")?;

    info!("Generating SDF textures into render/assets/sdfs ...");
    render::assets::generate_sdfs()
        .await
        .context("failed to generate SDF textures")?;

    let output_dir = output_override.unwrap_or_else(default_output_dir);
    prepare_output_dir(&output_dir)?;
    info!(
        "Generating UI atlas assets into {} ...",
        output_dir.display()
    );
    let result = render::assets::generate_ui_assets_into(&output_dir)
        .await
        .context("failed to generate UI assets")?;

    info!(
        "Generated {} UI assets; atlas saved to {} (GPU: {}).",
        result.asset_count,
        result.atlas_path.display(),
        if result.used_gpu { "yes" } else { "no" }
    );

    Ok(())
}

fn prepare_output_dir(path: &Path) -> Result<()> {
    if path.exists() {
        fs::remove_dir_all(path).with_context(|| format!("failed to clean {}", path.display()))?;
    }
    fs::create_dir_all(path).with_context(|| format!("failed to create {}", path.display()))?;
    Ok(())
}
