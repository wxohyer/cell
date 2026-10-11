//! Material replacements within an already committed Static renderer. Tokens describe derived
//! resources only; the caller remains responsible for a currently authorized frozen source.
use super::*;
use std::sync::Weak;

#[derive(Clone, Debug)]
pub struct PreparedMaterialOwner {
    renderer: Weak<()>,
    generation: u64,
}
impl PreparedMaterialOwner {
    fn matches(&self, renderer: &Arc<()>, generation: u64) -> bool {
        self.generation == generation
            && self
                .renderer
                .upgrade()
                .is_some_and(|v| Arc::ptr_eq(&v, renderer))
    }
}
#[derive(Clone, Debug)]
pub struct PreparedMaterialSlot {
    owner: PreparedMaterialOwner,
    key: MaterialSourceKey,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialBindingUpdate {
    /// Retain the committed closed texture resources. Every authored binding and demand must match.
    Retain,
    /// Changed textures require validated descriptors and sealed decoded mips; no decode fallback.
    Resolve,
}
#[derive(Clone, Debug)]
pub struct MaterialReplacement {
    pub slot: PreparedMaterialSlot,
    pub source: ResourceVersion,
    pub bindings: MaterialBindingUpdate,
}
#[derive(Clone)]
pub(super) enum PreparedUpdateMode {
    Full,
    Materials(PreparedMaterialOwner),
}
#[derive(Clone)]
pub(super) struct CommittedMaterialState {
    pub source: Option<ResourceVersion>,
    pub cpu: CpuMaterial,
    bindings: Vec<TextureBinding>,
    min_uv_sets: Option<usize>,
}
impl CommittedMaterialState {
    pub fn new(
        source: Option<ResourceVersion>,
        document: Option<&MaterialAsset>,
        cpu: CpuMaterial,
        min_uv_sets: Option<usize>,
    ) -> Self {
        Self {
            source,
            cpu,
            bindings: document.map_or_else(Vec::new, |d| d.textures.clone()),
            min_uv_sets,
        }
    }
    fn textures(&self) -> BTreeSet<ResourceVersion> {
        std::iter::once(self.cpu.texture)
            .chain(self.cpu.maps)
            .flatten()
            .collect()
    }
    fn same_bindings(&self, other: &Self) -> bool {
        self.bindings == other.bindings
            && self.cpu.demand == other.cpu.demand
            && self.cpu.texture == other.cpu.texture
            && self.cpu.maps == other.cpu.maps
            && self.cpu.sampler == other.cpu.sampler
            && self.cpu.map_samplers == other.cpu.map_samplers
            && self.cpu.uv_sets == other.cpu.uv_sets
            && bytemuck::cast_slice::<_, u8>(&self.cpu.uniform.coordinates)
                == bytemuck::cast_slice::<_, u8>(&other.cpu.uniform.coordinates)
    }
    fn same_update(&self, other: &Self) -> bool {
        self.source == other.source
            && self.same_bindings(other)
            && bytemuck::bytes_of(&self.cpu.uniform) == bytemuck::bytes_of(&other.cpu.uniform)
            && self.cpu.blend == other.cpu.blend
            && self.cpu.transmission == other.cpu.transmission
            && self.cpu.solid_transmission == other.cpu.solid_transmission
            && self.cpu.double_sided == other.cpu.double_sided
    }
}
fn validate_slot_uv(
    min_uv_sets: Option<usize>,
    uv_sets: &[Option<usize>; 7],
) -> Result<(), StaticRenderError> {
    if uv_sets
        .iter()
        .flatten()
        .any(|uv| min_uv_sets.is_none_or(|n| *uv >= n))
    {
        return Err(StaticRenderError::Missing(
            "material UV set in committed slot",
        ));
    }
    Ok(())
}
pub(super) fn next_committed_generation(generation: u64) -> Result<u64, StaticRenderError> {
    generation
        .checked_add(1)
        .ok_or(StaticRenderError::Budget("committed generation"))
}
pub(super) fn material_signature_bytes() -> u64 {
    (b"cell.material.bind.v3".len() + std::mem::size_of::<MaterialUniform>() + 14 * 64 + 7) as u64
}
impl StaticSceneRenderer {
    /// Tokens are renderer-local and expire after any successful resource/metadata commit.
    pub fn prepared_material_owner(&self) -> Option<PreparedMaterialOwner> {
        (self.stats.update_generation != 0).then(|| PreparedMaterialOwner {
            renderer: Arc::downgrade(&self.material_owner),
            generation: self.stats.update_generation,
        })
    }
    pub(super) fn check_material_owner(
        &self,
        owner: &PreparedMaterialOwner,
    ) -> Result<(), StaticRenderError> {
        if !owner.matches(&self.material_owner, self.stats.update_generation) {
            return Err(StaticRenderError::Missing(
                "committed material owner/generation",
            ));
        }
        Ok(())
    }
    /// Select an Asset slot by its currently committed source, not by a caller-chosen slot number.
    pub fn prepared_material_slot(
        &self,
        owner: &PreparedMaterialOwner,
        source: ResourceVersion,
    ) -> Result<PreparedMaterialSlot, StaticRenderError> {
        self.check_material_owner(owner)?;
        let keys = self
            .material_source_slots
            .get(&source)
            .filter(|keys| keys.len() == 1)
            .ok_or(StaticRenderError::Missing(
                "missing or ambiguous committed material source",
            ))?;
        let key = *keys.first().expect("one committed slot");
        Ok(PreparedMaterialSlot {
            owner: owner.clone(),
            key,
        })
    }
    pub fn material_slot_source(
        &self,
        slot: &PreparedMaterialSlot,
    ) -> Result<ResourceVersion, StaticRenderError> {
        self.check_material_owner(&slot.owner)?;
        self.material_states
            .get(&slot.key)
            .and_then(|s| s.source)
            .ok_or(StaticRenderError::Missing("committed material slot"))
    }
    /// Replaces only existing slots. Retain is an explicit use of the previously closed texture
    /// set, not an authorization assertion. Changed bindings use the normal streamed scheduler.
    /// Empty updates are no change and preserve an existing pending replacement.
    pub fn begin_streamed_materials(
        &mut self,
        owner: &PreparedMaterialOwner,
        updates: &[MaterialReplacement],
        source: &dyn SceneRenderSource,
    ) -> Result<StreamedResourceStatus, StreamedResourceError> {
        self.check_material_owner(owner)?;
        if updates.is_empty() {
            return Ok(self.streamed_status());
        }
        if updates.len() > self.limits.max_materials {
            return Err(StaticRenderError::Budget("material replacements").into());
        }
        if self
            .streamed
            .as_ref()
            .and_then(|p| p.prepared.as_ref())
            .is_some_and(|p| matches!(p.mode, PreparedUpdateMode::Full))
        {
            return Err(ResourceBudgetError::Busy.into());
        }
        self.preparation_work(|s| s.material_only_calls = s.material_only_calls.saturating_add(1));
        let mut material_states = BTreeMap::new();
        let mut new_materials = BTreeMap::new();
        let mut textures = BTreeSet::new();
        let mut changed = false;
        for update in updates {
            self.check_material_owner(&update.slot.owner)?;
            if update.slot.owner.generation != owner.generation
                || material_states.contains_key(&update.slot.key)
            {
                return Err(StaticRenderError::Missing("duplicate material replacement").into());
            }
            let old = self
                .material_states
                .get(&update.slot.key)
                .ok_or(StaticRenderError::Missing("committed material slot"))?;
            if old.source.is_none_or(|v| v.asset != update.source.asset) {
                return Err(StaticRenderError::Missing("replacement material asset").into());
            }
            if source.resource_demand() != self.prepared_demand {
                return Err(StaticRenderError::Missing("material replacement demand").into());
            }
            let document = source
                .material(update.source)
                .ok_or(StaticRenderError::Missing("replacement material"))?;
            let cpu = CpuMaterial::new(Some(update.source), Some(document), source)?;
            let state = CommittedMaterialState::new(
                Some(update.source),
                Some(document),
                cpu.clone(),
                old.min_uv_sets,
            );
            if update.bindings == MaterialBindingUpdate::Retain && !old.same_bindings(&state) {
                return Err(
                    StaticRenderError::Missing("retained material bindings changed").into(),
                );
            }
            validate_slot_uv(old.min_uv_sets, &cpu.uv_sets)?;
            changed |= !old.same_update(&state);
            textures.extend(state.textures());
            self.preparation_work(|s| {
                s.material_slots_prepared = s.material_slots_prepared.saturating_add(1);
            });
            new_materials.insert(update.slot.key, cpu);
            material_states.insert(update.slot.key, state);
        }
        // A nonempty latest candidate equal to committed state retires an older material
        // candidate, without a resource commit. Empty updates above preserve pending work.
        if !changed {
            self.cancel_streamed_update();
            return Ok(self.streamed_status());
        }
        let mut physical_textures = BTreeMap::new();
        let mut candidate_textures = BTreeMap::new();
        let mut new_textures = BTreeMap::new();
        let mut decode_bytes = 0;
        let mut new_physical = BTreeSet::new();
        for version in &textures {
            if let Some(texture) = self.textures.get(version) {
                physical_textures.insert(*version, texture.key());
                candidate_textures.insert(*version, texture.clone());
                continue;
            }
            let texture = source
                .texture(*version)
                .ok_or(StaticRenderError::Missing("replacement texture"))?;
            self.preparation_work(|s| {
                s.texture_descriptors_validated = s.texture_descriptors_validated.saturating_add(1)
            });
            texture.validate().map_err(StaticRenderError::from)?;
            if texture.format != PixelFormat::Rgba8Unorm {
                return Err(StaticRenderError::UnsupportedTexture {
                    texture: *version,
                    format: texture.format,
                    reason: "material bindings require RGBA8",
                }
                .into());
            }
            self.preparation_work(|s| {
                s.texture_fingerprints = s.texture_fingerprints.saturating_add(1)
            });
            let physical = texture_key(texture)?;
            physical_textures.insert(*version, physical);
            if let Some(cached) = self.texture_pool.peek(physical) {
                candidate_textures.insert(*version, cached);
                continue;
            }
            let mips = source
                .decoded_mips(*version)
                .ok_or(StaticRenderError::Missing(
                    "streamed replacement decoded mips",
                ))?;
            if mips.fingerprint().as_bytes() != &physical.digest {
                return Err(StaticRenderError::Missing("replacement decoded mip identity").into());
            }
            if mips[0].width > self.device.limits().max_texture_dimension_2d
                || mips[0].height > self.device.limits().max_texture_dimension_2d
            {
                return Err(StaticRenderError::Budget("device texture dimensions").into());
            }
            let bytes = mips.iter().map(|m| m.bytes().len() as u64).sum();
            if new_physical.insert(physical) {
                add_bytes(
                    &mut decode_bytes,
                    bytes,
                    self.limits.max_decode_bytes,
                    "CPU replacement decoded resources",
                )?;
            }
            new_textures.insert(*version, mips);
        }
        let (texture_count, texture_bytes) = self.estimate_material_textures(
            &material_states,
            &physical_textures,
            &candidate_textures,
            &new_textures,
        )?;
        if texture_count > self.limits.max_textures || texture_bytes > self.limits.max_texture_bytes
        {
            return Err(StaticRenderError::Budget("replacement texture working set").into());
        }
        let mut physical_materials = BTreeMap::new();
        for (key, cpu) in &new_materials {
            let versions = [
                cpu.texture,
                cpu.maps[0],
                cpu.maps[1],
                cpu.maps[2],
                cpu.maps[3],
                cpu.maps[4],
                cpu.maps[5],
            ];
            let specs = [
                cpu.sampler,
                cpu.map_samplers[0],
                cpu.map_samplers[1],
                cpu.map_samplers[2],
                cpu.map_samplers[3],
                cpu.map_samplers[4],
                cpu.map_samplers[5],
            ];
            let texture_keys =
                versions.map(|v| v.map_or_else(|| self.builtins.key(), |v| physical_textures[&v]));
            let samplers = std::array::from_fn(|i| {
                sampler_signature(
                    specs[i],
                    versions[i].map_or(1, |v| {
                        candidate_textures
                            .get(&v)
                            .map_or_else(|| new_textures[&v].len() as u32, |t| t.mips)
                    }),
                )
                .0
            });
            self.preparation_work(|s| {
                s.material_signature_bytes = s
                    .material_signature_bytes
                    .saturating_add(material_signature_bytes())
            });
            physical_materials.insert(
                *key,
                material_key(
                    bytemuck::bytes_of(&cpu.uniform),
                    texture_keys,
                    samplers,
                    cpu.demand,
                    cpu.blend,
                    cpu.double_sided,
                ),
            );
        }
        let stats = StaticSceneStats {
            update_generation: self.stats.update_generation,
            draws: self.stats.draws,
            line_segments: self.stats.line_segments,
            geometries: self.stats.geometries,
            materials: self.stats.materials,
            textures: texture_count,
            geometry_bytes: self.stats.geometry_bytes,
            texture_bytes,
            skin_palette_bytes: self.stats.skin_palette_bytes,
            ..Default::default()
        };
        self.begin_streamed_prepared(PreparedUpdate {
            mode: PreparedUpdateMode::Materials(owner.clone()),
            material_states,
            model_owners: BTreeMap::new(),
            stats,
            draws: Vec::new(),
            lines: Vec::new(),
            geometry_keys: BTreeSet::new(),
            material_keys: new_materials.keys().copied().collect(),
            texture_keys: textures,
            physical_geometry: BTreeMap::new(),
            candidate_geometry: BTreeMap::new(),
            new_geometry: BTreeMap::new(),
            new_materials,
            physical_materials,
            physical_textures,
            candidate_textures,
            new_textures,
            lights: Vec::new(),
            diagnostics: Vec::new(),
            demand: self.prepared_demand,
        })
        .map_err(Into::into)
    }
    fn texture_deltas(
        &self,
        states: &BTreeMap<MaterialSourceKey, CommittedMaterialState>,
    ) -> BTreeMap<ResourceVersion, i64> {
        let mut delta = BTreeMap::new();
        for (key, new) in states {
            if let Some(old) = self.material_states.get(key) {
                for v in old.textures() {
                    *delta.entry(v).or_default() -= 1;
                }
            }
            for v in new.textures() {
                *delta.entry(v).or_default() += 1;
            }
        }
        delta
    }
    fn estimate_material_textures(
        &self,
        states: &BTreeMap<MaterialSourceKey, CommittedMaterialState>,
        physical: &BTreeMap<ResourceVersion, PhysicalKey>,
        cached: &BTreeMap<ResourceVersion, Arc<SharedGpuResource<Texture>>>,
        decoded: &BTreeMap<ResourceVersion, Arc<VerifiedTextureMips>>,
    ) -> Result<(usize, u64), StaticRenderError> {
        let mut count = self.textures.len();
        let mut bytes = self.stats.texture_bytes;
        let mut changes = BTreeMap::<PhysicalKey, (i64, u64)>::new();
        for (v, change) in self.texture_deltas(states) {
            let old = self.texture_users.get(&v).copied().unwrap_or(0);
            let new = i64::try_from(old).map_err(|_| StaticRenderError::Budget("texture users"))?
                + change;
            if new < 0 {
                return Err(StaticRenderError::Missing("texture reference count"));
            }
            if old > 0 && new == 0 {
                count -= 1;
                let t = &self.textures[&v];
                let e = changes.entry(t.key()).or_insert((0, t.bytes));
                e.0 -= 1;
            }
            if old == 0 && new > 0 {
                count = count
                    .checked_add(1)
                    .ok_or(StaticRenderError::Budget("textures"))?;
                let n = cached.get(&v).map_or_else(
                    || decoded[&v].iter().map(|m| m.bytes().len() as u64).sum(),
                    |t| t.bytes,
                );
                let e = changes.entry(physical[&v]).or_insert((0, n));
                e.0 += 1;
            }
        }
        for (key, (change, n)) in changes {
            let old = self.texture_physical_users.get(&key).copied().unwrap_or(0) as i64;
            let new = old + change;
            if new < 0 {
                return Err(StaticRenderError::Missing(
                    "texture physical reference count",
                ));
            }
            if old > 0 && new == 0 {
                bytes = bytes
                    .checked_sub(n)
                    .ok_or(StaticRenderError::Budget("texture bytes"))?;
            }
            if old == 0 && new > 0 {
                bytes = bytes
                    .checked_add(n)
                    .ok_or(StaticRenderError::Budget("texture bytes"))?;
            }
        }
        Ok((count, bytes))
    }
    pub(super) fn install_material_states(
        &mut self,
        states: BTreeMap<MaterialSourceKey, CommittedMaterialState>,
        physical: &BTreeMap<ResourceVersion, PhysicalKey>,
    ) {
        for (version, change) in self.texture_deltas(&states) {
            let old = self.texture_users.get(&version).copied().unwrap_or(0);
            let new = (old as i64 + change) as usize;
            if old > 0 && new == 0 {
                let key = self.textures[&version].key();
                let n = self
                    .texture_physical_users
                    .get_mut(&key)
                    .expect("committed physical users");
                *n -= 1;
                if *n == 0 {
                    self.texture_physical_users.remove(&key);
                }
                self.texture_users.remove(&version);
                self.textures.remove(&version);
            } else if new > 0 {
                if old == 0 {
                    *self
                        .texture_physical_users
                        .entry(physical[&version])
                        .or_default() += 1;
                }
                self.texture_users.insert(version, new);
            }
        }
        for (key, state) in states {
            match (
                self.diagnostic_slots.get(&key).copied(),
                state.cpu.diagnostic.clone(),
            ) {
                (Some(index), Some(value)) => self.diagnostics[index] = value,
                (Some(index), None) => {
                    self.diagnostics.swap_remove(index);
                    self.diagnostic_keys.swap_remove(index);
                    self.diagnostic_slots.remove(&key);
                    if let Some(moved) = self.diagnostic_keys.get(index) {
                        self.diagnostic_slots.insert(*moved, index);
                    }
                }
                (None, Some(value)) => {
                    self.diagnostic_slots.insert(key, self.diagnostics.len());
                    self.diagnostic_keys.push(key);
                    self.diagnostics.push(value);
                }
                (None, None) => {}
            }
            if let Some(old) = self.material_states.get(&key).and_then(|s| s.source) {
                let slots = self
                    .material_source_slots
                    .get_mut(&old)
                    .expect("committed source slots");
                slots.remove(&key);
                if slots.is_empty() {
                    self.material_source_slots.remove(&old);
                }
            }
            if let Some(version) = state.source {
                self.material_source_slots
                    .entry(version)
                    .or_default()
                    .insert(key);
            }
            self.material_states.insert(key, state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    struct Empty;
    impl SceneRenderSource for Empty {
        fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
            r.revision.map(|revision| ResourceVersion {
                asset: r.asset,
                revision,
            })
        }
        fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
            panic!("material-only must not ask for Model")
        }
        fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
            None
        }
        fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
            panic!("Retain must not ask for texture")
        }
        fn block(&self, _: &DataBlock) -> Option<&[u8]> {
            panic!("material-only must not read payload")
        }
    }
    fn state() -> CommittedMaterialState {
        let mut ids = SequenceIdGenerator::new(6);
        let source = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let texture = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let document = MaterialAsset {
            model: MaterialModel::Unlit { color: [1.; 4] },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![TextureBinding {
                id: LocalId::new("base").unwrap(),
                texture: AssetRef {
                    asset: texture.asset,
                    revision: Some(texture.revision),
                },
                usage: TextureUsage::BaseColor,
                color_space: ColorSpace::Srgb,
                channels: TextureChannels::Rgba,
                uv_set: 0,
                transform: TextureTransform {
                    offset: [0.; 2],
                    scale: [1.; 2],
                    rotation: 0.,
                },
                sampler: Sampler {
                    wrap_u: WrapMode::Repeat,
                    wrap_v: WrapMode::Repeat,
                    min: FilterMode::Nearest,
                    mag: FilterMode::Nearest,
                    mip: None,
                },
            }],
        };
        let cpu = CpuMaterial::new(Some(source), Some(&document), &Empty).unwrap();
        CommittedMaterialState::new(Some(source), Some(&document), cpu, Some(1))
    }
    #[test]
    fn retained_signature_covers_authored_binding_and_resolved_demand() {
        let old = state();
        let mutations: &[fn(&mut CommittedMaterialState)] = &[
            |s| s.bindings[0].id = LocalId::new("other").unwrap(),
            |s| s.bindings[0].texture.revision = None,
            |s| s.bindings[0].uv_set = 1,
            |s| s.bindings[0].transform.offset[0] = 0.1,
            |s| s.bindings[0].sampler.wrap_u = WrapMode::ClampToEdge,
            |s| s.cpu.texture = None,
            |s| s.cpu.sampler = None,
            |s| s.cpu.uv_sets[0] = Some(2),
            |s| s.cpu.demand.pbr_maps = false,
            |s| s.bindings.clear(),
        ];
        for change in mutations {
            let mut new = old.clone();
            change(&mut new);
            assert!(!old.same_bindings(&new));
        }
        assert!(old.same_bindings(&old));
    }
    #[test]
    fn uniform_and_alpha_changes_keep_bindings_but_are_not_no_change() {
        let old = state();
        for change in [
            |s: &mut CommittedMaterialState| s.cpu.uniform.color[0] = 0.25,
            |s: &mut CommittedMaterialState| s.cpu.blend = true,
            |s: &mut CommittedMaterialState| s.cpu.double_sided = true,
        ] {
            let mut new = old.clone();
            change(&mut new);
            assert!(old.same_bindings(&new));
            assert!(!old.same_update(&new));
        }
        assert!(old.same_update(&old));
    }
    #[test]
    fn source_revision_is_independent_of_small_gpu_signature() {
        let old = state();
        let mut new = old.clone();
        let mut ids = SequenceIdGenerator::new(99);
        new.source.as_mut().unwrap().revision = ids.generate();
        assert!(old.same_bindings(&new));
        assert!(!old.same_update(&new));
        assert_eq!(
            bytemuck::bytes_of(&old.cpu.uniform),
            bytemuck::bytes_of(&new.cpu.uniform)
        );
        // v3: 432-byte optical/seven-coordinate uniform, seven texture and
        // seven sampler keys (64 bytes each), 21-byte domain and seven flags.
        // v2 was 21 + 240 + 10*64 + 7 = 908 bytes: +192 uniform, +256 keys.
        assert_eq!(std::mem::size_of::<MaterialUniform>(), 432);
        assert_eq!(material_signature_bytes(), 21 + 432 + 14 * 64 + 7);
        assert_eq!(material_signature_bytes(), 908 + 192 + 256);
    }
    #[test]
    fn weak_owner_does_not_retain_resources_and_other_renderer_is_distinct() {
        let marker = Arc::new(());
        let other = Arc::new(());
        let token = PreparedMaterialOwner {
            renderer: Arc::downgrade(&marker),
            generation: 1,
        };
        assert!(token.matches(&marker, 1));
        assert!(!token.matches(&other, 1));
        assert!(!token.matches(&marker, 2));
        assert_eq!(Arc::strong_count(&marker), 1);
        drop(marker);
        assert!(token.renderer.upgrade().is_none());
    }
    #[test]
    fn committed_uv_capacity_and_generation_are_bounded_without_model_reads() {
        assert!(validate_slot_uv(Some(1), &[Some(0), None, None, None, None, None, None]).is_ok());
        assert!(validate_slot_uv(Some(1), &[None, Some(1), None, None, None, None, None]).is_err());
        assert!(validate_slot_uv(None, &[Some(0), None, None, None, None, None, None]).is_err());
        assert!(validate_slot_uv(None, &[None; 7]).is_ok());
        assert_eq!(next_committed_generation(0).unwrap(), 1);
        assert!(next_committed_generation(u64::MAX).is_err());
    }
}
