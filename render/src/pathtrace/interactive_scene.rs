//! Zero-copy transient projection from a viewport `SceneRenderSource` to `PreparedScene`.
//! Retains sealed `Arc<DecodedPrimitive>` and `Arc<VerifiedTextureMips>` directly without
//! deep-copying vertex streams or expanding RGBA8 textures to float arrays.
use super::{input::*, input_layout, material_input, model_bridge, prepare};
use crate::{core::device_resources::DeviceResources, three_d::SceneRenderSource};
use cell_3d::{
    asset::{AssetRef, DecodedPrimitive, VerifiedPrimitive},
    projection::{GeometrySourceKey, ResourceVersion},
};
use math::core::Affine3d;
use std::{collections::BTreeMap, sync::Arc};

const MAX_DRAWS: usize = 65_536;
const MAX_TEXTURES: usize = 4096;
const MAX_TEXTURE_BYTES: usize = 512 * 1024 * 1024;

pub struct InteractiveDraw {
    pub geometry: GeometrySourceKey,
    pub world: Affine3d,
    pub material: Option<AssetRef>,
}

pub struct ProjectedTraceScene {
    scene: TraceScene<Arc<DecodedPrimitive>>,
    geometry: Vec<[u8; 32]>,
    texture_digests: Vec<[u8; 32]>,
    bindings: Vec<(GeometrySourceKey, Option<ResourceVersion>)>,
}

impl ProjectedTraceScene {
    pub fn from_draws(
        draws: impl ExactSizeIterator<Item = InteractiveDraw>,
        source: &dyn SceneRenderSource,
        origin: [f64; 3],
        lights: Vec<TraceLight>,
        environment: TraceEnvironment,
    ) -> TraceResult<Self> {
        if draws.len() > MAX_DRAWS || !origin.iter().all(|x| x.is_finite()) {
            return Err("交互光追需要有效场景，最多支持 65536 个网格实例".into());
        }
        let mut scene = TraceScene {
            name: "Interactive viewport".to_owned(),
            lights,
            environment,
            ..TraceScene::default()
        };
        let mut geometry = BTreeMap::<GeometrySourceKey, Arc<VerifiedPrimitive>>::new();
        let mut mesh_variants = BTreeMap::new();
        let mut geometry_fingerprints = Vec::new();
        let mut materials = BTreeMap::new();
        let mut texture_keys = BTreeMap::new();
        let mut texture_digests = Vec::new();
        let mut texture_bytes = 0usize;
        let mut bindings = input_layout::reserve(draws.len())?;
        scene.instances = input_layout::reserve(draws.len())?;

        for draw in draws {
            let version = draw
                .material
                .map(|reference| model_bridge::resolve(source, reference))
                .transpose()?;
            let material = match materials.get(&version) {
                Some(&index) => index,
                None => {
                    if scene.materials.len() >= 4096 {
                        return Err("交互光追材质数量超出预算".into());
                    }
                    let trace = match version {
                        Some(version) => {
                            let material =
                                source.material(version).ok_or("当前视口缺少已授权的材质")?;
                            material_input::map_material(material, |binding| {
                                let version = model_bridge::resolve(source, binding.texture)?;
                                if let Some(&index) = texture_keys.get(&version) {
                                    return Ok(index);
                                }
                                if scene.textures.len() >= MAX_TEXTURES {
                                    return Err("交互光追纹理数量超出预算".into());
                                }
                                let proof = source
                                    .decoded_mips(version)
                                    .ok_or("当前视口缺少已核验的纹理数据")?;
                                texture_bytes = texture_bytes
                                    .checked_add(proof.retained_bytes() as usize)
                                    .ok_or("交互纹理预算溢出")?;
                                if texture_bytes > MAX_TEXTURE_BYTES {
                                    return Err("交互光追纹理源数据超出预算".into());
                                }
                                let index = scene.textures.len();
                                texture_digests.push(*proof.fingerprint().as_bytes());
                                scene.textures.push(TraceTexture::Shared { mips: proof });
                                texture_keys.insert(version, index);
                                Ok(index)
                            })?
                        }
                        None => TraceMaterial::default(),
                    };
                    let index = scene.materials.len();
                    scene.materials.push(trace);
                    materials.insert(version, index);
                    index
                }
            };
            let proof = match geometry.entry(draw.geometry.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let proof = match entry.key() {
                        GeometrySourceKey::Model(key) => source.decoded_primitive(key),
                        GeometrySourceKey::Generated(key) => source.generated_primitive(key),
                    }
                    .ok_or("当前视口缺少已核验的网格数据")?;
                    entry.insert(proof)
                }
            };
            let normal_uv = if proof.tangents.is_some() {
                None
            } else {
                scene.materials[material]
                    .binding_at(2)
                    .or_else(|| scene.materials[material].binding_at(12))
                    .map(|map| map.uv_set)
            };
            let fingerprint = *proof.fingerprint().as_bytes();
            let mesh = *mesh_variants
                .entry((fingerprint, normal_uv))
                .or_insert_with(|| {
                    let index = scene.meshes.len();
                    geometry_fingerprints.push(fingerprint);
                    scene.meshes.push(TraceMesh {
                        name: format!("Viewport mesh {index}"),
                        geometry: proof.decoded_arc(),
                    });
                    index
                });
            let mut world = draw.world.columns();
            for i in 0..3 {
                world[3][i] -= origin[i];
            }
            scene.instances.push(TraceInstance {
                mesh,
                material,
                world: [
                    [world[0][0], world[0][1], world[0][2], 0.],
                    [world[1][0], world[1][1], world[1][2], 0.],
                    [world[2][0], world[2][1], world[2][2], 0.],
                    [world[3][0], world[3][1], world[3][2], 1.],
                ],
            });
            bindings.push((draw.geometry, version));
        }
        Ok(Self {
            scene,
            geometry: geometry_fingerprints,
            texture_digests,
            bindings,
        })
    }

    pub fn can_refit(&self, previous: &Self) -> bool {
        self.bindings == previous.bindings
            && self.geometry == previous.geometry
            && self.scene.materials == previous.scene.materials
            && self.scene.environment == previous.scene.environment
            && self.scene.lights == previous.scene.lights
            && self.texture_digests == previous.texture_digests
    }

    pub fn worlds(&self) -> impl ExactSizeIterator<Item = Matrix4> + '_ {
        self.scene.instances.iter().map(|instance| instance.world)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn validate_browser_preparation(&self) -> TraceResult<()> {
        let indices = self
            .scene
            .meshes
            .iter()
            .map(|mesh| mesh.geometry.indices.len())
            .sum::<usize>();
        if indices > 3 * 65_536 || self.scene.instances.len() > 4096 {
            return Err("当前场景超出 Web 交互光追的单批准备预算".into());
        }
        Ok(())
    }

    pub fn prepare(
        &self,
        device: &DeviceResources,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<prepare::PreparedScene> {
        prepare::prepare_for_device(device, &self.scene, cancelled)
    }
}
