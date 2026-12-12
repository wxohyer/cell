#![cfg(feature = "pathtrace")]

use cell_3d::asset::{DecodedTextureMip, FilterMode, Sampler, TextureTransform, WrapMode};
use render::pathtrace::{
    atlas::pack_material_atlas,
    input::{TraceMaterial, TraceTexture, TraceTextureBinding},
};

#[test]
fn full_page_spills_without_overwriting_or_reducing_textures() {
    // Scale down the page limit to exercise the same boundary without large fixtures.
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    for (i, (w, h)) in [(40, 64), (32, 60), (24, 56), (24, 8)]
        .into_iter()
        .enumerate()
    {
        textures.push(TraceTexture::Authored {
            mips: vec![
                DecodedTextureMip::new_rgba8(w, h, vec![i as u8 + 1; (w * h * 4) as usize]),
                DecodedTextureMip::new_rgba8(w / 2, h / 2, vec![255; (w * h) as usize]),
            ],
        });
        let mut material = TraceMaterial::default();
        material.maps[0] = Some(TraceTextureBinding {
            texture: i,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::Repeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: None,
            },
        });
        materials.push(material);
    }

    let pack = |layers| pack_material_atlas(&textures, &materials, 64, layers, &|| false);
    let (atlas, slots) = pack(2).unwrap();
    assert_eq!((atlas.width, atlas.height, atlas.layers), (64, 64, 2));
    // The second rectangle is too wide for the gap. Rejecting it must leave
    // the first page intact for two later rectangles that fill it exactly.
    for (i, (layer, rect)) in [
        (0, [0, 0, 40, 64]),
        (1, [0, 0, 32, 60]),
        (0, [40, 0, 24, 56]),
        (0, [40, 56, 24, 8]),
    ]
    .into_iter()
    .enumerate()
    {
        let info = atlas.infos[slots[i][0] as usize];
        assert_eq!(info.meta_and_offset[0], layer);
        assert_eq!(info.rect, rect);
        let [x, y, w, h] = rect;
        for row in y..y + h {
            let start = ((layer * atlas.height + row) * atlas.width + x) as usize * 4;
            assert!(
                atlas.data[start..start + w as usize * 4]
                    .iter()
                    .all(|&b| b == i as u8 + 1)
            );
        }
    }
    assert!(pack(1).unwrap_err().contains("max 2D array layers"));
}
