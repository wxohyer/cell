use std::{fs, path::Path};

/// 构建校验与生成 include_bytes 常量共用的运行字体清单。
pub const RUNTIME_FONTS: &[(&str, &str)] = &[
    ("BUILTIN_FONT", "runtime/fonts/simsun.ttf"),
    ("UI_REGULAR_FONT", "runtime/fonts/inter/Inter-Regular.ttf"),
    ("UI_SEMIBOLD_FONT", "runtime/fonts/inter/Inter-SemiBold.ttf"),
    (
        "MONOSPACE_REGULAR_FONT",
        "runtime/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf",
    ),
    (
        "MONOSPACE_SEMIBOLD_FONT",
        "runtime/fonts/jetbrains-mono/JetBrainsMono-SemiBold.ttf",
    ),
    (
        "MATH_REGULAR_FONT",
        "runtime/fonts/katex/KaTeX_Main-Regular.ttf",
    ),
    (
        "MATH_ITALIC_FONT",
        "runtime/fonts/katex/KaTeX_Math-Italic.ttf",
    ),
];

/// 构建前校验清单内全部字体；缺失、LFS 指针或损坏目录均返回包含路径的错误。
pub fn validate_runtime_fonts(root: &Path) -> Result<(), String> {
    for (_, relative) in RUNTIME_FONTS {
        let path = root.join(relative);
        let bytes = fs::read(&path).map_err(|error| {
            format!(
                "failed to read required EUI font {}: {error}",
                path.display()
            )
        })?;
        if bytes.starts_with(b"version https://git-lfs.github.com/spec/v1") {
            return Err(format!(
                "required EUI font {} is an unresolved Git LFS pointer; run git lfs checkout 'eui/runtime/fonts/**'",
                path.display()
            ));
        }
        if !is_supported_sfnt(&bytes) {
            return Err(format!(
                "required EUI font {} has an invalid TrueType/OpenType directory",
                path.display()
            ));
        }
    }
    Ok(())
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
