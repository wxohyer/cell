use std::{env, fs, path::PathBuf};

#[path = "../eui/build_support/font_validation.rs"]
mod font_validation;

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let assets_root = manifest.parent().expect("workspace root").join("eui");
    println!(
        "cargo:rerun-if-changed={}",
        assets_root.join("build_support/font_validation.rs").display()
    );
    for (_, relative) in font_validation::RUNTIME_FONTS {
        println!(
            "cargo:rerun-if-changed={}",
            assets_root.join(relative).display()
        );
    }
    font_validation::validate_runtime_fonts(&assets_root).unwrap_or_else(|error| panic!("{error}"));
    let mut source = String::new();
    for (name, relative) in font_validation::RUNTIME_FONTS {
        source.push_str(&format!(
            "const {name}: &[u8] = include_bytes!({:?});\n",
            assets_root.join(relative)
        ));
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("build output directory"));
    fs::write(output.join("bundled_fonts.rs"), source).expect("write validated font includes");
}
