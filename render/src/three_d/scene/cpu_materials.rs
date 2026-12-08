//! CPU 侧材质快照、纹理引用保留与材质绑定组重建辅助。

use super::*;

pub(super) struct MaterialRetention {
    pub(super) builtin: Arc<SharedGpuResource<Builtins>>,
    pub(super) textures: Vec<Arc<SharedGpuResource<Texture>>>,
    pub(super) samplers: Vec<Arc<SharedGpuResource<super::super::auxiliary::StaticSampler>>>,
}

#[derive(Clone)]
pub(in super::super) struct CpuMaterial {
    pub(super) demand: cell_3d::display::ResourceDemand,
    pub(super) uniform: MaterialUniform,
    pub(super) sampler: Option<Sampler>,
    pub(super) texture: Option<ResourceVersion>,
    pub(super) maps: [Option<ResourceVersion>; 6],
    pub(super) map_samplers: [Option<Sampler>; 6],
    pub(super) blend: bool,
    pub(super) transmission: bool,
    pub(super) solid_transmission: bool,
    pub(super) double_sided: bool,
    pub(super) uv_sets: [Option<usize>; 7],
    pub(super) diagnostic: Option<PreviewDiagnostic>,
}
impl CpuMaterial {
    pub(super) fn new(
        version: Option<ResourceVersion>,
        document: Option<&MaterialAsset>,
        source: &dyn SceneRenderSource,
    ) -> Result<Self, StaticRenderError> {
        let mut result = Self {
            demand: source.resource_demand(),
            uniform: MaterialUniform {
                color: [1.; 4],
                params: [1., 0., 0., 0.],
                factors: [1.; 4],
                emission: [0., 0., 0., 1.],
                map_flags: [0; 4],
                coordinates: [TextureCoordinates::default(); 7],
                extension_factors: [0.04, 1., 0., 1.5],
                specular_f0: [0.04, 0.04, 0.04, 0.],
                specular_map_flags: [0; 4],
                coat_factors: [0., 0., 0.04, 1.],
                coat_tint: [1., 1., 1., 0.],
                transmission: [0., 0., 1., 0.],
                volume: [1., 1., 1., 0.],
                volume_log: [0.; 4],
            },
            sampler: None,
            texture: None,
            maps: [None; 6],
            map_samplers: [None; 6],
            blend: false,
            transmission: false,
            solid_transmission: false,
            double_sided: false,
            uv_sets: [None; 7],
            diagnostic: None,
        };
        let Some(document) = document else {
            return Ok(result);
        };
        document.validate()?;
        if let MaterialModel::Pbr { extensions, .. } = document.model {
            crate::material_layers::validate_extensions(&extensions)
                .map_err(StaticRenderError::Unsupported)?;
        }
        crate::anisotropy::validate_material(document).map_err(StaticRenderError::Unsupported)?;
        let matcap = matches!(document.model, MaterialModel::MatCap { .. });
        let color = match document.model {
            MaterialModel::Pbr {
                base_color,
                metallic,
                roughness,
                emissive,
                normal_scale,
                occlusion_strength,
                extensions,
            } => {
                let raw_ior = extensions.ior;
                let ior_zero = raw_ior == 0. || raw_ior > f64::from(f32::MAX);
                let ior_f0 = dielectric_f0(raw_ior);
                let has_color_map = result.demand.pbr_maps
                    && document
                        .textures
                        .iter()
                        .any(|b| b.usage == TextureUsage::SpecularColor);
                let f0_color = extensions.specular_color.map(|c| {
                    let product = ior_f0 * c;
                    if has_color_map {
                        product as f32
                    } else {
                        product.min(1.) as f32
                    }
                });
                result.uniform.extension_factors = [
                    ior_f0 as f32,
                    extensions.specular_weight as f32,
                    if ior_zero { 1. } else { 0. },
                    if ior_zero { 0. } else { raw_ior as f32 },
                ];
                result.uniform.specular_f0 = [f0_color[0], f0_color[1], f0_color[2], 0.];
                result.uniform.coat_factors = [
                    extensions.clearcoat.weight as f32,
                    extensions.clearcoat.roughness as f32,
                    dielectric_f0(extensions.clearcoat.ior) as f32,
                    if extensions.clearcoat.ior == 1. {
                        0.
                    } else {
                        1.
                    },
                ];
                result.uniform.params[1] = if extensions.anisotropy.strength > 0. {
                    extensions.anisotropy.rotation as f32
                } else {
                    0.
                };
                result.uniform.coat_tint = [
                    extensions.clearcoat.tint[0] as f32,
                    extensions.clearcoat.tint[1] as f32,
                    extensions.clearcoat.tint[2] as f32,
                    if extensions.anisotropy.strength == 0. {
                        0.
                    } else {
                        extensions.anisotropy.strength as f32
                    },
                ];
                result.uniform.transmission = [
                    extensions.transmission.factor as f32,
                    if extensions.transmission.profile
                        == cell_3d::asset::PbrTransmissionProfile::Solid
                    {
                        1.
                    } else {
                        0.
                    },
                    1.,
                    0.,
                ];
                result.uniform.volume = [
                    extensions.volume.attenuation_color[0] as f32,
                    extensions.volume.attenuation_color[1] as f32,
                    extensions.volume.attenuation_color[2] as f32,
                    0.,
                ];
                result.transmission = extensions.transmission.factor != 0.;
                result.solid_transmission = result.transmission
                    && extensions.transmission.profile
                        == cell_3d::asset::PbrTransmissionProfile::Solid;
                let distance = extensions.volume.attenuation_distance as f32;
                let mode = if !distance.is_finite() {
                    2.
                } else if !distance.is_normal() {
                    1.
                } else {
                    0.
                };
                result.uniform.transmission[2] = if mode == 0. { distance } else { 1. };
                result.uniform.transmission[3] = mode;
                let mut zero_mask = 0u32;
                for (index, color) in extensions.volume.attenuation_color.into_iter().enumerate() {
                    if color == 0. {
                        zero_mask |= 1 << index;
                    } else {
                        result.uniform.volume_log[index] = color.ln() as f32;
                    }
                }
                result.uniform.volume_log[3] = zero_mask as f32;
                if let Some(sheen) =
                    crate::sheen::record(&extensions).map_err(StaticRenderError::Unsupported)?
                {
                    result.uniform.specular_map_flags[2] = 1;
                    result.uniform.volume_log = sheen;
                }
                // Preserve the original neutral base model, including its colored
                // metallic diffuse coupling, until an extension changes that model.
                result.uniform.specular_f0[3] = if extensions.ior == 1.5
                    && extensions.specular_weight == 1.
                    && extensions.specular_color == [1.; 3]
                    && !document.textures.iter().any(|b| {
                        matches!(
                            b.usage,
                            TextureUsage::SpecularWeight | TextureUsage::SpecularColor
                        )
                    }) {
                    1.
                } else {
                    0.
                };
                if crate::subsurface::active(&extensions) {
                    crate::subsurface::author_cap(document).map_err(|_| StaticRenderError::Unsupported("subsurface scalar profile: opaque double-sided nonmetal without maps, emission, transmission or coat"))?;
                    let sigma = crate::subsurface::coefficients(&extensions).map_err(|_| {
                        StaticRenderError::Unsupported(
                            "subsurface mean free path outside [1e-6,1e6] world units",
                        )
                    })?;
                    result.uniform.specular_map_flags[2] = 2;
                    result.uniform.volume = [
                        1. / sigma[0],
                        1. / sigma[1],
                        1. / sigma[2],
                        extensions.subsurface.weight as f32,
                    ];
                    result.uniform.volume_log =
                        [0., 0., 0., extensions.subsurface.anisotropy as f32];
                }
                result.uniform.factors = [
                    metallic as f32,
                    roughness as f32,
                    normal_scale as f32,
                    occlusion_strength as f32,
                ];
                result.uniform.emission = [
                    emissive[0] as f32,
                    emissive[1] as f32,
                    emissive[2] as f32,
                    1.,
                ];
                result.diagnostic = Some(PreviewDiagnostic::PbrBaseColorOnly(version.unwrap()));
                base_color
            }
            MaterialModel::Unlit { color } => {
                result.uniform.emission[3] = 0.;
                color
            }
            MaterialModel::MatCap { tint } => {
                // MatCap is view-space normal shading and deliberately ignores scene lights.
                // The mode is carried in the alpha lane of `emission`; it keeps the existing
                // compact material bind group while making the distinction explicit in WGSL.
                result.uniform.emission = [0., 0., 0., 2.];
                tint
            }
        };
        result.uniform.color = color.map(|v| v as f32);
        result.double_sided = document.double_sided;
        match document.alpha {
            AlphaMode::Opaque => {}
            AlphaMode::Mask { cutoff } => {
                result.uniform.params[2] = cutoff as f32;
                result.uniform.params[3] = 1.;
            }
            AlphaMode::Blend => {
                result.uniform.params[3] = 2.;
                result.blend = true;
            }
        }
        if let Some(binding) = document.textures.iter().find(|t| {
            t.usage
                == if matcap {
                    TextureUsage::MatCap
                } else {
                    TextureUsage::BaseColor
                }
        }) {
            result.texture = Some(resolve(source, &binding.texture)?);
            result.sampler = Some(binding.sampler);
            // MatCap derives its sampling coordinates from the surface normal.
            if !matcap {
                result.uv_sets[0] = Some(binding.uv_set as usize);
            }
            result.uniform.coordinates[0] = TextureCoordinates::from_binding(binding)?;
        }
        for (index, usage) in [
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Occlusion,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor,
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(binding) = document
                .textures
                .iter()
                .find(|binding| binding.usage == usage)
            {
                result.maps[index] = Some(resolve(source, &binding.texture)?);
                result.map_samplers[index] = Some(binding.sampler);
                if index < 4 {
                    result.uniform.map_flags[index] = 1;
                } else {
                    result.uniform.specular_map_flags[index - 4] = 1;
                }
                result.uv_sets[index + 1] = Some(binding.uv_set as usize);
                result.uniform.coordinates[index + 1] = TextureCoordinates::from_binding(binding)?;
            }
        }
        // Keep UV sets and coordinate validation for every declared binding even when no
        // payload is requested. Residency is a separate display choice.
        let demand = source.resource_demand();
        if let Some(binding) = document.textures.iter().find(|t| {
            t.usage
                == if matcap {
                    TextureUsage::MatCap
                } else {
                    TextureUsage::BaseColor
                }
        }) && !demand.needs_texture(document, binding.usage)
        {
            result.texture = None;
        }
        if !demand.pbr_maps {
            result.maps = [None; 6];
            result.uniform.map_flags = [0; 4];
            result.uniform.specular_map_flags[0] = 0;
            result.uniform.specular_map_flags[1] = 0;
        }
        if !result
            .uniform
            .color
            .iter()
            .chain(result.uniform.params.iter())
            .chain(result.uniform.factors.iter())
            .chain(result.uniform.emission.iter())
            .chain(result.uniform.extension_factors.iter())
            .chain(result.uniform.specular_f0.iter())
            .chain(result.uniform.coat_factors.iter())
            .chain(result.uniform.coat_tint.iter())
            .chain(result.uniform.transmission.iter())
            .chain(result.uniform.volume.iter())
            .chain(result.uniform.volume_log.iter())
            .all(|v| v.is_finite())
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(result)
    }
    pub(super) fn upload(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        samplers: &BTreeMap<PhysicalKey, Arc<SharedGpuResource<super::super::auxiliary::StaticSampler>>>,
        texture: &Texture,
        maps: [&Texture; 6],
        retained: MaterialRetention,
    ) -> Result<MaterialGpu, StaticRenderError> {
        let MaterialRetention {
            builtin,
            textures: retained_textures,
            samplers: retained_samplers,
        } = retained;
        let sampler = &samplers[&sampler_signature(self.sampler, texture.mips).0];
        let map_samplers: [_; 6] = std::array::from_fn(|index| {
            &samplers[&sampler_signature(self.map_samplers[index], maps[index].mips).0]
        });
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.three_d.material"),
            contents: bytemuck::bytes_of(&self.uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.material.bind-group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&texture.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler.0),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&maps[0].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[0].0),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&maps[1].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[1].0),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&maps[2].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[2].0),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(&maps[3].view),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[3].0),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(&maps[4].linear_view),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[4].0),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(&maps[5].view),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: wgpu::BindingResource::Sampler(&map_samplers[5].0),
                },
            ],
        });
        Ok(MaterialGpu {
            _uniform: uniform,
            bind_group,
            _builtin: builtin,
            _textures: retained_textures,
            _samplers: retained_samplers,
        })
    }
}

