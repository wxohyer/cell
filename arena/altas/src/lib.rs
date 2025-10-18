//! Functional regression tests for the UI asset generation pipeline now living in the `render` crate.

#[cfg(test)]
mod tests {
    use std::fs;

    use render::assets;

    #[test]
    fn ui_gradient_catalog_is_populated() {
        let gradients = assets::generate_ui_gradient_images();
        assert!(!gradients.is_empty(), "expected gradients to be generated");
        for gradient in gradients {
            assert!(gradient.image.width() > 0 && gradient.image.height() > 0);
        }
    }

    #[test]
    fn ui_asset_pipeline_exports_atlas() {
        let tmp_dir = std::env::temp_dir().join("altas_ui_pipeline_test");
        if tmp_dir.exists() {
            fs::remove_dir_all(&tmp_dir).unwrap();
        }
        fs::create_dir_all(&tmp_dir).unwrap();

        let result = pollster::block_on(assets::generate_ui_assets_into(&tmp_dir)).unwrap();
        assert!(result.asset_count > 0, "expected assets to be generated");
        assert!(result.atlas_path.exists(), "atlas output should exist");

        let png_count = fs::read_dir(&tmp_dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "png"))
            .count();
        assert!(
            png_count >= result.asset_count,
            "expected per-asset png outputs"
        );

        fs::remove_dir_all(&tmp_dir).unwrap();
    }
}
