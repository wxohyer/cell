//! 托管模式特效帧的 CPU 侧几何/纹理规划、物理键生成与合批辅助。

use super::*;

pub(super) struct ManagedRenderer {
    pub(super) resources: Arc<DeviceResources>,
    pub(super) consumer: ConsumerLease,
    pub(super) textures: Arc<TexturePool>,
    pub(super) geometries: Arc<SharedGpuPool<Geometry>>,
    pub(super) auxiliary: Arc<auxiliary::Auxiliary>,
    pub(super) streamed: streamed::StreamedEffects,
    pub(super) bindings: BTreeMap<PhysicalKey, Arc<ManagedTexture>>,
}
pub(super) struct ManagedTexture {
    // Bindings retain the texture internally, so destroy them before its final physical lease.
    pub(super) binding: wgpu::BindGroup,
    pub(super) _source: Arc<DecodedTextureMip>,
    pub(super) _verified: Option<Arc<VerifiedTextureMips>>,
    pub(super) _allocation: Arc<SharedGpuResource<TextureAllocation>>,
    pub(super) _support: Arc<SharedGpuResource<auxiliary::Support>>,
}
pub(super) struct ManagedDraw {
    pub(super) texture: Arc<ManagedTexture>,
    pub(super) geometry: Arc<SharedGpuResource<Geometry>>,
    pub(super) blend: BlendMode,
    pub(super) range: std::ops::Range<u32>,
}
pub(super) struct ManagedFrame {
    pub(super) budget: DeviceBudget,
    pub(super) draws: Vec<ManagedDraw>,
    pub(super) pipelines: BTreeMap<u8, Arc<SharedGpuResource<auxiliary::Pipeline>>>,
    pub(super) volumes: Vec<volume::PreparedVolume>,
    pub(super) volume_support: Option<Arc<SharedGpuResource<volume::Support>>>,
    pub(super) _support: Arc<SharedGpuResource<auxiliary::Support>>,
    pub(super) leases: Vec<ResourceLease>,
}
pub(super) struct TexturePlan {
    pub(super) upload: Arc<PreparedUpload>,
    pub(super) base: Arc<DecodedTextureMip>,
    pub(super) verified: Option<Arc<VerifiedTextureMips>>,
    pub(super) bytes: u64,
}
pub(super) struct GeometryPlan {
    pub(super) shape: SurfaceGeometry,
    pub(super) source: Option<Arc<DecodedPrimitive>>,
    // Keeps a cached allocation alive through full-candidate validation/admission.
    pub(super) cached: Option<Arc<SharedGpuResource<Geometry>>>,
    pub(super) data: Option<(Vec<Vertex>, Vec<u32>)>,
    pub(super) center: [f64; 3],
    pub(super) bytes: u64,
}
pub(super) struct CpuDraw {
    pub(super) texture: PhysicalKey,
    pub(super) geometry: PhysicalKey,
    pub(super) instance: Instance,
    pub(super) depth: f64,
    pub(super) id: (u64, SortId),
    pub(super) blend: BlendMode,
}
pub(super) struct CpuDrawContext<'a> {
    pub(super) resources: &'a EffectRenderResources,
    pub(super) camera: EffectCamera,
    pub(super) limits: EffectRenderLimits,
    pub(super) managed: &'a ManagedRenderer,
}