impl StaticSceneRenderer {
    pub(super) fn prepare_material_cpu(
        &self,
        version: Option<ResourceVersion>,
        document: Option<&MaterialAsset>,
        source: &dyn SceneRenderSource,
    ) -> Result<CpuMaterial, StaticRenderError> {
        let (Some(version), Some(document)) = (version, document) else {
            return CpuMaterial::new(version, document, source);
        };
        let owner = self
            .preparation_cache
            .lock()
            .unwrap()
            .materials
            .get(&version)
            .filter(|entry| entry.owner.matches(version, document))
            .map(|entry| entry.owner.clone());
        let owner = owner.or_else(|| source.material_owner(version));
        let Some(owner) = owner else {
            // Preserve the exact borrowed-source path, including a single role resolution.
            self.preparation_work(|s| s.material_metadata_validations += 1);
            return CpuMaterial::new(Some(version), Some(document), source);
        };
        if !owner.matches(version, document) {
            return Err(StaticRenderError::Missing("material owner identity"));
        }
        // Resolve every declared supported role on every snapshot, even if demand omits its
        // payload. This is source qualification, separate from immutable descriptor proof.
        let base = if matches!(document.model, MaterialModel::MatCap { .. }) {
            TextureUsage::MatCap
        } else {
            TextureUsage::BaseColor
        };
        let usages = [
            base,
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Occlusion,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor,
        ];
        if document.textures.len() > usages.len() {
            // Preserve the canonical descriptor's fast resource-budget rejection before
            // scanning any unvalidated, externally supplied binding collection.
            self.preparation_work(|s| s.material_metadata_validations += 1);
            return CpuMaterial::new(Some(version), Some(document), source);
        }
        let mut versions = [None; 7];
        for (slot, usage) in usages.into_iter().enumerate() {
            versions[slot] = document
                .textures
                .iter()
                .find(|b| b.usage == usage)
                .map(|b| resolve(source, &b.texture))
                .transpose()?;
        }
        let demand = source.resource_demand();
        let mut cache = self.preparation_cache.lock().unwrap();
        if let Some(entry) = cache.materials.get(&version).filter(|e| {
            e.owner.matches(version, document) && e.demand == demand && e.versions == versions
        }) {
            let cpu = entry.cpu.clone();
            cache.stats.material_owner_hits += 1;
            return Ok(cpu);
        }
        drop(cache);
        self.preparation_work(|s| s.material_metadata_validations += 1);
        let cpu = CpuMaterial::new(Some(version), Some(document), source)?;
        self.preparation_cache.lock().unwrap().materials.insert(
            version,
            MaterialIdentity {
                owner,
                demand,
                versions,
                cpu: cpu.clone(),
                physical: None,
            },
        );
        Ok(cpu)
    }
    pub(super) fn prepare_material_signature(
        &self,
        version: Option<ResourceVersion>,
        document: Option<&MaterialAsset>,
        cpu: &CpuMaterial,
        textures: [PhysicalKey; 7],
        samplers: [PhysicalKey; 7],
    ) -> PhysicalKey {
        let mut cache = self.preparation_cache.lock().unwrap();
        let entry = version
            .zip(document)
            .and_then(|(v, d)| cache.materials.get(&v).filter(|e| e.owner.matches(v, d)));
        let same_cpu = entry.is_some_and(|entry| {
            entry.cpu.demand == cpu.demand
                && entry.cpu.blend == cpu.blend
                && entry.cpu.double_sided == cpu.double_sided
                && bytemuck::bytes_of(&entry.cpu.uniform) == bytemuck::bytes_of(&cpu.uniform)
        });
        if same_cpu
            && let Some((old_textures, old_samplers, key)) = entry.and_then(|e| e.physical)
            && old_textures == textures
            && old_samplers == samplers
        {
            cache.stats.material_signature_hits += 1;
            return key;
        }
        cache.stats.material_signature_bytes += material_signature_bytes();
        let key = material_key(
            bytemuck::bytes_of(&cpu.uniform),
            textures,
            samplers,
            cpu.demand,
            cpu.blend,
            cpu.double_sided,
        );
        if same_cpu && let Some(entry) = version.and_then(|v| cache.materials.get_mut(&v)) {
            entry.physical = Some((textures, samplers, key));
        }
        key
    }
}
