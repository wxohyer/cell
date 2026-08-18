use std::{env, fs, path::PathBuf};

const LFS_POINTER_HEADER: &[u8] = b"version https://git-lfs.github.com/spec/v1";

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let fonts_dir = manifest_dir.join("assets/fonts");
    println!("cargo:rerun-if-changed={}", fonts_dir.display());

    let entries = fs::read_dir(&fonts_dir).unwrap_or_else(|error| {
        panic!(
            "failed to read EUI runtime font directory {}: {error}",
            fonts_dir.display()
        )
    });

    for entry in entries {
        let entry = entry.expect("failed to inspect an EUI runtime font entry");
        let path = entry.path();
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase);
        if !matches!(extension.as_deref(), Some("ttf" | "otf")) {
            continue;
        }

        let bytes = fs::read(&path).unwrap_or_else(|error| {
            panic!("failed to read runtime font {}: {error}", path.display())
        });
        if bytes.starts_with(LFS_POINTER_HEADER) {
            panic!(
                "EUI runtime font {} is an unresolved Git LFS pointer; materialize it with Git LFS or remove the unused font before launching the app",
                path.display()
            );
        }
        if !is_supported_sfnt(&bytes) {
            panic!(
                "EUI runtime font {} is not a materialized TrueType/OpenType font",
                path.display()
            );
        }
    }
}

fn is_supported_sfnt(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some([0x00, 0x01, 0x00, 0x00]) | Some(b"OTTO") | Some(b"true") | Some(b"ttcf")
    )
}
