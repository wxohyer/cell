use crate::SceneProjectAdapter;
use cell_3d::{
    asset::{AssetRef, LocalId},
    document::*,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter, ProjectErrorCode};
use std::collections::BTreeMap;

#[test]
fn exact_copy_maps_two_pins_of_one_material_without_floating_or_changing_sources() {
    let mut ids = SequenceIdGenerator::new(65_000_000);
    let source = ids.generate();
    let destination = ids.generate();
    let model = ids.generate();
    let material = ids.generate();
    let copied_material = ids.generate();
    let pins = [ids.generate(), ids.generate()];
    let new_pins = [ids.generate(), ids.generate()];
    let mut scene = SceneDocument::new("exact pins");
    scene.schema_version = 6;
    let entity = scene.create_entity(&mut ids, None, "renderer").unwrap();
    let component = ids.generate();
    scene
        .entities
        .get_mut(&entity)
        .unwrap()
        .components
        .push(component);
    scene.components.insert(
        component,
        SceneComponent {
            id: component,
            entity,
            kind: SceneComponentKind::MeshRenderer {
                model,
                cast_shadows: true,
                receive_shadows: true,
                materials: vec![],
                material_bindings: vec![
                    MeshMaterialBinding {
                        model,
                        slot: LocalId::new("first").unwrap(),
                        material: Some(AssetRef {
                            asset: material,
                            revision: Some(pins[0]),
                        }),
                    },
                    MeshMaterialBinding {
                        model,
                        slot: LocalId::new("second").unwrap(),
                        material: Some(AssetRef {
                            asset: material,
                            revision: Some(pins[1]),
                        }),
                    },
                ],
            },
        },
    );
    let adapter = SceneProjectAdapter::new_behavior();
    let bytes = adapter.encode(&scene).unwrap();
    let mut map = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(source, destination), (material, copied_material)]),
        revisions: BTreeMap::from([
            ((material, pins[0]), new_pins[0]),
            ((material, pins[1]), new_pins[1]),
        ]),
    };
    let copied = adapter
        .duplicate_document_with_identities(source, destination, &bytes, &map)
        .unwrap();
    let copy = adapter.decode(&copied).unwrap();
    let materials = copy
        .components
        .values()
        .find_map(|component| match &component.kind {
            SceneComponentKind::MeshRenderer {
                material_bindings, ..
            } => Some(material_bindings),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        materials[0].material,
        Some(AssetRef {
            asset: copied_material,
            revision: Some(new_pins[0])
        })
    );
    assert_eq!(
        materials[1].material,
        Some(AssetRef {
            asset: copied_material,
            revision: Some(new_pins[1])
        })
    );
    assert!(!copy.entities.contains_key(&entity));
    assert_eq!(adapter.encode(&scene).unwrap(), bytes);
    map.revisions.remove(&(material, pins[1]));
    assert_eq!(
        adapter
            .duplicate_document_with_identities(source, destination, &bytes, &map)
            .unwrap_err()
            .code,
        ProjectErrorCode::Unsupported
    );
    assert_eq!(adapter.encode(&scene).unwrap(), bytes);
}

#[test]
fn selected_texture_pin_is_mapped_inside_material_descriptors() {
    use cell_3d::asset::*;
    let mut ids = SequenceIdGenerator::new(65_100_000);
    let source = ids.generate();
    let destination = ids.generate();
    let texture = ids.generate();
    let copied_texture = ids.generate();
    let pin = ids.generate();
    let copied_pin = ids.generate();
    let binding = TextureBinding {
        id: LocalId::new("base-color").unwrap(),
        texture: AssetRef {
            asset: texture,
            revision: Some(pin),
        },
        usage: TextureUsage::BaseColor,
        color_space: ColorSpace::Srgb,
        channels: TextureChannels::Rgba,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0., 0.],
            scale: [1., 1.],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    };
    let document = AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Unlit { color: [1.; 4] },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![binding],
    }));
    let bytes = document.encode().unwrap();
    let map = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(source, destination), (texture, copied_texture)]),
        revisions: BTreeMap::from([((texture, pin), copied_pin)]),
    };
    let copied = crate::ThreeDResourceAdapter::new()
        .duplicate_document_with_identities(source, destination, &bytes, &map)
        .unwrap();
    let copy = AssetDocument::decode(&copied).unwrap();
    let AssetData::Material(material) = copy.data else {
        panic!()
    };
    assert_eq!(
        material.textures[0].texture,
        AssetRef {
            asset: copied_texture,
            revision: Some(copied_pin)
        }
    );
    assert_eq!(material.textures[0].id.as_str(), "base-color");
    assert_eq!(document.encode().unwrap(), bytes);
}
