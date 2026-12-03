//! Transient projection to trace input. Every resource is obtained from the caller's
//! already-qualified view source. Workers retain sealed decoded owners and no Project handle.
use super::{input::*, input_layout, material_input, model_bridge, prepare};
use crate::{core::device_resources::DeviceResources, three_d::SceneRenderSource};
use cell_3d::{
    asset::{AssetRef, DecodedPrimitive, VerifiedPrimitive, VerifiedTextureMips},
    projection::{GeometrySourceKey, ResourceVersion},
};
use math::core::Affine3d;
use std::{collections::BTreeMap, sync::Arc};

const MAX_DRAWS: usize = 16_384;
const MAX_TEXTURES: usize = 4096;
const MAX_TEXTURE_BYTES: usize = 96 * 1024 * 1024;
const MAX_DERIVED_TEXTURE_BYTES: usize = 48 * 1024 * 1024;

pub struct InteractiveDraw {
    pub geometry: GeometrySourceKey,
    pub world: Affine3d,
    pub material: Option<AssetRef>,
}

pub struct ProjectedTraceScene {
    scene: TraceScene<Arc<DecodedPrimitive>>,
    textures: Vec<Arc<VerifiedTextureMips>>,
    geometry: Vec<[u8; 32]>,
    // Ordered draw identity is checked by the Host before trying a refit.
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
            return Err("交互光追需要有效场景，最多支持 16384 个网格实例".into());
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
        let mut textures = Vec::new();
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
                                if textures.len() >= MAX_TEXTURES {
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
                                let index = textures.len();
                                textures.push(proof);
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
            // Two instances can require different generated tangent frames for the
            // same authored geometry. Both variants borrow the same decoded streams.
            let normal_uv = if proof.tangents.is_some() {
                None
            } else {
                scene.materials[material].maps[2]
                    .as_ref()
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
            textures,
            bindings,
            geometry: geometry_fingerprints,
        })
    }

    pub fn can_refit(&self, previous: &Self) -> bool {
        self.bindings == previous.bindings
            && self.geometry == previous.geometry
            && self.scene.materials == previous.scene.materials
            && self.scene.environment == previous.scene.environment
            && self.scene.lights == previous.scene.lights
            && self
                .textures
                .iter()
                .map(|v| v.fingerprint())
                .eq(previous.textures.iter().map(|v| v.fingerprint()))
    }

    pub fn worlds(&self) -> impl ExactSizeIterator<Item = Matrix4> + '_ {
        self.scene.instances.iter().map(|instance| instance.world)
    }

    /// The browser cannot move this device-scoped worker off its event loop.
    #[cfg(target_arch = "wasm32")]
    pub fn validate_browser_preparation(&self) -> TraceResult<()> {
        let indices = self
            .scene
            .meshes
            .iter()
            .map(|mesh| mesh.geometry.indices.len())
            .sum::<usize>();
        let images = self
            .textures
            .iter()
            .map(|texture| texture.retained_bytes())
            .sum::<u64>();
        if indices > 3 * 12_288 || images > 4 * 1024 * 1024 || self.scene.instances.len() > 1024 {
            return Err("当前场景超出 Web 交互光追的单批准备预算".into());
        }
        Ok(())
    }

    pub fn prepare(
        &self,
        device: &DeviceResources,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<prepare::PreparedScene> {
        let mut scene = self.scene.clone();
        for texture in &self.textures {
            let mut mips = input_layout::reserve(texture.len())?;
            for mip in texture.iter() {
                mips.push(input_layout::copy_mip(mip, cancelled)?);
            }
            scene.textures.push(TraceTexture::Authored { mips });
        }
        prepare::derive_interactive_scene_textures(
            &mut scene,
            256,
            MAX_DERIVED_TEXTURE_BYTES,
            cancelled,
        )?;
        prepare::prepare_interactive_with_fingerprints(
            device,
            &scene,
            Some(&self.geometry),
            cancelled,
        )
    }
}
