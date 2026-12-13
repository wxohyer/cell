//! 静态场景渲染器的投影同步、材质/网格/蒙皮增量准备与提交逻辑。

use super::*;

impl StaticSceneRenderer {
    pub fn update(
        &mut self,
        projection: &SceneProjection,
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        let lights = super::super::area_lighting::render_lights(projection)?;
        let mut prepared = self.prepare_update(
            projection.draws.iter().map(RenderDraw::from),
            &lights,
            source,
            false,
            None,
        )?;
        prepared.lines = super::super::lines::collect(projection)?;
        prepared.stats.line_segments = prepared.lines.iter().map(|line| line.segment_count()).sum();
        self.cancel_streamed_update();
        self.commit_update(prepared)
    }

    /// Update a standalone Model projection without an author Scene, entity or
    /// component. Uses the same validated resources, budgets and GPU cache as update.
    pub fn update_model(
        &mut self,
        projection: &ModelProjection,
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        if projection
            .draws
            .iter()
            .any(|draw| draw.geometry.model != projection.model)
        {
            return Err(StaticRenderError::Missing("model projection identity"));
        }
        self.update_draws(projection.draws.iter().map(RenderDraw::from), &[], source)
    }

    /// Change only world transforms of an already accepted rigid model set. The caller
    /// must still hold the same authorized, immutable resource snapshot. This never
    /// resolves new bindings. Return false without mutation if a full update is needed.
    pub fn try_update_rigid_model_transforms(
        &mut self,
        projections: &[ModelProjection],
    ) -> Result<bool, StaticRenderError> {
        if self.streamed.is_some()
            || self.draws.is_empty()
            || projections.len() > self.limits.max_draws
        {
            return Ok(false);
        }
        let mut accepted = self.draws.iter();
        for projection in projections {
            for draw in &projection.draws {
                let Some((old, _, _)) = accepted.next() else {
                    return Ok(false);
                };
                let det = draw.world.determinant();
                if !draw.world.is_finite() || !det.is_finite() {
                    return Err(StaticRenderError::NonFinite);
                }
                if det == 0.
                    || old.scene_id.is_some()
                    || draw.skin_palette.is_some()
                    || old.skin_palette.is_some()
                    || draw.geometry.model != projection.model
                    || old.geometry.model() != Some(&draw.geometry)
                    || old.node != draw.node
                    || old.material != draw.material
                {
                    return Ok(false);
                }
            }
        }
        if accepted.next().is_some() {
            return Ok(false);
        }
        // All identities and transforms were checked before touching the live draws.
        // No resource update occurred, so the committed resource generation stays put.
        for ((old, _, _), draw) in self
            .draws
            .iter_mut()
            .zip(projections.iter().flat_map(|p| &p.draws))
        {
            old.world = draw.world;
        }
        Ok(true)
    }

    /// Compose independent Model projections (for example a skinned subject and preview floor)
    /// without manufacturing Scene identities. Budgets apply to the complete accepted set.
    pub fn update_models(
        &mut self,
        projections: &[ModelProjection],
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        let count = projections.iter().try_fold(0_usize, |count, projection| {
            count
                .checked_add(projection.draws.len())
                .filter(|count| *count <= self.limits.max_draws && *count <= u32::MAX as usize)
                .ok_or(StaticRenderError::Budget("draws"))
        })?;
        if projections.iter().any(|projection| {
            projection
                .draws
                .iter()
                .any(|draw| draw.geometry.model != projection.model)
        }) {
            return Err(StaticRenderError::Missing("model projection identity"));
        }
        let mut draws = Vec::with_capacity(count);
        draws.extend(
            projections
                .iter()
                .flat_map(|projection| projection.draws.iter().map(RenderDraw::from)),
        );
        self.update_draws(draws.into_iter(), &[], source)
    }

