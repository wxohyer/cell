//! Cell 外部内容资源定位、清单协议与校验读取底座。

pub mod error;
pub mod locator;
pub mod manifest;
pub mod registry;
pub mod security;
pub mod user_store;

pub use error::ContentError;
pub use locator::{
    CONTENT_DIR_ENV, ContentLayer, ContentRootLocator, ResolvedContentRoots, USER_CONTENT_DIR_ENV,
};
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
    resolve_confined_path, sha256_digest, sha256_hex, validate_relative_path, verify_sha256,
};
pub use user_store::{ContentByteFetcher, RemoteInstallStatus, UserContentStore};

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

    struct MockFetcher(Vec<u8>);
    impl ContentByteFetcher for MockFetcher {
        fn fetch(
            &self,
            _url: &str,
            _max_bytes: u64,
            on_progress: &mut dyn FnMut(u64, u64),
        ) -> Result<Vec<u8>, ContentError> {
            let len = self.0.len() as u64;
            on_progress(len / 2, len);
            on_progress(len, len);
            Ok(self.0.clone())
        }
    }

    #[test]
    fn user_store_atomic_install_overlay_and_uninstall() {
        let bundled_dir = tempdir().unwrap();
        let user_dir = tempdir().unwrap();
        let store = UserContentStore::new(user_dir.path());

        let payload = b"fake-cell-archive-bytes-for-user-store".to_vec();
        let digest = sha256_hex(&payload);
        let remote_sample = SampleManifest {
            schema: MANIFEST_SCHEMA_V1,
            id: "remote-demo".to_owned(),
            category: "3D".to_owned(),
            title: "云端演示工程".to_owned(),
            summary: "按需下载示例".to_owned(),
            tags: vec!["remote".to_owned()],
            cover: Some("cover.png".to_owned()),
            min_engine_version: "0.1.0".to_owned(),
            availability: ContentAvailability::Remote {
                download_url: "https://example.invalid/remote-demo.cell.zip".to_owned(),
                sha256: digest.clone(),
                bytes: payload.len() as u64,
            },
        };

        // 1. 损坏载荷必须被 SHA-256 拦截，且不留下目标目录
        let bad_fetcher = MockFetcher(b"corrupted-payload-bytes-mismatch-len!!".to_vec());
        let mut statuses = Vec::new();
        let err = store
            .install_remote_sample_with_fetcher(&remote_sample, &bad_fetcher, &mut |s| {
                statuses.push(s)
            })
            .unwrap_err();
        assert!(matches!(err, ContentError::Sha256Mismatch { .. }));
        assert!(!user_dir.path().join("samples/remote-demo").exists());
        assert!(matches!(statuses.last(), Some(RemoteInstallStatus::Failed(_))));

        // 2. 正确载荷通过原子暂存安装，并立即通过 ContentRegistry User 层可见
        let good_fetcher = MockFetcher(payload.clone());
        statuses.clear();
        let installed_path = store
            .install_remote_sample_with_fetcher(&remote_sample, &good_fetcher, &mut |s| {
                statuses.push(s)
            })
            .unwrap();
        assert!(installed_path.join("project.cell.zip").is_file());
        assert!(matches!(
            statuses.last(),
            Some(RemoteInstallStatus::Installed { .. })
        ));

        let registry = ContentRegistry::with_roots(
            Some(bundled_dir.path().to_path_buf()),
            Some(user_dir.path().to_path_buf()),
        );
        let samples = registry.load_samples().unwrap();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].layer, ContentLayer::User);
        assert!(samples[0].manifest.cover.is_none());
        assert!(matches!(
            samples[0].manifest.availability,
            ContentAvailability::Bundled { .. }
        ));

        // 3. 卸载后索引与文件均清理干净
        assert!(store.uninstall_sample("remote-demo").unwrap());
        assert!(registry.load_samples().unwrap().is_empty());
        assert_eq!(store.cleanup_staging().unwrap(), 0);
    }

    #[test]
    fn user_store_rejects_dot_ids_and_bad_schema_and_upgrades_dotted_ids() {
        let user_dir = tempdir().unwrap();
        let store = UserContentStore::new(user_dir.path());
        let payload = b"pack-bytes-v1".to_vec();
        let digest = sha256_hex(&payload);

        let mut bad_id_pack = PackManifest {
            schema: MANIFEST_SCHEMA_V1,
            pack_id: ".staging".to_owned(),
            mount: PackMount::User,
            display_name: "Bad".to_owned(),
            version: "1.0.0".to_owned(),
            package_file: "bad.cellpack".to_owned(),
            package_sha256: digest.clone(),
            package_bytes: payload.len() as u64,
            entries: Vec::new(),
        };
        assert!(matches!(
            store.install_starter_pack(&bad_id_pack, &payload),
            Err(ContentError::InvalidRelativePath(_))
        ));

        bad_id_pack.pack_id = "my.pack.v1".to_owned();
        bad_id_pack.schema = 99;
        assert!(matches!(
            store.install_starter_pack(&bad_id_pack, &payload),
            Err(ContentError::UnsupportedSchema { .. })
        ));

        // 含点 ID 初次安装与原地原子升级均不应撞名或留存备份目录
        bad_id_pack.schema = MANIFEST_SCHEMA_V1;
        let p1 = store.install_starter_pack(&bad_id_pack, &payload).unwrap();
        assert!(p1.is_dir());

        let payload_v2 = b"pack-bytes-v2-upgraded".to_vec();
        bad_id_pack.package_sha256 = sha256_hex(&payload_v2);
        bad_id_pack.package_bytes = payload_v2.len() as u64;
        bad_id_pack.version = "1.1.0".to_owned();
        let p2 = store.install_starter_pack(&bad_id_pack, &payload_v2).unwrap();
        assert_eq!(p1, p2);

        // 损坏的兄弟包不应连累健康包加载
        let broken_dir = user_dir.path().join("starter_packs/broken-pack");
        fs::create_dir_all(&broken_dir).unwrap();
        fs::write(broken_dir.join("pack.json"), "{ invalid json").unwrap();

        let registry = ContentRegistry::with_roots(None, Some(user_dir.path().to_path_buf()));
        let packs = registry.load_starter_packs().unwrap();
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].manifest.pack_id, "my.pack.v1");
        assert_eq!(packs[0].manifest.version, "1.1.0");
    }
}
