use super::*;
use crate::pathtrace::TraceAbi;
use cell_3d::asset::DecodedPrimitive;

#[test]
fn eight_scene_slices_reuse_the_same_canonical_payload_without_heap_copies() {
    let scene = TraceScene {
        meshes: vec![TraceMesh {
            name: "ABI slices".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: None,
                tangents: None,
                colors: None,
                texcoords: vec![],
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        ..Default::default()
    };
    let prepared = prepare(&scene).unwrap();
    let compact_total: usize = (0..3)
        .map(|i| prepared.gpu_scene_bytes(TraceAbi::Compact4, i).len())
        .sum();
    let extended_total: usize = (0..7)
        .map(|i| prepared.gpu_scene_bytes(TraceAbi::Extended8, i).len())
        .sum();
    assert_eq!(compact_total, extended_total);
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 0),
        prepared.gpu_scene_bytes(TraceAbi::Compact4, 0)
    );
    let end_offsets = [
        prepared.record_offsets[1],
        prepared.record_offsets[2],
        prepared.record_offsets[3],
        prepared.records.len() as u32,
    ];
    for (i, end) in end_offsets.into_iter().enumerate() {
        let start = prepared.record_offsets[i] as usize;
        let packed = bytemuck::cast_slice::<[u32; 4], u8>(&prepared.records[start..end as usize]);
        assert_eq!(prepared.gpu_scene_bytes(TraceAbi::Extended8, i + 1), packed);
    }
    let start = prepared.bsdf_table_offset(TraceAbi::Compact4) as usize;
    assert_eq!(prepared.bsdf_table_offset(TraceAbi::Extended8), 0);
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 5),
        bytemuck::cast_slice::<[f32; 4], u8>(&prepared.texels[..start])
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6),
        bytemuck::cast_slice::<[f32; 4], u8>(&prepared.texels[start..])
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6).len(),
        BSDF_ENERGY_TEXELS * 16
    );
    assert!(prepared.gpu_scene_bytes(TraceAbi::Extended8, 4).is_empty());
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 1).as_ptr(),
        prepared.nodes.as_ptr().cast::<u8>()
    );
    assert_eq!(
        prepared.gpu_scene_bytes(TraceAbi::Extended8, 6).as_ptr(),
        prepared.texels[start..].as_ptr().cast::<u8>()
    );
}