    fn update_draws(
        &mut self,
        input: impl ExactSizeIterator<Item = RenderDraw>,
        lights: &[cell_3d::projection::ProjectedLight],
        source: &dyn SceneRenderSource,
    ) -> Result<(), StaticRenderError> {
        let prepared = self.prepare_update(input, lights, source, false, None)?;
        self.cancel_streamed_update();
        self.commit_update(prepared)
    }
    pub(super) fn prepare_update(
        &self,
        input: impl ExactSizeIterator<Item = RenderDraw>,
        lights: &[cell_3d::projection::ProjectedLight],
        source: &dyn SceneRenderSource,
        require_prepared: bool,
        wireframe_model: Option<ResourceVersion>,
    ) -> Result<PreparedUpdate, StaticRenderError> {
        self.preparation_work(|stats| stats.preparation_calls += 1);
        if lights.len() > super::super::area_lighting::MAX_RENDER_LIGHTS {
            return Err(StaticRenderError::Budget("lights"));
        }
        for light in lights {
            light.light.validate()?;
            if !light.world.is_finite() {
                return Err(StaticRenderError::NonFinite);
            }
        }
        if input.len() > self.limits.max_draws || input.len() > u32::MAX as usize {
            return Err(StaticRenderError::Budget("draws"));
        }
        let mut stats = StaticSceneStats::default();
        let mut draws = Vec::with_capacity(input.len());
        let mut geometry_keys = BTreeSet::new();
        let mut material_keys = BTreeSet::new();
        let mut material_geometry =
            BTreeMap::<MaterialSourceKey, BTreeSet<GeometrySourceKey>>::new();
        let mut draw_counter = FullDrawCounter {
            renderer: self,
            examined: 0,
        };
        for draw in input {
            draw_counter.examined = draw_counter.examined.saturating_add(1);
            if let Some(plane) = draw.section_plane {
                let length = plane[0].hypot(plane[1]).hypot(plane[2]);
                if !plane.iter().all(|v| v.is_finite()) || (length - 1.).abs() > 1e-6 {
                    return Err(StaticRenderError::NonFinite);
                }
            }
            let determinant = draw.world.determinant();
            if !draw.world.is_finite() || !determinant.is_finite() {
                return Err(StaticRenderError::NonFinite);
            }
            if let Some(palette) = &draw.skin_palette {
                if palette.len() > cell_3d::skinning::MAX_JOINTS {
                    return Err(StaticRenderError::Budget("skin palette"));
                }
                if palette
                    .iter()
                    .flatten()
                    .flatten()
                    .any(|value| !value.is_finite())
                {
                    return Err(StaticRenderError::NonFinite);
                }
            }
            let material = draw
                .material
                .as_ref()
                .map(|r| resolve(source, r))
                .transpose()?;
            let material = match material {
                Some(version) => MaterialSourceKey::Asset(version),
                None if matches!(draw.geometry, GeometrySourceKey::Generated(_)) => {
                    MaterialSourceKey::BuiltinGeneratedNeutral
                }
                None => MaterialSourceKey::ModelDefault,
            };
            geometry_keys.insert(draw.geometry.clone());
            material_keys.insert(material);
            material_geometry
                .entry(material)
                .or_default()
                .insert(draw.geometry.clone());
            // A zero-scale Model node is hidden at this pose. Keep its resources authorized and
            // resident, then admit its draw when an animation makes the transform invertible.
            if determinant != 0.0 {
                draws.push((draw, material));
            }
        }
        stats.draws = draws.len();
        if geometry_keys.len() > self.limits.max_geometries {
            return Err(StaticRenderError::Budget("geometries"));
        }
        if material_keys.len() > self.limits.max_materials {
            return Err(StaticRenderError::Budget("materials"));
        }
        // Bound all unique dynamic poses before decoding or allocating GPU resources. Hashes
        // only accelerate lookup; compare complete matrices to make collisions harmless.
        let mut required_palettes = BTreeMap::<PaletteKey, Vec<PaletteValues>>::new();
        for (draw, _) in &draws {
            if let Some(values) = &draw.skin_palette {
                let variants = required_palettes
                    .entry(palette_key(draw, values))
                    .or_default();
                if !variants
                    .iter()
                    .any(|saved| saved.as_ref() == values.as_ref())
                {
                    add_bytes(
                        &mut stats.skin_palette_bytes,
                        SKIN_PALETTE_BYTES,
                        self.limits.max_skin_palette_bytes,
                        "skin palette bytes",
                    )?;
                    variants.push(values.clone());
                }
            }
        }
        // Complete input validation and admission before any GPU resource is allocated or uploaded.
        let mut physical_geometry = GeometryKeys::new();
        let mut candidate_geometry = BTreeMap::new();
        let mut counted_geometry = BTreeSet::new();
        let mut new_geometry = BTreeMap::new();
        let mut cpu_geometry: BTreeMap<PhysicalKey, Arc<VerifiedPrimitive>> = BTreeMap::new();
        let mut checked_models = BTreeMap::new();
        let mut model_owners = BTreeMap::new();
        let mut checked_model_versions = BTreeSet::new();
        let mut live_models: BTreeSet<_> = geometry_keys
            .iter()
            .filter_map(|key| key.model().map(|key| key.model))
            .collect();
        live_models.extend(
            self.draws
                .iter()
                .filter_map(|(draw, _, _)| draw.geometry.model().map(|key| key.model)),
        );
        if let Some(pending) = self
            .streamed
            .as_ref()
            .and_then(|pending| pending.prepared.as_ref())
        {
            live_models.extend(
                pending
                    .geometry_keys
                    .iter()
                    .filter_map(|key| key.model().map(|key| key.model)),
            );
        }
        self.retain_preparation_models(&live_models);

        let mut decode_bytes = 0;
        for source_key in &geometry_keys {
            if let GeometrySourceKey::Generated(key) = source_key {
                self.prepare_generated_geometry(
                    key,
                    source_key,
                    source,
                    &mut physical_geometry,
                    &mut candidate_geometry,
                    &mut counted_geometry,
                    &mut new_geometry,
                    &mut cpu_geometry,
                    &mut decode_bytes,
                    &mut stats,
                )?;
                continue;
            }
            let key = source_key.model().expect("Model source branch");
            // Cache residency is not proof that the current authorized snapshot still contains
            // the resource. Require its presence even when no decoding/upload is needed.
            let model = source
                .model(key.model)
                .ok_or(StaticRenderError::Missing("model"))?;
            if checked_model_versions.insert(key.model) {
                if let Some(owner) = self.prepare_model_identity(key.model, model, source)? {
                    model_owners.insert(key.model, owner);
                } else {
                    checked_models.insert(key.model, model.validated()?);
                    self.preparation_work(|stats| stats.model_metadata_validations += 1);
                }
            }
            let mut physical = self.prepare_geometry_identity(
                key.model,
                model_owners.get(&key.model),
                model,
                &key.primitive,
            )?;
            let wireframe = wireframe_model == Some(key.model);
            if wireframe {
                physical = with_wire_indices(physical);
            }
            physical_geometry.insert(source_key.clone(), physical);
            let cached = self
                .geometries
                .get(source_key)
                .filter(|old| old.key() == physical)
                .cloned()
                .or_else(|| self.geometry_pool.peek(physical));
            let bytes = if let Some(old) = cached {
                validate_joint_context(model, old.max_joint_index)?;
                candidate_geometry.insert(source_key.clone(), old.clone());

                if self
                    .geometries
                    .get(source_key)
                    .is_some_and(|old| old.key() == physical)
                {
                    stats.geometry_cache_hits += 1;
                }
                old.bytes
            } else {
                let primitive = model
                    .meshes
                    .iter()
                    .flat_map(|m| &m.primitives)
                    .find(|p| p.id == key.primitive)
                    .ok_or(StaticRenderError::Missing("primitive"))?;
                let index_count = if wireframe {
                    primitive.indices.count.checked_mul(2)
                } else {
                    Some(primitive.indices.count)
                };
                if index_count.is_none_or(|count| count > u32::MAX as u64) {
                    return Err(StaticRenderError::Budget("index count"));
                }
                let pending_decoded = self
                    .streamed
                    .as_ref()
                    .and_then(|pending| pending.prepared.as_ref())
                    .filter(|pending| {
                        model_owners
                            .get(&key.model)
                            .zip(pending.model_owners.get(&key.model))
                            .is_some_and(|(a, b)| a.same_allocation(b))
                            && pending.physical_geometry.get(source_key) == Some(&physical)
                    })
                    .and_then(|pending| pending.new_geometry.get(source_key))
                    .map(|value| value.0.clone());
                let reused_pending = pending_decoded.is_some();
                let (decoded, cpu_hit) = if let Some(prepared) = cpu_geometry.get(&physical) {
                    stats.geometry_cpu_cache_hits += 1;
                    (prepared.clone(), true)
                } else if let Some(prepared) = pending_decoded.or_else(|| {
                    self.preparation_work(|stats| stats.decoded_source_queries += 1);
                    source.decoded_primitive(key)
                }) {
                    if reused_pending {
                        self.preparation_work(|stats| stats.pending_decoded_reuses += 1);
                    }
                    if prepared.fingerprint().as_bytes() != &physical.digest {
                        return Err(StaticRenderError::Missing(
                            "shared decoded primitive identity",
                        ));
                    }
                    stats.geometry_cpu_cache_hits += 1;
                    (prepared, true)
                } else {
                    if require_prepared {
                        return Err(StaticRenderError::Missing("streamed decoded primitive"));
                    }
                    if let std::collections::btree_map::Entry::Vacant(e) =
                        checked_models.entry(key.model)
                    {
                        e.insert(model.validated()?);
                    }
                    (
                        Arc::new(checked_models[&key.model].decode_verified_primitive(
                            &key.primitive,
                            self.limits.max_decode_bytes - decode_bytes,
                            |b| source.block(b),
                        )?),
                        false,
                    )
                };
                if !reused_pending {
                    validate_joint_context(model, decoded_max_joint(&decoded))?;
                }
                let decoded_bytes = decoded.positions.len() as u64 * 12
                    + decoded.indices.len() as u64 * 4
                    + decoded.normals.as_ref().map_or(0, |v| v.len() as u64 * 12)
                    + decoded.tangents.as_ref().map_or(0, |v| v.len() as u64 * 16)
                    + decoded.colors.as_ref().map_or(0, |v| v.len() as u64 * 16)
                    + decoded.joints.as_ref().map_or(0, |v| v.len() as u64 * 8)
                    + decoded.weights.as_ref().map_or(0, |v| v.len() as u64 * 16)
                    + decoded
                        .texcoords
                        .iter()
                        .map(|v| v.len() as u64 * 8)
                        .sum::<u64>();
                if cpu_geometry.insert(physical, decoded.clone()).is_none() {
                    add_bytes(
                        &mut decode_bytes,
                        decoded_bytes,
                        self.limits.max_decode_bytes,
                        "CPU decoded resources",
                    )?;
                }

                if !cpu_hit {
                    stats.geometry_decode_bytes += decoded_bytes;
                }
                let bytes = (decoded.positions.len() as u64)
                    .checked_mul(
                        (std::mem::size_of::<Vertex>() + std::mem::size_of::<SkinVertex>()) as u64,
                    )
                    .and_then(|v| {
                        let index_bytes = if wireframe { 12 } else { 4 };
                        v.checked_add(decoded.indices.len() as u64 * index_bytes)
                    })
                    .ok_or(StaticRenderError::Budget("geometry bytes"))?;
                let center = std::array::from_fn(|i| {
                    primitive.bounds.min[i] * 0.5 + primitive.bounds.max[i] * 0.5
                });
                if !center.iter().all(|v| v.is_finite()) {
                    return Err(StaticRenderError::NonFinite);
                }
                new_geometry.insert(source_key.clone(), (decoded, center, bytes));
                bytes
            };
            if bytes > self.device.limits().max_buffer_size {
                return Err(StaticRenderError::Budget("device geometry buffer"));
            }
            if counted_geometry.insert(physical) {
                add_bytes(
                    &mut stats.geometry_bytes,
                    bytes,
                    self.limits.max_geometry_bytes,
                    "geometry bytes",
                )?;
            }
        }
        let mut live_materials: BTreeSet<_> = material_keys
            .iter()
            .filter_map(|key| key.version())
            .collect();
        live_materials.extend(self.materials.keys().filter_map(|key| key.version()));
        if let Some(pending) = self.streamed.as_ref().and_then(|v| v.prepared.as_ref()) {
            live_materials.extend(pending.material_keys.iter().filter_map(|key| key.version()));
        }
        self.retain_preparation_materials(&live_materials);
        let mut new_materials = BTreeMap::new();
        let mut material_states = BTreeMap::new();
        let mut texture_keys = BTreeSet::new();
        let mut diagnostics = Vec::new();
        for key in &material_keys {
            // A fixed material revision may contain a floating texture reference. Resolve it in
            // every new host snapshot before deciding whether its GPU binding can be reused.
            let document = key
                .version()
                .map(|v| {
                    source
                        .material(v)
                        .ok_or(StaticRenderError::Missing("material"))
                })
                .transpose()?;
            let mut cpu = self.prepare_material_cpu(key.version(), document, source)?;
            if *key == MaterialSourceKey::BuiltinGeneratedNeutral {
                cpu.uniform.color = [0.5, 0.5, 0.5, 1.];
                cpu.uniform.factors = [0., 0.6, 1., 1.];
                cpu.uniform.emission = [0., 0., 0., 1.];
            }
            if let Some(texture) = cpu.texture {
                texture_keys.insert(texture);
            }
            for texture in cpu.maps.into_iter().flatten() {
                texture_keys.insert(texture);
            }
            if let Some(diagnostic) = &cpu.diagnostic {
                diagnostics.push(diagnostic.clone());
            }
            let min_uv_sets = material_geometry[key]
                .iter()
                .map(|geometry| {
                    candidate_geometry.get(geometry).map_or_else(
                        || new_geometry[geometry].0.texcoords.len(),
                        |value| value.uv_sets,
                    )
                })
                .min();
            material_states.insert(
                *key,
                CommittedMaterialState::new(key.version(), document, cpu.clone(), min_uv_sets),
            );
            new_materials.insert(*key, cpu);
        }
        if texture_keys.len() > self.limits.max_textures {
            return Err(StaticRenderError::Budget("textures"));
        }
        let mut live_textures = texture_keys.clone();
        live_textures.extend(self.textures.keys().copied());
        if let Some(pending) = self.streamed.as_ref().and_then(|v| v.prepared.as_ref()) {
            live_textures.extend(pending.texture_keys.iter().copied());
        }
        self.retain_preparation_textures(&live_textures);
        let mut physical_textures = BTreeMap::new();
        let mut candidate_textures = BTreeMap::new();
        let mut counted_textures = BTreeSet::new();
        let mut new_textures = BTreeMap::new();
        let mut cpu_textures: BTreeMap<PhysicalKey, Arc<VerifiedTextureMips>> = BTreeMap::new();
        for key in &texture_keys {
            let texture = source
                .texture(*key)
                .ok_or(StaticRenderError::Missing("texture"))?;
            let physical = self.prepare_texture_identity(*key, texture, source)?;
            if texture.format != cell_3d::asset::PixelFormat::Rgba8Unorm {
                return Err(StaticRenderError::UnsupportedTexture {
                    texture: *key,
                    format: texture.format,
                    reason: "RGBA16F material bindings are not supported by this preview profile; HDR texture storage/upload is available independently",
                });
            }
            physical_textures.insert(*key, physical);
            let cached = self
                .textures
                .get(key)
                .filter(|old| old.key() == physical)
                .cloned()
                .or_else(|| self.texture_pool.peek(physical));
            let bytes = if let Some(old) = cached {
                if old.format != texture.format {
                    return Err(StaticRenderError::UnsupportedTexture {
                        texture: *key,
                        format: texture.format,
                        reason: "cached texture format differs from the qualified source",
                    });
                }
                candidate_textures.insert(*key, old.clone());

                if self
                    .textures
                    .get(key)
                    .is_some_and(|old| old.key() == physical)
                {
                    stats.texture_cache_hits += 1;
                }
                old.bytes
            } else {
                let (mips, cpu_hit) = if let Some(prepared) = cpu_textures.get(&physical) {
                    stats.texture_cpu_cache_hits += 1;
                    (prepared.clone(), true)
                } else if let Some(prepared) = source.decoded_mips(*key) {
                    if prepared.fingerprint() != texture.mip_fingerprint()? {
                        return Err(StaticRenderError::Missing("shared decoded mip identity"));
                    }
                    stats.texture_cpu_cache_hits += 1;
                    (prepared, true)
                } else {
                    if require_prepared {
                        return Err(StaticRenderError::Missing("streamed decoded mips"));
                    }
                    (
                        Arc::new(texture.decode_verified_mips(
                            self.limits.max_decode_bytes - decode_bytes,
                            |b| source.block(b),
                        )?),
                        false,
                    )
                };
                if mips[0].width > self.device.limits().max_texture_dimension_2d
                    || mips[0].height > self.device.limits().max_texture_dimension_2d
                {
                    return Err(StaticRenderError::Budget("device texture dimensions"));
                }
                let bytes = mips.iter().map(|m| m.bytes().len() as u64).sum();
                if cpu_textures.insert(physical, mips.clone()).is_none() {
                    add_bytes(
                        &mut decode_bytes,
                        bytes,
                        self.limits.max_decode_bytes,
                        "CPU decoded resources",
                    )?;
                }

                if !cpu_hit {
                    stats.texture_decode_bytes += bytes;
                }
                new_textures.insert(*key, mips);
                bytes
            };
            if counted_textures.insert(physical) {
                add_bytes(
                    &mut stats.texture_bytes,
                    bytes,
                    self.limits.max_texture_bytes,
                    "texture bytes",
                )?;
            }
        }
        for (draw, key) in &draws {
            let requested_uv_sets = &new_materials[key].uv_sets;
            let uv_sets = if let Some(old) = candidate_geometry.get(&draw.geometry) {
                old.uv_sets
            } else {
                new_geometry[&draw.geometry].0.texcoords.len()
            };
            if requested_uv_sets.iter().flatten().any(|&uv| uv >= uv_sets) {
                return Err(StaticRenderError::Missing("material UV set in primitive"));
            }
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
            let textures = versions.map(|version| {
                version.map_or_else(
                    || self.builtins.key(),
                    |version| physical_textures[&version],
                )
            });
            let samplers = std::array::from_fn(|index| {
                let mips = versions[index].map_or(1, |version| {
                    candidate_textures
                        .get(&version)
                        .map_or_else(|| new_textures[&version].len() as u32, |value| value.mips)
                });
                sampler_signature(specs[index], mips).0
            });
            physical_materials.insert(
                *key,
                self.prepare_material_signature(
                    key.version(),
                    key.version().and_then(|v| source.material(v)),
                    cpu,
                    textures,
                    samplers,
                ),
            );
        }
        Ok(PreparedUpdate {
            mode: PreparedUpdateMode::Full,
            material_states,
            model_owners,
            stats,
            draws,
            lines: Vec::new(),
            geometry_keys,
            material_keys,
            texture_keys,
            physical_geometry,
            candidate_geometry,
            new_geometry,
            new_materials,
            physical_materials,
            physical_textures,
            candidate_textures,
            new_textures,
            lights: lights.to_vec(),
            diagnostics,
            demand: source.resource_demand(),
        })
    }
    pub(super) fn commit_update(&mut self, prepared: PreparedUpdate) -> Result<(), StaticRenderError> {
        let PreparedUpdate {
            mode,
            material_states,
            model_owners: _,
            mut stats,
            draws,
            lines,
            geometry_keys,
            material_keys,
            texture_keys,
            physical_geometry,
            candidate_geometry,
            mut new_geometry,
            mut new_materials,
            physical_materials,
            physical_textures,
            candidate_textures,
            mut new_textures,
            lights,
            diagnostics,
            demand,
        } = prepared;
        let next_generation = next_committed_generation(self.stats.update_generation)?;
        if let PreparedUpdateMode::Materials(owner) = &mode {
            self.check_material_owner(owner)?;
        }
        let materials_only = matches!(mode, PreparedUpdateMode::Materials(_));
        let resources = self.resources.clone();
        let transaction = resources.allocation_transaction();
        // Queued texture writes are flushed in one tracked upload submission below. All formal
        // submissions share this gate, so no other submit can consume this checked slot.
        let mut upload_pins = transaction.new_upload_frame()?;
        if texture_keys.len() > resources.budget().limits().max_frame_pins {
            return Err(ResourceBudgetError::LimitExceeded("texture upload pins").into());
        }
        let mut requests = BTreeMap::new();
        for key in &geometry_keys {
            let bytes = candidate_geometry
                .get(key)
                .map_or_else(|| new_geometry[key].2, |v| v.bytes);
            requests.insert(
                physical_geometry[key],
                ResourceInfo {
                    class: ResourceClass::Geometry,
                    bytes,
                },
            );
        }
        for key in &texture_keys {
            let bytes = candidate_textures.get(key).map_or_else(
                || {
                    new_textures[key]
                        .iter()
                        .map(|m| m.bytes().len() as u64)
                        .sum()
                },
                |v| v.bytes,
            );
            requests.insert(
                physical_textures[key],
                ResourceInfo {
                    class: ResourceClass::Texture,
                    bytes,
                },
            );
        }
        for key in &material_keys {
            let allocation = physical_materials[key];
            requests.insert(
                allocation,
                ResourceInfo {
                    class: ResourceClass::Material,
                    bytes: std::mem::size_of::<MaterialUniform>() as u64,
                },
            );
        }
        let mut palette_allocations: BTreeMap<PaletteKey, Vec<(PaletteValues, PhysicalKey)>> =
            BTreeMap::new();
        for (draw, _) in &draws {
            if let Some(values) = &draw.skin_palette {
                let key = palette_key(draw, values);
                let variants = palette_allocations.entry(key.clone()).or_default();
                if variants
                    .iter()
                    .any(|(old, _)| old.as_ref() == values.as_ref())
                {
                    continue;
                }
                let previous = self.skin_palettes.get(&key).and_then(|variants| {
                    variants
                        .iter()
                        .find(|(old, _)| old.as_ref() == values.as_ref())
                });
                let allocation = previous
                    .and_then(|(_, palette)| palette.allocation.as_ref())
                    .map_or_else(palette_allocation_key, ResourceLease::key);
                requests.insert(
                    allocation,
                    ResourceInfo {
                        class: ResourceClass::Instance,
                        bytes: SKIN_PALETTE_BYTES,
                    },
                );
                variants.push((values.clone(), allocation));
            }
        }
        let mut sampler_specs = BTreeMap::new();
        for cpu in new_materials.values() {
            for (spec, texture) in std::iter::once((cpu.sampler, cpu.texture))
                .chain(cpu.map_samplers.into_iter().zip(cpu.maps))
            {
                let mips = texture.map_or(1, |key| {
                    candidate_textures
                        .get(&key)
                        .map_or_else(|| new_textures[&key].len() as u32, |v| v.mips)
                });
                let (key, spec, lod) = sampler_signature(spec, mips);
                requests.insert(key, super::super::auxiliary::info(0));
                sampler_specs.insert(key, (spec, lod));
            }
        }
        let mut reservations = reserve_candidate(
            resources.budget(),
            &self.consumer,
            &self.geometry_pool,
            &self.texture_pool,
            &self.material_pool,
            &requests,
        )?;
        let mut resource_leases = Vec::new();
        let mut samplers = BTreeMap::new();
        let mut dependency_leases = BTreeMap::new();
        for (key, (spec, lod)) in sampler_specs {
            let reservation = reservations.remove(&key).unwrap();
            let sampler = self
                .auxiliary
                .samplers
                .acquire_reserved::<StaticRenderError, _>(reservation, || {
                    Ok(create_sampler(&self.device, spec, lod))
                })?;
            dependency_leases.insert(key, sampler.lease);
            samplers.insert(key, sampler.resource);
        }
        let mut geometries = BTreeMap::new();
        for key in geometry_keys {
            let physical = physical_geometry[&key];
            let reservation = take_reservation(
                &mut reservations,
                resources.budget(),
                &self.consumer,
                physical,
                requests[&physical],
            )?;
            let acquired = self.geometry_pool.acquire_reserved(
                reservation,
                || -> Result<Geometry, StaticRenderError> {
                    let (decoded, center, bytes) = new_geometry
                        .remove(&key)
                        .ok_or(StaticRenderError::Missing("prepared shared geometry"))?;
                    debug_assert!(
                        !has_wire_indices(physical),
                        "wire index buffers upload through the stream"
                    );
                    Ok(upload_geometry(&self.device, &decoded, center, bytes))
                },
            )?;
            if acquired.created {
                stats.geometry_upload_bytes += acquired.resource.bytes;
            } else {
                stats.shared_geometry_hits += 1;
            }
            resource_leases.push(acquired.lease);
            geometries.insert(key, acquired.resource);
        }
        let mut textures = BTreeMap::new();
        let mut uploaded = false;
        for key in texture_keys {
            let physical = physical_textures[&key];
            let reservation = take_reservation(
                &mut reservations,
                resources.budget(),
                &self.consumer,
                physical,
                requests[&physical],
            )?;
            let acquired = self.texture_pool.acquire_reserved(
                reservation,
                || -> Result<Texture, StaticRenderError> {
                    let mips = new_textures
                        .remove(&key)
                        .ok_or(StaticRenderError::Missing("prepared shared texture"))?;
                    Ok(upload_texture(
                        &self.device,
                        &self.queue,
                        mips.iter().map(AsRef::as_ref),
                    ))
                },
            )?;
            if acquired.created {
                stats.texture_upload_bytes += acquired.resource.bytes;
                upload_pins.retain_resource(&acquired.lease)?;
                uploaded = true;
            } else {
                stats.shared_texture_hits += 1;
            }
            dependency_leases.insert(physical, acquired.lease);
            textures.insert(key, acquired.resource);
        }
        let mut materials = BTreeMap::new();
        let mut material_resources: BTreeMap<
            PhysicalKey,
            (Arc<SharedGpuResource<MaterialGpu>>, ResourceLease),
        > = BTreeMap::new();
        for key in material_keys {
            let cpu = new_materials.remove(&key).unwrap();
            let physical = physical_materials[&key];
            let (gpu, allocation) = if let Some((gpu, allocation)) =
                material_resources.get(&physical)
            {
                stats.shared_material_hits += 1;
                (gpu.clone(), allocation.clone())
            } else {
                let reservation = take_reservation(
                    &mut reservations,
                    resources.budget(),
                    &self.consumer,
                    physical,
                    requests[&physical],
                )?;
                let texture = cpu
                    .texture
                    .map(|key| &**textures[&key])
                    .unwrap_or(&self.builtins.white);
                let maps = std::array::from_fn(|index| {
                    cpu.maps[index]
                        .map(|key| &**textures[&key])
                        .unwrap_or(&self.builtins.white)
                });
                let retained_textures = std::iter::once(cpu.texture)
                    .chain(cpu.maps)
                    .flatten()
                    .map(|version| textures[&version].clone())
                    .collect();
                let retained_samplers = std::iter::once((cpu.sampler, cpu.texture))
                    .chain(cpu.map_samplers.into_iter().zip(cpu.maps))
                    .map(|(spec, version)| {
                        let mips = version.map_or(1, |version| {
                            textures.get(&version).map_or(1, |texture| texture.mips)
                        });
                        samplers[&sampler_signature(spec, mips).0].clone()
                    })
                    .collect();
                let builtin = self.builtins.clone();
                let acquired = self.material_pool.acquire_reserved(reservation, || {
                    cpu.upload(
                        &self.device,
                        &self.material_layout,
                        &samplers,
                        texture,
                        maps,
                        MaterialRetention {
                            builtin,
                            textures: retained_textures,
                            samplers: retained_samplers,
                        },
                    )
                })?;
                if acquired.created {
                    stats.material_upload_bytes += std::mem::size_of::<MaterialUniform>() as u64;
                } else {
                    stats.shared_material_hits += 1;
                }
                let pair = (acquired.resource, acquired.lease);
                material_resources.insert(physical, pair.clone());
                pair
            };
            materials.insert(
                key,
                Arc::new(Material {
                    gpu,
                    blend: cpu.blend,
                    mask: cpu.uniform.params[3] == 1.,
                    transmission: cpu.transmission,
                    solid_transmission: cpu.solid_transmission,
                    double_sided: cpu.double_sided,
                    allocation,
                    dependencies: std::iter::once((cpu.sampler, cpu.texture))
                        .chain(cpu.map_samplers.into_iter().zip(cpu.maps))
                        .flat_map(|(spec, version)| {
                            let mips = version.map_or(1, |version| textures[&version].mips);
                            let sampler = sampler_signature(spec, mips).0;
                            std::iter::once(sampler).chain(version.map(|v| physical_textures[&v]))
                        })
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .map(|key| dependency_leases[&key].clone())
                        .collect(),
                }),
            );
        }
        if uploaded {
            let commands = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("render.static.resource.upload"),
                })
                .finish();
            transaction.submit_tracked(commands, upload_pins)?;
        }
        // Retain only the current accepted pose set, never every animation frame seen so far.
        let mut palette_cache = PaletteCache::new();
        let draws = draws
            .into_iter()
            .map(|(draw, material)| {
                let palette = if let Some(values) = &draw.skin_palette {
                    let key = palette_key(&draw, values);
                    let variants = palette_cache.entry(key.clone()).or_default();
                    if let Some((_, palette)) = variants
                        .iter()
                        .find(|(saved, _)| saved.as_ref() == values.as_ref())
                    {
                        palette.clone()
                    } else {
                        let previous = self.skin_palettes.get(&key).and_then(|variants| {
                            variants
                                .iter()
                                .find(|(saved, _)| saved.as_ref() == values.as_ref())
                        });
                        let palette = if let Some((_, palette)) = previous {
                            let allocation = palette
                                .allocation
                                .as_ref()
                                .expect("managed dynamic palette")
                                .key();
                            if let Some(reservation) = reservations.remove(&allocation) {
                                drop(reservation.commit()?);
                            }
                            palette.clone()
                        } else {
                            stats.skin_palette_allocations += 1;
                            stats.skin_palette_upload_bytes += SKIN_PALETTE_BYTES;
                            let allocation = palette_allocations[&key]
                                .iter()
                                .find(|(old, _)| old.as_ref() == values.as_ref())
                                .unwrap()
                                .1;
                            let reservation =
                                reservations.remove(&allocation).expect("admitted palette");
                            Arc::new(upload_managed_skin_palette(
                                &self.device,
                                &self.skin_layout,
                                values,
                                reservation,
                            )?)
                        };
                        variants.push((values.clone(), palette.clone()));
                        palette
                    }
                } else {
                    self.identity_skin.clone()
                };
                Ok((draw, material, palette))
            })
            .collect::<Result<Vec<_>, StaticRenderError>>()?;
        if materials_only {
            self.install_material_states(material_states, &physical_textures);
            for (key, material) in materials {
                self.materials.insert(key, material);
            }
            for (key, texture) in textures {
                if self.texture_users.contains_key(&key) {
                    self.textures.insert(key, texture);
                }
            }

            // The old accepted geometry, draw/skin arrays, lights, lines and their leases stay intact.
        } else {
            self.resource_leases = resource_leases;
            self.geometries = geometries;
            self.materials = materials;
            self.textures = textures;
            self.draws = draws;
            self.dynamic_ui_materials.clear();
            self.dynamic_ui_draw_map.clear();
            self.skin_palettes = palette_cache;
            self.lights = lights.to_vec();
            self.lines = lines;
            self.material_states.clear();
            self.diagnostics.clear();
            self.diagnostic_keys.clear();
            self.diagnostic_slots.clear();
            self.material_source_slots.clear();
            self.texture_users.clear();
            self.texture_physical_users.clear();
            self.install_material_states(material_states, &physical_textures);
            debug_assert_eq!(self.diagnostics.len(), diagnostics.len());
        }
        stats.geometries = self.geometries.len();
        stats.materials = self.materials.len();
        stats.textures = self.textures.len();
        stats.update_generation = next_generation;
        self.stats = stats;
        self.prepared_demand = demand;
        Ok(())
    }
}
