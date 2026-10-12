//! Offline generation from reviewed, repository-owned branding SVGs (including filters).
//! Does not change the restricted SVG support in the runtime icon registry.
use std::{fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/app");
    let output = root.join("generated");
    fs::create_dir_all(&output)?;
    for name in [
        "app-dark",
        "app-light",
        "primary",
        "flat-blue",
        "current-color",
        "small",
    ] {
        let bytes = fs::read(root.join(format!("source/cell-icon-{name}.svg")))?;
        let options = resvg::usvg::Options {
            style_sheet: Some("svg { color: #2F6DF2; }".into()),
            ..Default::default()
        };
        let tree = resvg::usvg::Tree::from_data(&bytes, &options)?;
        let sizes: &[u32] = if matches!(name, "app-dark" | "app-light") {
            &[16, 32, 64, 128, 180, 192, 256, 512, 1024]
        } else {
            &[16, 24, 32, 48, 256, 512]
        };
        for &size in sizes {
            let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).ok_or("invalid size")?;
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(
                    size as f32 / tree.size().width(),
                    size as f32 / tree.size().height(),
                ),
                &mut pixmap.as_mut(),
            );
            pixmap.save_png(output.join(format!("cell-icon-{name}-{size}.png")))?;
        }
    }
    println!("Generated application icons in {}", output.display());
    Ok(())
}
