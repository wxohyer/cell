//! 端到端集成测试：校验真实 `cell_content/templates/` 与 `cell_content/samples/`
//! 清单发现、SHA-256 校验、无损模板建项与隔离试玩副本。

#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use cell_content::{
    ContentAvailability, ContentRegistry, MAX_PACK_BYTES, read_verified_file,
    resolve_confined_path,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectDocumentSource, create_project_from_template_path,
    open_sample_scratch_copy,
};

fn repo_content_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("cell_content")
}

#[test]
fn all_bundled_templates_and_samples_verify_and_instantiate_losslessly() {
    pollster::block_on(async {
        let registry = ContentRegistry::with_roots(Some(repo_content_root()), None);
        let templates = registry.load_templates().unwrap();
        let samples = registry.load_samples().unwrap();

        assert_eq!(templates.len(), 4, "应包含 4 个分类项目模板");
        assert_eq!(samples.len(), 2, "应包含 2 个内置演示工程");

        let temp = tempfile::tempdir().unwrap();

        // 验证每个模板的 SHA-256 与无损建项
        for tpl in &templates {
            let ContentAvailability::Bundled {
                project_file,
                sha256,
                ..
            } = &tpl.manifest.availability
            else {
                panic!("内置模板应为 Bundled 模式: {}", tpl.manifest.id);
            };
            let _ = read_verified_file(
                &tpl.template_dir,
                project_file,
                MAX_PACK_BYTES,
                Some(sha256),
            )
            .unwrap();
            let archive_path = resolve_confined_path(&tpl.template_dir, project_file).unwrap();
            let target = temp.path().join(format!("new-{}.cell", tpl.manifest.id));
            let handle = create_project_from_template_path(
                &archive_path,
                target.clone(),
                format!("用户项目-{}", tpl.manifest.title),
                Vec::new(),
                SystemIdGenerator.generate(),
            )
            .await
            .unwrap();
            let manifest = handle
                .project_manifest(ProjectDocumentSource::Author)
                .unwrap();
            assert_eq!(manifest.name, format!("用户项目-{}", tpl.manifest.title));
            let page = handle
                .list_project_documents(ProjectDocumentSource::Author, None, 32)
                .await
                .unwrap();
            if tpl.manifest.id == "blank-empty" {
                assert!(page.assets.is_empty());
            } else {
                assert!(
                    !page.assets.is_empty(),
                    "非空白模板 {} 应保留其预置资产",
                    tpl.manifest.id
                );
            }
        }

        // 验证每个演示工程的 SHA-256 与隔离试玩副本
        let scratch_parent = temp.path().join("scratch");
        for sample in &samples {
            let ContentAvailability::Bundled {
                project_file,
                sha256,
                ..
            } = &sample.manifest.availability
            else {
                panic!("内置示例应为 Bundled 模式: {}", sample.manifest.id);
            };
            let _ = read_verified_file(
                &sample.sample_dir,
                project_file,
                MAX_PACK_BYTES,
                Some(sha256),
            )
            .unwrap();
            let archive_path = resolve_confined_path(&sample.sample_dir, project_file).unwrap();
            let (scratch_dir, handle) = open_sample_scratch_copy(
                &archive_path,
                &scratch_parent,
                &sample.manifest.id,
                format!("{}（试玩）", sample.manifest.title),
                Vec::new(),
            )
            .await
            .unwrap();
            assert!(scratch_dir.starts_with(&scratch_parent));
            let page = handle
                .list_project_documents(ProjectDocumentSource::Author, None, 32)
                .await
                .unwrap();
            assert_eq!(page.assets.len(), 2, "示例 {} 应无损保留 2 个内置贴图资产", sample.manifest.id);
        }
    });
}
