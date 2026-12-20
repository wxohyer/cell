//! 阶段 3 集成测试：验证 Engine Content 与 Starter Packs 的只读索引加载、
//! SHA-256 校验、拖入自动物化、重复拖入去重复用以及离线自包含重开。

#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use cell_content::{ContentRegistry, MAX_PACK_BYTES, read_verified_file};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, MaterializedLibraryAsset, ProjectAccessMode, ProjectCreateRequest,
    ProjectDocumentInitialState, ProjectDocumentSource, ProjectLocator,
    ProjectStoreProvider, list_package_assets, materialize_library_asset_dedup_document,
};
use cell_storage::OperationContext;

fn repo_content_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("cell_content")
}

#[test]
fn engine_and_starter_packs_materialize_with_dedup_and_stay_self_contained() {
    pollster::block_on(async {
        let registry = ContentRegistry::with_roots(Some(repo_content_root()), None);
        let engine_pack = registry
            .load_engine_pack()
            .unwrap()
            .expect("engine_content pack must exist");
        let starter_packs = registry.load_starter_packs().unwrap();

        assert_eq!(engine_pack.manifest.pack_id, "engine-content");
        assert_eq!(engine_pack.manifest.entries.len(), 6);
        assert_eq!(starter_packs.len(), 2);

        // 校验 engine_content.cellpack SHA-256 并列出包内资产
        let pkg_bytes = read_verified_file(
            &engine_pack.pack_dir,
            &engine_pack.manifest.package_file,
            MAX_PACK_BYTES,
            Some(&engine_pack.manifest.package_sha256),
        )
        .unwrap();
        let pkg_assets = list_package_assets(&pkg_bytes).unwrap();
        assert_eq!(pkg_assets.len(), 6);

        let uv_asset_id = engine_pack
            .manifest
            .entries
            .iter()
            .find(|e| e.virtual_path.ends_with("uv_checker.png"))
            .unwrap()
            .asset_id
            .parse()
            .unwrap();

        // 创建全新的可写目标项目
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        let proj_dir = temp.path().join("SelfContainedDemo.cell");
        let handle = provider
            .create_document_project(
                ProjectCreateRequest {
                    name: "自包含物化测试项目".to_owned(),
                    locator: Some(ProjectLocator::DesktopPath(proj_dir.clone())),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: Vec::new(),
                },
                SystemIdGenerator.generate(),
            )
            .await
            .unwrap();

        // 第一次拖入：应导入至 Imported/Library/engine-content/...
        let rev1 = handle.current_revision().unwrap();
        let first = materialize_library_asset_dedup_document(
            handle.as_ref(),
            &engine_pack.manifest.pack_id,
            &pkg_bytes,
            uv_asset_id,
            rev1,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let expected_hash = match first {
            MaterializedLibraryAsset::Imported {
                imported_count,
                content_hash,
                ..
            } => {
                assert_eq!(imported_count, 1);
                content_hash
            }
            other => panic!("首次物化应为 Imported，实际: {other:?}"),
        };

        // 第二次拖入同一资产：应幂等去重并复用已有资产，不产生重复拷贝
        let rev2 = handle.current_revision().unwrap();
        let second = materialize_library_asset_dedup_document(
            handle.as_ref(),
            &engine_pack.manifest.pack_id,
            &pkg_bytes,
            uv_asset_id,
            rev2,
            OperationContext::default(),
        )
        .await
        .unwrap();
        match second {
            MaterializedLibraryAsset::Reused {
                path, content_hash, ..
            } => {
                assert_eq!(content_hash, expected_hash);
                assert!(path.as_str().contains("Imported/Library/engine-content"));
            }
            other => panic!("重复拖入应触发去重 Reused，实际: {other:?}"),
        }

        // 关闭并独立重新打开该项目（完全不依赖 cell_content），确认自包含完整
        drop(handle);
        let reopened = provider
            .open_document_project(
                ProjectLocator::DesktopPath(proj_dir),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        let page = reopened
            .list_project_documents(ProjectDocumentSource::Author, None, 32)
            .await
            .unwrap();
        assert_eq!(page.assets.len(), 1, "项目内应仅保留 1 份去重后的物化资产");
    });
}
