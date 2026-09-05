#[path = "../build_support/font_validation.rs"]
mod font_validation;

use font_validation::{RUNTIME_FONTS, validate_runtime_fonts};
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("eui-font-gate-{}", uuid::Uuid::new_v4()));
        // A bounded SFNT directory with one table; validation does not parse glyph outlines.
        let mut sfnt = vec![0u8; 32];
        sfnt[..4].copy_from_slice(&[0, 1, 0, 0]);
        sfnt[4..6].copy_from_slice(&1u16.to_be_bytes());
        sfnt[20..24].copy_from_slice(&28u32.to_be_bytes());
        sfnt[24..28].copy_from_slice(&4u32.to_be_bytes());
        for (_, name) in RUNTIME_FONTS {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &sfnt).unwrap();
        }
        Self(root)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn validates_all_required_fonts_including_nested_paths() {
    let fixture = Fixture::new();
    assert_eq!(validate_runtime_fonts(&fixture.0), Ok(()));
    assert_eq!(
        validate_runtime_fonts(&PathBuf::from(env!("CARGO_MANIFEST_DIR"))),
        Ok(())
    );
}

#[test]
fn rejects_pointer_missing_and_corrupt_nested_font_with_its_path() {
    for (_, name) in RUNTIME_FONTS
        .iter()
        .filter(|(_, path)| path.matches('/').count() > 2)
    {
        let fixture = Fixture::new();
        let path = fixture.0.join(name);
        fs::write(&path, b"version https://git-lfs.github.com/spec/v1\n").unwrap();
        let error = validate_runtime_fonts(&fixture.0).unwrap_err();
        assert!(
            error.contains(name) && error.contains("Git LFS pointer"),
            "{error}"
        );
        fs::remove_file(&path).unwrap();
        let error = validate_runtime_fonts(&fixture.0).unwrap_err();
        assert!(
            error.contains(name) && error.contains("failed to read"),
            "{error}"
        );
        fs::write(&path, [0, 1, 0, 0]).unwrap();
        let error = validate_runtime_fonts(&fixture.0).unwrap_err();
        assert!(error.contains(name) && error.contains("invalid"), "{error}");
    }
}
