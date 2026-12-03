//! Experiment Host compatibility imports for the shared pure input layout/copy contract.
pub use render::pathtrace::input_layout::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{TraceEnvironment, TraceTexture};
    #[test]
    fn fallible_copy_preserves_values_and_forecast_matches_requested_capacities() {
        let mut source = crate::samples::material_spheres();
        source.name.reserve(100);
        source.meshes.reserve(10);
        source.textures.push(TraceTexture::Authored {
            mips: vec![
                cell_3d::asset::DecodedTextureMip {
                    width: 2,
                    height: 1,
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![31; 8]),
                },
                cell_3d::asset::DecodedTextureMip {
                    width: 1,
                    height: 1,
                    pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![63; 4]),
                },
            ],
        });
        source.textures[0].authored_mips_mut().unwrap().reserve(5);
        source.textures[0].authored_mips_mut().unwrap()[0]
            .rgba8_bytes_mut()
            .unwrap()
            .reserve(30);
        source.environment = TraceEnvironment {
            width: 8,
            height: 4,
            pixels: vec![[0.2, 0.3, 0.4]; 32],
            intensity: 1.7,
            rotation: 0.3,
        };
        let estimate = estimate_scene_copy(&source, true, &|| false).unwrap();
        assert!(retained_scene_bytes(&source).unwrap() > estimate);
        let copied = copy_scene(&source, true, &|| false).unwrap();
        assert_eq!(retained_scene_bytes(&copied).unwrap(), estimate);
        assert_eq!(copied.meshes[0].geometry, source.meshes[0].geometry);
        assert_eq!(copied.environment.pixels, source.environment.pixels);
        assert_eq!(copied.default_camera, source.default_camera);
        assert_eq!(
            copied.textures[0].authored_mips().unwrap(),
            source.textures[0].authored_mips().unwrap()
        );
        let omitted = copy_scene(&source, false, &|| false).unwrap();
        assert_eq!(
            retained_scene_bytes(&omitted).unwrap(),
            estimate_scene_copy(&source, false, &|| false).unwrap()
        );
        assert_eq!(omitted.environment.pixels.len(), 1);
        assert_eq!(source.environment.pixels.len(), 32);
    }
    #[test]
    fn copying_can_cancel_inside_an_attribute_without_modifying_source() {
        use std::cell::Cell;
        let source = crate::samples::material_spheres();
        let calls = Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() > 4
        };
        assert!(copy_scene(&source, true, &cancel).is_err());
        assert!(estimate_scene_copy(&source, true, &|| true).is_err());
        assert!(!source.meshes[0].geometry.positions.is_empty());
    }
}