pub(super) struct CpuFrame {
    pub(super) defer_geometry: bool,
    pub(super) textures: BTreeMap<PhysicalKey, TexturePlan>,
    pub(super) geometries: BTreeMap<PhysicalKey, GeometryPlan>,
    pub(super) texture_memo: BTreeMap<(usize, Option<[u8; 32]>), PhysicalKey>,
    pub(super) geometry_memo: BTreeMap<(GeometryKey, Option<[u8; 32]>), PhysicalKey>,
    pub(super) draws: Vec<CpuDraw>,
    pub(super) volumes: Vec<volume::CpuVolume>,
    pub(super) texture_bytes: u64,
    pub(super) geometry_bytes: u64,
}
pub(super) fn physical_key(tag: &[u8], digest: [u8; 32]) -> PhysicalKey {
    let mut representation = [0; 32];
    representation[..tag.len()].copy_from_slice(tag);
    PhysicalKey {
        digest,
        representation,
    }
}
pub(super) fn private_frame_key(tag: &[u8]) -> Result<PhysicalKey, EffectRenderError> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let serial = NEXT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| EffectRenderError::Budget("frame identity"))?;
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&serial.to_le_bytes());
    Ok(physical_key(tag, digest))
}
impl CpuFrame {
    pub(super) fn new(defer_geometry: bool) -> Self {
        Self {
            defer_geometry,
            textures: BTreeMap::new(),
            geometries: BTreeMap::new(),
            texture_memo: BTreeMap::new(),
            geometry_memo: BTreeMap::new(),
            draws: Vec::new(),
            volumes: Vec::new(),
            texture_bytes: 0,
            geometry_bytes: 0,
        }
    }
    pub(super) fn texture(
        &mut self,
        resources: &EffectRenderResources,
        texture: &LocalId,
        limits: EffectRenderLimits,
        device: &wgpu::Device,
    ) -> Result<PhysicalKey, EffectRenderError> {
        let source = resources
            .textures
            .get(texture)
            .ok_or_else(|| EffectRenderError::Missing(format!("texture {:?}", texture)))?;
        let verified = resources.verified_textures.get(texture);
        if source.format() != cell_3d::asset::PixelFormat::Rgba8Unorm {
            return Err(EffectRenderError::UnsupportedTexture(format!(
                "{:?}: RGBA16F is outside the effect color/alpha profile",
                texture
            )));
        }
        if verified.is_some_and(|v| v.first().is_none_or(|base| !Arc::ptr_eq(base, source))) {
            return Err(EffectRenderError::Invalid(
                "verified texture must retain its canonical base mip Arc",
            ));
        }
        let identity = (
            Arc::as_ptr(source) as usize,
            verified.map(|v| *v.fingerprint().as_bytes()),
        );
        if let Some(key) = self.texture_memo.get(&identity) {
            return Ok(*key);
        }
        let base_bytes = u64::from(source.width)
            .checked_mul(u64::from(source.height))
            .and_then(|n| n.checked_mul(4))
            .ok_or(EffectRenderError::Budget("texture dimensions"))?;
        if source.width == 0 || source.height == 0 || base_bytes != source.bytes().len() as u64 {
            return Err(EffectRenderError::Invalid("RGBA8 dimensions"));
        }
        if source.width.max(source.height)
            > limits
                .max_texture_dimension
                .min(device.limits().max_texture_dimension_2d)
        {
            return Err(EffectRenderError::Budget("texture dimensions"));
        }
        let upload = if let Some(verified) = verified {
            PreparedUpload::verified_rgba8_mips(verified.clone())?
        } else {
            PreparedUpload::decoded_rgba8_base(source.clone())?
        };
        let key = upload.physical_key();
        let bytes = upload.info().bytes;
        if !self.textures.contains_key(&key) {
            self.texture_bytes = self
                .texture_bytes
                .checked_add(bytes)
                .ok_or(EffectRenderError::Budget("textures"))?;
            if self.texture_bytes > limits.max_texture_bytes
                || self.textures.len() >= limits.max_textures
            {
                return Err(EffectRenderError::Budget("texture working set"));
            }
            self.textures.insert(
                key,
                TexturePlan {
                    upload,
                    base: source.clone(),
                    verified: verified.cloned(),
                    bytes,
                },
            );
        }
        self.texture_memo.insert(identity, key);
        Ok(key)
    }
    pub(super) fn geometry(
        &mut self,
        shape: &SurfaceGeometry,
        resources: &EffectRenderResources,
        limits: EffectRenderLimits,
        managed: &ManagedRenderer,
    ) -> Result<PhysicalKey, EffectRenderError> {
        let mut hash = Sha256::new();
        let (identity, source, verified) = match shape {
            SurfaceGeometry::Quad { size } => {
                if !size.iter().all(|v| v.is_finite() && *v > 0. && *v <= 10.) {
                    return Err(EffectRenderError::Invalid("quad size"));
                }
                hash.update(b"cell.fx.unit-quad.v1");
                (GeometryKey::Quad, None, None)
            }
            SurfaceGeometry::CylinderShell {
                radius,
                height,
                segments,
                pivot,
            } => {
                if ![radius, height]
                    .iter()
                    .all(|v| v.is_finite() && **v > 0. && **v <= 10.)
                    || !(8..=64).contains(segments)
                {
                    return Err(EffectRenderError::Invalid("cylinder dimensions"));
                }
                let pivot = match pivot {
                    CylinderPivot::Center => 0,
                    CylinderPivot::Top => 1,
                    CylinderPivot::Bottom => 2,
                };
                hash.update(b"cell.fx.cylinder.v1");
                hash.update(radius.to_le_bytes());
                hash.update(height.to_le_bytes());
                hash.update(segments.to_le_bytes());
                hash.update([pivot]);
                (
                    GeometryKey::Cylinder(radius.to_bits(), height.to_bits(), *segments, pivot),
                    None,
                    None,
                )
            }
            SurfaceGeometry::ModelPrimitive {
                model,
                node,
                primitive,
            } => {
                let id = EffectPrimitiveKey {
                    model: model.clone(),
                    node: node.clone(),
                    primitive: primitive.clone(),
                };
                let source = resources
                    .primitives
                    .get(&id)
                    .ok_or_else(|| EffectRenderError::Missing(format!("primitive {id:?}")))?;
                let verified = resources.verified_primitives.get(&id);
                if verified.is_some_and(|v| !Arc::ptr_eq(&v.decoded_arc(), source)) {
                    return Err(EffectRenderError::Invalid(
                        "verified primitive must retain its canonical decoded Arc",
                    ));
                }
                (
                    GeometryKey::Model(Arc::as_ptr(source) as usize),
                    Some(source.clone()),
                    verified.cloned(),
                )
            }
        };
        let memo = (
            identity.clone(),
            verified.as_ref().map(|v| *v.fingerprint().as_bytes()),
        );
        if let Some(key) = self.geometry_memo.get(&memo) {
            return Ok(*key);
        }
        if let Some(source) = &source {
            let uv = validated_model_uv(source)?;
            if let Some(verified) = &verified {
                hash.update(verified.fingerprint().as_bytes());
            } else {
                hash.update(b"cell.fx.position-uv-index.v1");
                hash.update((source.positions.len() as u64).to_le_bytes());
                for value in source.positions.iter().flatten().chain(uv.iter().flatten()) {
                    hash.update(value.to_le_bytes());
                }
                hash.update((source.indices.len() as u64).to_le_bytes());
                for value in &source.indices {
                    hash.update(value.to_le_bytes());
                }
            }
        }
        let key = physical_key(
            if verified.is_some() {
                b"cell.fx.verified-proxy.v1"
            } else {
                b"cell.fx.proxy.v1"
            },
            hash.finalize().into(),
        );
        if !self.geometries.contains_key(&key) {
            let cached = managed.geometries.peek(key);
            let (bytes, data, center) = if let Some(cached) = &cached {
                (cached.bytes, None, cached.center)
            } else {
                let expected = match &identity {
                    GeometryKey::Quad => 4 * std::mem::size_of::<Vertex>() as u64 + 6 * 4,
                    GeometryKey::Cylinder(_, _, segments, _) => {
                        (u64::from(*segments) + 1) * 2 * std::mem::size_of::<Vertex>() as u64
                            + u64::from(*segments) * 6 * 4
                    }
                    GeometryKey::Model(_) => {
                        let s = source.as_ref().unwrap();
                        s.positions.len() as u64 * std::mem::size_of::<Vertex>() as u64
                            + s.indices.len() as u64 * 4
                    }
                };
                if expected
                    > limits
                        .max_geometry_bytes
                        .saturating_sub(self.geometry_bytes)
                    || expected > managed.resources.device().limits().max_buffer_size
                {
                    return Err(EffectRenderError::Budget("proxy geometry working set"));
                }
                if self.defer_geometry {
                    (
                        expected,
                        None,
                        streamed::geometry_center(shape, source.as_deref()),
                    )
                } else {
                    let (vertices, indices) = geometry_data(shape, source.as_deref())?;
                    let center = geometry_center(&vertices);
                    (expected, Some((vertices, indices)), center)
                }
            };
            self.geometry_bytes = self
                .geometry_bytes
                .checked_add(bytes)
                .ok_or(EffectRenderError::Budget("proxy geometry"))?;
            if self.geometry_bytes > limits.max_geometry_bytes {
                return Err(EffectRenderError::Budget("proxy geometry working set"));
            }
            self.geometries.insert(
                key,
                GeometryPlan {
                    shape: shape.clone(),
                    source,
                    cached,
                    data,
                    center,
                    bytes,
                },
            );
        }
        self.geometry_memo.insert(memo, key);
        Ok(key)
    }
    pub(super) fn push(
        &mut self,
        shape: &SurfaceGeometry,
        output: &EvaluatedOutput,
        mut matrix: [[f64; 4]; 4],
        color: [f32; 4],
        id: (u64, SortId),
        context: CpuDrawContext<'_>,
    ) -> Result<PhysicalKey, EffectRenderError> {
        let CpuDrawContext {
            resources,
            camera,
            limits,
            managed,
        } = context;
        let texture = self.texture(
            resources,
            &output.texture,
            limits,
            managed.resources.device(),
        )?;
        let geometry = self.geometry(shape, resources, limits, managed)?;
        if let SurfaceGeometry::Quad { size } = shape {
            for (row, scale) in matrix[..2].iter_mut().zip(size) {
                for value in &mut row[..3] {
                    *value *= scale;
                }
            }
        }
        let instance = gpu_instance(
            matrix,
            color,
            output,
            &self.textures[&texture].base,
            camera.scene.origin,
        )?;
        self.draws.push(CpuDraw {
            texture,
            geometry,
            instance,
            depth: geometry_depth(matrix, self.geometries[&geometry].center, camera.scene),
            id,
            blend: output.blend,
        });
        Ok(texture)
    }
}
pub(super) fn geometry_center(vertices: &[Vertex]) -> [f64; 3] {
    std::array::from_fn(|axis| {
        let lo = vertices
            .iter()
            .map(|v| v.position[axis])
            .fold(f32::INFINITY, f32::min);
        let hi = vertices
            .iter()
            .map(|v| v.position[axis])
            .fold(f32::NEG_INFINITY, f32::max);
        (lo as f64 + hi as f64) * 0.5
    })
}

