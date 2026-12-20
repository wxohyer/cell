//! Cell 外部内容资源定位、清单协议与校验读取底座。

pub mod error;
pub mod locator;
pub mod manifest;
pub mod registry;
pub mod security;

pub use error::ContentError;
pub use locator::{CONTENT_DIR_ENV, ContentLayer, ContentRootLocator, ResolvedContentRoots, USER_CONTENT_DIR_ENV};
pub use manifest::{
    CatalogIndex, ContentAvailability, EnvironmentEntry, EnvironmentManifest, FontEntry,
    FontManifest, FontManifestRole, FontManifestStyle, HintCompatProfile, MANIFEST_SCHEMA_V1,
    PackAssetEntry, PackManifest, PackMount, RootManifest, SampleManifest, TemplateManifest,
};
pub use registry::{
    ContentRegistry, LoadedEnvironmentManifest, LoadedFontManifest, LoadedPack, LoadedSample,
    LoadedTemplate,
};
pub use security::{
    MAX_ENVIRONMENT_BYTES, MAX_FONT_BYTES, MAX_MANIFEST_BYTES, MAX_PACK_BYTES, MAX_PROJECT_BYTES,
    MAX_THUMBNAIL_BYTES, decode_sha256_hex, read_bounded_file, read_verified_file,
    resolve_confined_path, sha256_hex, validate_relative_path, verify_sha256,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn rejects_path_traversal_and_absolute_paths() {
        assert!(validate_relative_path("../secret.txt").is_err());
        assert!(validate_relative_path("/etc/passwd").is_err());
        assert!(validate_relative_path("a\\b.ttf").is_err());
        assert!(validate_relative_path("").is_err());
        assert!(validate_relative_path("inter/Inter-Regular.ttf").is_ok());
    }

    #[test]
    fn discovers_workspace_cell_content_and_verifies_runtime_manifests() {
        let registry = ContentRegistry::discover();
        let fonts = registry
            .load_font_manifest()
            .expect("workspace cell_content fonts manifest should load");
        assert_eq!(fonts.manifest.fonts.len(), 7);
        for entry in &fonts.manifest.fonts {
            let path = fonts.resolve_font_path(entry).expect("font path must resolve");
            assert!(path.is_file(), "font missing: {}", path.display());
            assert!(decode_sha256_hex(&entry.sha256).is_ok());
        }

        let envs = registry
            .load_environment_manifest()
            .expect("workspace cell_content environments manifest should load");
        assert_eq!(envs.manifest.environments.len(), 3);
        let hdr = registry
            .read_environment_hdr(10)
            .expect("forest_slope.hdr should load and pass sha256 verification");
        assert!(hdr.starts_with(b"#?RADIANCE") || hdr.starts_with(b"#?RGBE"));
    }

    #[test]
    fn sha256_mismatch_is_rejected() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("sample.bin");
        fs::write(&file, b"hello cell").unwrap();
        let err = read_verified_file(
            dir.path(),
            "sample.bin",
            1024,
            Some("0000000000000000000000000000000000000000000000000000000000000000"),
        )
        .unwrap_err();
        assert!(matches!(err, ContentError::Sha256Mismatch { .. }));
    }

    #[test]
    fn file_exceeding_size_limit_is_rejected() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("large.bin");
        fs::write(&file, vec![1u8; 64]).unwrap();
        let err = read_bounded_file(&file, 32).unwrap_err();
        assert!(matches!(err, ContentError::FileTooLarge { .. }));
    }
}
