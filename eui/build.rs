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
    match bytes.get(..4) {
        Some([0x00, 0x01, 0x00, 0x00]) | Some(b"OTTO") | Some(b"true") => {
            valid_sfnt_directory(bytes, 0)
        }
        Some(b"ttcf") => valid_collection_directory(bytes),
        _ => false,
    }
}

fn valid_collection_directory(bytes: &[u8]) -> bool {
    let Some(count) = read_u32(bytes, 8).map(|value| value as usize) else {
        return false;
    };
    if count == 0 || count > 1024 {
        return false;
    }
    let Some(directory_end) = 12usize.checked_add(count.saturating_mul(4)) else {
        return false;
    };
    if directory_end > bytes.len() {
        return false;
    }
    (0..count).all(|index| {
        read_u32(bytes, 12 + index * 4)
            .map(|offset| offset as usize)
            .is_some_and(|offset| valid_sfnt_directory(bytes, offset))
    })
}

fn valid_sfnt_directory(bytes: &[u8], offset: usize) -> bool {
    let Some(table_count) = read_u16(bytes, offset + 4).map(|value| value as usize) else {
        return false;
    };
    if table_count == 0 || table_count > 4096 {
        return false;
    }
    let Some(directory_end) = offset
        .checked_add(12)
        .and_then(|value| value.checked_add(table_count.saturating_mul(16)))
    else {
        return false;
    };
    if directory_end > bytes.len() {
        return false;
    }
    (0..table_count).all(|index| {
        let record = offset + 12 + index * 16;
        let Some(table_offset) = read_u32(bytes, record + 8).map(|value| value as usize) else {
            return false;
        };
        let Some(length) = read_u32(bytes, record + 12).map(|value| value as usize) else {
            return false;
        };
        table_offset
            .checked_add(length)
            .is_some_and(|end| end <= bytes.len())
    })
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let bytes: [u8; 2] = bytes.get(offset..offset + 2)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let bytes: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}
