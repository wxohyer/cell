use super::*;
use cell_3d::asset::{
    AlphaMode, AssetData, AssetDocument, MaterialAsset, MaterialModel, PbrExtensions,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;

#[test]
fn material_inspector_base_request_preserves_precision_and_uses_the_headless_schema() {
    let mut ids = SequenceIdGenerator::new(402042);
    let version = MaterialAuthorVersion {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: ProjectRevision::new(7),
        author_revision: 3,
    };
    let base = PbrBaseParameters {
        base_color: [0.123456789012345, 0.31, 0.4, 0.9],
        metallic: 0.3,
        roughness: 0.5,
        emissive: [20., 0.123456789012345, 0.],
        normal_scale: 2.,
        occlusion_strength: 0.6,
    };
    let original = AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: base.base_color,
            metallic: base.metallic,
            roughness: base.roughness,
            emissive: base.emissive,
            normal_scale: base.normal_scale,
            occlusion_strength: base.occlusion_strength,
            extensions: PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Blend,
        double_sided: true,
        textures: vec![],
    }))
    .encode()
    .unwrap();
    let parameters = PbrBaseParameters {
        roughness: 0.987654321012345,
        ..base
    };
    let request = MaterialApplyRequest {
        version,
        target: ThreeDResourceAdapter::material_root_ref(version.asset),
        parameters,
    };
    let semantic = request.semantic_request(ids.generate()).unwrap();
    assert_eq!(semantic.operation.as_str(), "material.pbr_parameters_set");
    assert_eq!(semantic.target, request.target);
    assert_eq!(semantic.expected_revision, Some(version.author_revision));

    let applied = ThreeDResourceAdapter::new()
        .apply_action(version.asset, &original, version.author_revision, &semantic)
        .unwrap();
    let AssetData::Material(material) = AssetDocument::decode(&applied.bytes).unwrap().data else {
        panic!("material expected");
    };
    assert_eq!(material.model.base_parameters(), Some(parameters));
    assert_eq!(material.alpha, AlphaMode::Blend);
    assert!(material.double_sided);
}
