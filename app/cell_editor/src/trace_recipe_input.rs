//! Pure CPU Trace derivation from an already sealed Recipe input.
//! No IO, Session, permission grant, GPU submission or author/history mutation.
use crate::render_recipe_input::{FrozenRecipeInput, RecipeEnvironmentProvenance};
use asset_preview::model_lighting::ModelEnvironment;
use cell_3d::{
    asset::*,
    projection::{PrimitiveKey, ResourceVersion},
    render_recipe::{RecipeOutput, RecipeStage},
};
use render::{
    pathtrace::{
        environment_texture::{
            EnvironmentTextureParams, EnvironmentTextureResidency, environment_from_texture,
            estimate_environment_texture,
        },
        input::{TraceCamera, TraceEnvironment, TraceResult},
        model_bridge::{
            ConfiguredModelTraceInput, ModelTraceBridgeOptions,
            estimate_texture_descriptor_scratch, model_trace_lights,
            plan_model_trace_recipe_input_with_admission, project_model_preview_stage_bounds,
        },
        model_stage::{estimate_model_preview_stage, stage_parameter_copy_upper_bytes},
        prepare::{PreparedScene, estimate_preparation_preflight_bytes},
        recipe_input::{camera_at, trace_settings_at},
        recipe_lighting::{author_lighting_copy_upper_bytes, estimate_recipe_lighting},
        recipe_plan::RecipeRenderPlan,
        tracer::TraceSettings,
    },
    three_d::{SceneRenderSource, SourceModelOwner},
};
use scene_editor::{AssetResourceSnapshot, resource_cache::ManagedCacheScope};
use std::{mem::size_of, sync::Arc};
pub(crate) const MAX_MANAGED_CPU: u64 = 512 * 1024 * 1024;
#[derive(Clone, Copy, Debug)]
pub struct TraceRecipeBudget {
    pub max_managed_cpu_bytes: u64,
    /// Old Trace inputs, PreparedScene/job CPU owners not already counted in the
    /// sealed source's source+old-Raster layout. Caller supplies actual overlap.
    pub additional_old_trace_bytes: u64,
    /// Host-owned managed layout reserved across Trace preparation and later phases.
    /// This is not author data or a complete allocator/lifetime permit.
    pub reserved_managed_owner_bytes: u64,
}
impl Default for TraceRecipeBudget {
    fn default() -> Self {
        Self {
            max_managed_cpu_bytes: MAX_MANAGED_CPU,
            additional_old_trace_bytes: 0,
            reserved_managed_owner_bytes: 0,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TraceRecipeStatistics {
    pub source_layout_upper_bytes: u64,
    pub additional_original_source_upper_bytes: u64,
    pub additional_old_trace_bytes: u64,
    pub reserved_managed_owner_bytes: u64,
    pub model_projection_peak_bytes: u64,
    pub model_copy_peak_bytes: u64,
    pub recipe_parameters_upper_bytes: u64,
    pub lighting_composition_peak_bytes: u64,
    pub stage_composition_peak_bytes: u64,
    pub environment_descriptor_peak_bytes: u64,
    pub environment_decode_peak_bytes: u64,
    pub configured_input_retained_bytes: u64,
    pub prepared_retained_bytes: u64,
    pub preparation_preflight_peak_bytes: u64,
    pub preparation_peak_bytes: u64,
    pub managed_peak_bytes: u64,
    pub reused_phase_base: bool,
}
struct PhaseBase {
    model_environment_digest: Option<[u8; 32]>,
    original: Arc<FrozenRecipeInput>,
    configured: Arc<ConfiguredModelTraceInput>,
    prepared: Arc<PreparedScene>,
    source_origin: [f64; 3],
    prepared_origin: [f64; 3],
    input_bytes: u64,
    prepared_bytes: u64,
    // Last: configured/prepared/original allocations retire before the shared charge.
    _managed_scope: Option<ManagedCacheScope>,
}
/// Derived rendering input, never current-author qualification or job completion.
pub struct TraceRecipeInput {
    source: Arc<FrozenRecipeInput>,
    base: Arc<PhaseBase>,
    camera: TraceCamera,
    settings: TraceSettings,
    output: RecipeOutput,
    statistics: TraceRecipeStatistics,
    budget: TraceRecipeBudget,
    plan: Arc<RecipeRenderPlan>,
    // A source or phase field can drop before later fields; retain the same
    // opaque scope through the entire wrapper's own synchronous destruction.
    _managed_scope: Option<ManagedCacheScope>,
}
impl TraceRecipeInput {
    pub fn source(&self) -> &Arc<FrozenRecipeInput> {
        &self.source
    }
    pub fn configured(&self) -> &Arc<ConfiguredModelTraceInput> {
        &self.base.configured
    }
    pub(crate) fn can_derive_runtime_config(
        &self,
        source: &FrozenRecipeInput,
    ) -> TraceResult<bool> {
        if !self.plan.is_controlled() {
            return Ok(true);
        }
        // A changed variable composition must build cold. This avoids even a
        // parameters Vec clone on the old fixed-profile eligibility probe.
        if !matches!(
            source.definition().settings.stage,
            cell_3d::render_recipe::RecipeStage::None
        ) || !matches!(
            source.definition().settings.lighting,
            cell_3d::render_recipe::RecipeLighting::Source
                | cell_3d::render_recipe::RecipeLighting::None
        ) {
            return Ok(false);
        }
        let parameters = source.definition().settings.parameters();
        let camera = camera_at(
            &parameters,
            self.base.source_origin,
            self.base.prepared_origin,
        )?;
        let settings = trace_settings_at(
            &parameters,
            self.base.source_origin,
            self.base.prepared_origin,
        )?;
        Ok(self.plan.matches_config(
            camera,
            settings,
            (parameters.output.size[0], parameters.output.size[1]),
            parameters.output.samples_per_pixel,
        ) && parameters.output.batch_pixels == 4096)
    }
    pub fn render_plan(&self) -> &Arc<RecipeRenderPlan> {
        &self.plan
    }
    pub fn prepared(&self) -> &Arc<PreparedScene> {
        &self.base.prepared
    }
    pub fn camera(&self) -> TraceCamera {
        self.camera
    }
    pub fn settings(&self) -> TraceSettings {
        self.settings
    }
    pub fn output(&self) -> &RecipeOutput {
        &self.output
    }
    pub fn source_origin(&self) -> [f64; 3] {
        self.base.source_origin
    }
    pub fn prepared_origin(&self) -> [f64; 3] {
        self.base.prepared_origin
    }
    pub fn statistics(&self) -> TraceRecipeStatistics {
        self.statistics
    }
    /// Handoff from this exact private factory result. The key binds source
    /// identity only; Host installation still checks lease/options/generation,
    /// candidate kind and current authority. No scene copy, hashing or prepare.
    pub fn preview_data(
        self: &Arc<Self>,
        key: asset_preview::render_recipe_data::RecipePreviewKey,
    ) -> TraceResult<Arc<asset_preview::trace_recipe_data::TraceRecipePreviewData>> {
        use asset_preview::{
            render_recipe_data::RecipePreviewEnvironmentKey,
            trace_recipe_data::{
                TraceRecipeHostInput, TraceRecipeKeepalive, TraceRecipePreviewData,
            },
        };
        let author = self.source.author_key();
        if key.version.project != author.project
            || key.version.asset != author.asset
            || key.version.project_revision != author.project_revision
            || key.version.author_revision != author.author_revision
            || key.baseline.author_cursor != author.author_cursor
            || key.baseline.saved_revision != author.saved_revision
            || key.baseline.dirty != author.dirty
            || key.baseline.content_hash != author.content_hash
            || key.model != self.source.model().root
        {
            return Err("Trace preview key differs from factory author/model identity".into());
        }
        let environment_matches = if let Some(digest) = self.base.model_environment_digest {
            key.environment == RecipePreviewEnvironmentKey::ModelViewport(digest)
        } else {
            match (&key.environment, self.source.environment_provenance()) {
                (RecipePreviewEnvironmentKey::Black, RecipeEnvironmentProvenance::Black)
                | (
                    RecipePreviewEnvironmentKey::BuiltinNeutral,
                    RecipeEnvironmentProvenance::BuiltinNeutral,
                ) => true,
                (
                    RecipePreviewEnvironmentKey::Texture {
                        version: a,
                        content_hash: b,
                        mip_fingerprint: c,
                    },
                    RecipeEnvironmentProvenance::Texture {
                        version: x,
                        content_hash: y,
                        mip_fingerprint: z,
                    },
                ) => a == x && b == y && c == z,
                _ => false,
            }
        };
        if !environment_matches {
            return Err("Trace preview key differs from factory environment provenance".into());
        }
        // New DTO/control layout belongs to this admission too. Other retained
        // old DTOs remain the caller's additional_old_trace_bytes responsibility.
        let s = self.statistics;
        let current = add(
            add(
                add(
                    add(
                        s.source_layout_upper_bytes,
                        s.additional_original_source_upper_bytes,
                    )?,
                    add(s.additional_old_trace_bytes, s.reserved_managed_owner_bytes)?,
                )?,
                wrapper_bytes()?,
            )?,
            add(s.configured_input_retained_bytes, s.prepared_retained_bytes)?,
        )?;
        let dto = add(
            bytes(size_of::<TraceRecipePreviewData>())?,
            4 * bytes(size_of::<usize>())?,
        )?;
        let upper = add(current, dto)?.max(s.managed_peak_bytes);
        if upper > self.budget.max_managed_cpu_bytes {
            return Err("Trace preview handoff total managed CPU budget exceeded".into());
        }
        if let Some(scope) = self.source.managed_scope() {
            let fixed = scope
                .snapshot()
                .map_err(|e| e.to_string())?
                .control_reserve_bytes;
            scope
                .grow_cover(
                    upper
                        .checked_sub(fixed)
                        .ok_or("Trace preview managed domain control omitted")?,
                )
                .map_err(|e| e.to_string())?;
        }
        let keepalive: TraceRecipeKeepalive = self.clone();
        TraceRecipePreviewData::new_from_host(
            TraceRecipeHostInput {
                key,
                definition: self.source.definition_owner().clone(),
                configured: self.base.configured.clone(),
                prepared: self.base.prepared.clone(),
                render_plan: Some(self.plan.clone()),
                source_origin: self.base.source_origin,
                prepared_origin: self.base.prepared_origin,
                camera: self.camera,
                settings: self.settings,
                output: self.output.clone(),
                retained_cpu_upper_bytes: upper,
                additional_old_trace_cpu_bytes: self.budget.additional_old_trace_bytes,
            },
            keepalive,
        )
        .map(Arc::new)
    }
}
fn add(a: u64, b: u64) -> TraceResult<u64> {
    a.checked_add(b)
        .ok_or("Trace Recipe layout overflow".into())
}
fn bytes(n: usize) -> TraceResult<u64> {
    u64::try_from(n).map_err(|_| "Trace Recipe layout conversion overflow".into())
}
fn limit(n: u64) -> TraceResult<usize> {
    usize::try_from(n).map_err(|_| "Trace Recipe layout does not fit platform".into())
}
fn checkpoint(cancelled: &dyn Fn() -> bool) -> TraceResult<()> {
    if cancelled() {
        Err("Trace Recipe input cancelled".into())
    } else {
        Ok(())
    }
}
fn validate_budget(b: TraceRecipeBudget) -> TraceResult<()> {
    if b.max_managed_cpu_bytes == 0
        || b.max_managed_cpu_bytes > MAX_MANAGED_CPU
        || b.reserved_managed_owner_bytes > b.max_managed_cpu_bytes
    {
        Err("Trace Recipe CPU budget exceeds 512 MiB profile".into())
    } else {
        Ok(())
    }
}
fn admit(
    base: u64,
    extra: u64,
    b: TraceRecipeBudget,
    stats: &mut TraceRecipeStatistics,
    managed: Option<&ManagedCacheScope>,
) -> TraceResult<u64> {
    let total = add(base, extra)?;
    if total > b.max_managed_cpu_bytes {
        #[cfg(test)]
        eprintln!(
            "Trace admission rejected: base={base} extra={extra} total={total} limit={} stats={stats:?}",
            b.max_managed_cpu_bytes
        );
        return Err(format!(
            "Trace Recipe total managed CPU budget exceeded: requested {total} bytes (base {base}, additional {extra}), limit {} bytes",
            b.max_managed_cpu_bytes
        ));
    }
    if let Some(scope) = managed {
        let snapshot = scope.snapshot().map_err(|e| e.to_string())?;
        if snapshot.peak_reserved_bytes > b.max_managed_cpu_bytes {
            return Err("Trace Recipe existing managed scope exceeds caller CPU budget".into());
        }
        let control = snapshot.control_reserve_bytes;
        let amount = total
            .checked_sub(control)
            .ok_or("Trace Recipe managed domain control was not included in factory budget")?;
        scope.grow_cover(amount).map_err(|e| e.to_string())?;
        stats.managed_peak_bytes = stats.managed_peak_bytes.max(
            scope
                .snapshot()
                .map_err(|e| e.to_string())?
                .peak_reserved_bytes,
        );
    }
    stats.managed_peak_bytes = stats.managed_peak_bytes.max(total);
    Ok(total)
}
fn wrapper_bytes() -> TraceResult<u64> {
    // Direct wrapper layouts plus conservative Arc control/alignment headers.
    add(
        bytes(
            size_of::<TraceRecipeInput>()
                + size_of::<PhaseBase>()
                + size_of::<ConfiguredModelTraceInput>()
                + size_of::<PreparedScene>()
                + size_of::<RecipeRenderPlan>(),
        )?,
        5 * 4 * bytes(size_of::<usize>())?,
    )
}
fn admit_preparation_preflight(
    scene: &render::pathtrace::input::TraceScene,
    configured_base: u64,
    budget: TraceRecipeBudget,
    stats: &mut TraceRecipeStatistics,
    cancelled: &dyn Fn() -> bool,
    managed: Option<&ManagedCacheScope>,
) -> TraceResult<()> {
    checkpoint(cancelled)?;
    let preflight = bytes(estimate_preparation_preflight_bytes(scene, cancelled)?)?;
    stats.preparation_preflight_peak_bytes =
        admit(configured_base, preflight, budget, stats, managed)?;
    checkpoint(cancelled)
}
struct SnapshotSource<'a>(&'a AssetResourceSnapshot);
impl SceneRenderSource for SnapshotSource<'_> {
    fn model_owner(&self, v: ResourceVersion) -> Option<SourceModelOwner> {
        self.0.models.get(&v).cloned().map(SourceModelOwner::Plain)
    }
    fn decoded_primitive(&self, k: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
        self.0.prepared.primitive(k, self.0.models.get(&k.model)?)
    }
    fn decoded_mips(&self, v: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
        self.0.prepared.mips(v, self.0.textures.get(&v)?)
    }
    fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
        self.0.demand
    }
    fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
        let version = r
            .revision
            .map(|revision| ResourceVersion {
                asset: r.asset,
                revision,
            })
            .or_else(|| self.0.current_versions.get(&r.asset).copied())?;
        (self.0.models.contains_key(&version)
            || self.0.materials.contains_key(&version)
            || self.0.textures.contains_key(&version))
        .then_some(version)
    }
    fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
        self.0.models.get(&v).map(AsRef::as_ref)
    }
    fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
        self.0.materials.get(&v).map(AsRef::as_ref)
    }
    fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
        self.0.textures.get(&v).map(AsRef::as_ref)
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        None
    }
}
fn source_identity(source: &FrozenRecipeInput) -> TraceResult<()> {
    let model = source.model();
    let key = source.author_key();
    let cell_3d::render_recipe::RecipeSource::Model { model: reference } =
        &source.definition().source
    else {
        return Err("Unsupported Trace Recipe without a bound Model source".into());
    };
    if model.kind != db::AssetKind::Model
        || model.project != key.project
        || model.project_revision != key.project_revision
        || reference.asset != model.root.asset
        || reference.revision.is_some_and(|p| p != model.root.revision)
        || !source.published_sources().contains_key(&model.root)
    {
        return Err("Trace Recipe source expression does not match frozen Model root".into());
    }
    match (
        &source.definition().environment,
        source.environment_provenance(),
    ) {
        (cell_3d::render_recipe::RecipeEnvironment::None, RecipeEnvironmentProvenance::Black) => {}
        (
            cell_3d::render_recipe::RecipeEnvironment::Builtin {
                profile: cell_3d::render_recipe::RecipeBuiltinEnvironment::NeutralStudio,
            },
            RecipeEnvironmentProvenance::BuiltinNeutral,
        ) => {}
        (
            cell_3d::render_recipe::RecipeEnvironment::Texture { texture, .. },
            RecipeEnvironmentProvenance::Texture {
                version,
                content_hash,
                ..
            },
        ) if texture.asset == version.asset
            && texture.revision.is_none_or(|pin| pin == version.revision)
            && source.published_sources().get(version) == Some(content_hash) => {}
        _ => {
            return Err(
                "Trace Recipe environment expression differs from frozen provenance".into(),
            );
        }
    }
    Ok(())
}
fn environment(
    source: &FrozenRecipeInput,
    base: u64,
    budget: TraceRecipeBudget,
    stats: &mut TraceRecipeStatistics,
    cancelled: &dyn Fn() -> bool,
    managed: Option<&ManagedCacheScope>,
) -> TraceResult<TraceEnvironment> {
    checkpoint(cancelled)?;
    match source.environment_provenance() {
        RecipeEnvironmentProvenance::Black | RecipeEnvironmentProvenance::BuiltinNeutral => {
            let color = if matches!(
                source.environment_provenance(),
                RecipeEnvironmentProvenance::Black
            ) {
                [0.; 3]
            } else {
                cell_3d::render_recipe::RecipeBuiltinEnvironment::NeutralStudio.constant_radiance()
            };
            admit(
                base,
                bytes(size_of::<TraceEnvironment>() + size_of::<[f32; 3]>())?,
                budget,
                stats,
                managed,
            )?;
            let pixels = render::pathtrace::input_layout::reserve(1)?;
            let mut environment = TraceEnvironment {
                width: 1,
                height: 1,
                pixels,
                intensity: 1.,
                rotation: 0.,
            };
            environment.pixels.push(color);
            Ok(environment)
        }
        RecipeEnvironmentProvenance::Texture {
            version,
            mip_fingerprint,
            ..
        } => {
            let snapshot = source
                .environment_snapshot()
                .ok_or("Trace Recipe HDR snapshot missing")?;
            if snapshot.kind != db::AssetKind::Texture
                || snapshot.root != *version
                || snapshot.project != source.author_key().project
                || snapshot.project_revision != source.author_key().project_revision
            {
                return Err("Trace Recipe exact HDR snapshot identity differs".into());
            }
            let texture = snapshot
                .textures
                .get(version)
                .ok_or("Trace Recipe HDR descriptor missing")?;
            checkpoint(cancelled)?;
            let scratch = bytes(estimate_texture_descriptor_scratch(texture, cancelled)?)?;
            stats.environment_descriptor_peak_bytes = admit(base, scratch, budget, stats, managed)?;
            checkpoint(cancelled)?;
            let proof = snapshot
                .prepared
                .mips(*version, texture)
                .ok_or("Unsupported Trace Recipe HDR without sealed canonical mips")?;
            if proof.fingerprint() != *mip_fingerprint {
                return Err("Trace Recipe HDR provenance/mip fingerprint differs".into());
            }
            // Public source statistics cannot prove that this particular proof
            // capacity was counted: conservatively count it again, never subtract.
            let residency = EnvironmentTextureResidency {
                additional_host_bytes: base,
            };
            checkpoint(cancelled)?;
            let forecast = estimate_environment_texture(
                &proof,
                EnvironmentTextureParams::default(),
                residency,
            )?;
            if forecast.managed_peak_bytes > budget.max_managed_cpu_bytes {
                return Err("Trace Recipe HDR total managed CPU budget exceeded".into());
            }
            stats.environment_decode_peak_bytes =
                admit(0, forecast.managed_peak_bytes, budget, stats, managed)?;
            checkpoint(cancelled)?;
            environment_from_texture(
                &proof,
                EnvironmentTextureParams::default(),
                residency,
                forecast.managed_peak_bytes,
                cancelled,
            )
        }
    }
}
/// Cold, pure factory. Source+old Raster is counted as a whole upper bound, not
/// remaining allowance. Current authority and installation leases stay Host-owned.
pub fn build_trace_recipe_input(
    source: Arc<FrozenRecipeInput>,
    budget: TraceRecipeBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceRecipeInput> {
    build_input(source, budget, cancelled, false, None)
}
pub fn build_model_trace_preview_input(
    source: Arc<FrozenRecipeInput>,
    environment: Option<&ModelEnvironment>,
    budget: TraceRecipeBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceRecipeInput> {
    build_input(source, budget, cancelled, true, environment)
}
fn build_input(
    source: Arc<FrozenRecipeInput>,
    budget: TraceRecipeBudget,
    cancelled: &dyn Fn() -> bool,
    interactive: bool,
    model_environment: Option<&ModelEnvironment>,
) -> TraceResult<TraceRecipeInput> {
    checkpoint(cancelled)?;
    validate_budget(budget)?;
    let managed_scope = source.managed_scope().cloned();
    let managed = managed_scope.as_ref();
    let source_bytes = source.statistics().retained_layout_upper_bytes;
    let mut stats = TraceRecipeStatistics {
        source_layout_upper_bytes: source_bytes,
        additional_old_trace_bytes: budget.additional_old_trace_bytes,
        reserved_managed_owner_bytes: budget.reserved_managed_owner_bytes,
        ..Default::default()
    };
    let base_bytes = add(
        add(
            add(source_bytes, budget.additional_old_trace_bytes)?,
            budget.reserved_managed_owner_bytes,
        )?,
        wrapper_bytes()?,
    )?;
    admit(base_bytes, 0, budget, &mut stats, managed)?;
    checkpoint(cancelled)?;
    source_identity(&source)?;
    let definition = source.definition();
    let stage = match &definition.settings.stage {
        RecipeStage::None => None,
        RecipeStage::Parts { recipe } if interactive => Some(recipe),
        _ => return Err("Unsupported Trace Recipe Stage/lighting composition".into()),
    };
    // Bound variable parameters before validation or parameters() clones their Vecs.
    if !matches!(
        definition.settings.lighting,
        cell_3d::render_recipe::RecipeLighting::Source
            | cell_3d::render_recipe::RecipeLighting::None
            | cell_3d::render_recipe::RecipeLighting::Lights { .. }
    ) {
        return Err("Unsupported Trace Recipe Stage/lighting composition".into());
    }
    stats.recipe_parameters_upper_bytes = add(
        bytes(author_lighting_copy_upper_bytes(
            &definition.settings.lighting,
        )?)?,
        bytes(stage_parameter_copy_upper_bytes(
            &definition.settings.stage,
        )?)?,
    )?;
    let base_bytes = add(base_bytes, stats.recipe_parameters_upper_bytes)?;
    admit(base_bytes, 0, budget, &mut stats, managed)?;
    definition.validate().map_err(|e| e.to_string())?;
    let lights = model_trace_lights(&definition.settings.lighting)?;
    let parameters = definition.settings.parameters();
    let origin = parameters.camera.origin;
    let scene_camera = camera_at(&parameters, origin, [0.; 3])?;
    checkpoint(cancelled)?;
    let remaining = budget
        .max_managed_cpu_bytes
        .checked_sub(base_bytes)
        .ok_or("Trace Recipe no metadata allowance")?;
    let rest_bounds = if stage.is_some() {
        let root = source.model().root;
        let posed = source
            .model()
            .models
            .get(&root)
            .ok_or("Missing posed model")?;
        let rest = source
            .model_preview_rest()
            .models
            .get(&root)
            .ok_or("Missing rest model for viewport stage")?;
        if Arc::ptr_eq(posed, rest) {
            None
        } else {
            Some(project_model_preview_stage_bounds(
                root,
                rest,
                limit(remaining)?,
                cancelled,
                &mut |peak| {
                    stats.model_projection_peak_bytes =
                        admit(base_bytes, bytes(peak)?, budget, &mut stats, managed)?;
                    Ok(())
                },
            )?)
        }
    } else {
        None
    };
    let plan = plan_model_trace_recipe_input_with_admission(
        source.model().root,
        &SnapshotSource(source.model()),
        ModelTraceBridgeOptions {
            coordinate_origin: origin,
            lights,
            metadata_limit_bytes: limit(remaining)?,
        },
        cancelled,
        &mut |phase_peak| {
            admit(base_bytes, bytes(phase_peak)?, budget, &mut stats, managed).map(|_| ())
        },
    )?;
    let forecast = plan.forecast();
    let projection_peak = admit(
        base_bytes,
        bytes(forecast.projection_metadata_peak_bytes)?,
        budget,
        &mut stats,
        managed,
    )?;
    stats.model_projection_peak_bytes = stats.model_projection_peak_bytes.max(projection_peak);
    stats.model_copy_peak_bytes = admit(
        base_bytes,
        bytes(forecast.managed_copy_peak_bytes)?,
        budget,
        &mut stats,
        managed,
    )?;
    checkpoint(cancelled)?;
    let stage_bounds = rest_bounds.or_else(|| plan.world_bounds());
    let model = plan.build(limit(remaining)?, cancelled)?;
    let actual_model = bytes(model.retained_bytes()?)?;
    let model_base = add(base_bytes, actual_model)?;
    admit(model_base, 0, budget, &mut stats, managed)?;
    let model = if interactive {
        let forecast = model.estimate_interactive_textures(256)?;
        admit(
            model_base,
            bytes(forecast.additional_peak_bytes)?,
            budget,
            &mut stats,
            managed,
        )?;
        model.derive_interactive_textures(256, forecast.additional_peak_bytes, cancelled)?
    } else {
        model
    };
    let model_base = add(base_bytes, bytes(model.retained_bytes()?)?)?;
    let model = if let cell_3d::render_recipe::RecipeLighting::Lights { recipe } =
        &definition.settings.lighting
    {
        let composition = estimate_recipe_lighting(model.unconfigured_scene(), recipe)?;
        stats.lighting_composition_peak_bytes = admit(
            model_base,
            bytes(composition.additional_peak_bytes)?,
            budget,
            &mut stats,
            managed,
        )?;
        checkpoint(cancelled)?;
        model.compose_recipe_lighting(recipe, composition.additional_peak_bytes, cancelled)?
    } else {
        model
    };
    let model = if let Some(stage) = stage {
        let bounds = stage_bounds.ok_or("Missing model bounds for viewport stage")?;
        let additional = estimate_model_preview_stage(model.unconfigured_scene(), stage)?;
        let model_base = add(base_bytes, bytes(model.retained_bytes()?)?)?;
        stats.stage_composition_peak_bytes =
            admit(model_base, bytes(additional)?, budget, &mut stats, managed)?;
        model.compose_model_preview_stage(stage, bounds, additional, cancelled)?
    } else {
        model
    };
    let model_base = add(base_bytes, bytes(model.retained_bytes()?)?)?;
    admit(model_base, 0, budget, &mut stats, managed)?;
    let env = if let Some(view) = model_environment {
        // Source and convolved raster storage are already charged by the model host.
        // Preflight this independent Vec before copying it into the configured trace scene.
        let layout = bytes(size_of::<TraceEnvironment>() + std::mem::size_of_val(view.pixels()))?;
        stats.environment_decode_peak_bytes =
            admit(model_base, layout, budget, &mut stats, managed)?;
        let mut pixels = render::pathtrace::input_layout::reserve(view.pixels().len())?;
        for chunk in view.pixels().chunks(16384) {
            checkpoint(cancelled)?;
            pixels.extend_from_slice(chunk);
        }
        TraceEnvironment {
            width: view.width(),
            height: view.height(),
            pixels,
            intensity: 1.,
            rotation: 0.,
        }
    } else {
        environment(&source, model_base, budget, &mut stats, cancelled, managed)?
    };
    checkpoint(cancelled)?;
    let configured = model.configure(scene_camera, env);
    stats.configured_input_retained_bytes = bytes(configured.retained_bytes()?)?;
    let configured_base = add(base_bytes, stats.configured_input_retained_bytes)?;
    admit(configured_base, 0, budget, &mut stats, managed)?;
    admit_preparation_preflight(
        configured.scene(),
        configured_base,
        budget,
        &mut stats,
        cancelled,
        managed,
    )?;
    let forecast = RecipeRenderPlan::estimate(configured.scene(), &parameters, origin, cancelled)?;
    stats.preparation_peak_bytes = admit(
        configured_base,
        bytes(forecast.managed_peak_bytes)?,
        budget,
        &mut stats,
        managed,
    )?;
    checkpoint(cancelled)?;
    let render_plan = Arc::new(RecipeRenderPlan::new(
        configured.scene(),
        &parameters,
        origin,
        cancelled,
    )?);
    let prepared = render_plan.prepared().clone();
    stats.prepared_retained_bytes = bytes(prepared.retained_cpu_bytes()?)?;
    admit(
        configured_base,
        stats.prepared_retained_bytes,
        budget,
        &mut stats,
        managed,
    )?;
    let prepared_origin = prepared.origin();
    checkpoint(cancelled)?;
    let camera = camera_at(&parameters, origin, prepared_origin)?;
    let settings = trace_settings_at(&parameters, origin, prepared_origin)?;
    let output = parameters.output;
    let base = Arc::new(PhaseBase {
        model_environment_digest: model_environment.map(|env| env.prepared().digest()),
        original: source.clone(),
        configured: Arc::new(configured),
        prepared,
        source_origin: origin,
        prepared_origin,
        input_bytes: stats.configured_input_retained_bytes,
        prepared_bytes: stats.prepared_retained_bytes,
        _managed_scope: managed_scope.clone(),
    });
    Ok(TraceRecipeInput {
        source,
        base,
        camera,
        settings,
        output,
        statistics: stats,
        budget,
        plan: render_plan,
        _managed_scope: managed_scope,
    })
}
/// Same source/author frame only. No Project calls, hashing, copy, decode or prepare.
pub fn derive_trace_recipe_input(
    source: Arc<FrozenRecipeInput>,
    previous: &TraceRecipeInput,
    budget: TraceRecipeBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<TraceRecipeInput> {
    checkpoint(cancelled)?;
    validate_budget(budget)?;
    let original = &previous.base.original;
    if source.author_key() != original.author_key()
        || !Arc::ptr_eq(source.model(), original.model())
        || match (
            source.environment_snapshot(),
            original.environment_snapshot(),
        ) {
            (None, None) => false,
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            _ => true,
        }
        || !Arc::ptr_eq(
            source.prepared_environment(),
            original.prepared_environment(),
        )
        || source.environment_provenance() != original.environment_provenance()
        || source.definition().source != original.definition().source
        || source.definition().environment != original.definition().environment
        || source.definition().settings.stage != original.definition().settings.stage
        || source.definition().settings.lighting != original.definition().settings.lighting
    {
        return Err("Trace Recipe source/baseline changed; cold preparation required".into());
    }
    source_identity(&source)?;
    let managed_scope = source
        .managed_scope()
        .cloned()
        .or_else(|| previous._managed_scope.clone());
    let managed = managed_scope.as_ref();
    let source_bytes = source.statistics().retained_layout_upper_bytes;
    let original_extra = if Arc::ptr_eq(&source, original) {
        0
    } else {
        original.statistics().retained_layout_upper_bytes
    };
    let mut stats = TraceRecipeStatistics {
        source_layout_upper_bytes: source_bytes,
        additional_original_source_upper_bytes: original_extra,
        additional_old_trace_bytes: budget.additional_old_trace_bytes,
        reserved_managed_owner_bytes: budget.reserved_managed_owner_bytes,
        configured_input_retained_bytes: previous.base.input_bytes,
        prepared_retained_bytes: previous.base.prepared_bytes,
        reused_phase_base: true,
        ..Default::default()
    };
    stats.recipe_parameters_upper_bytes = bytes(author_lighting_copy_upper_bytes(
        &source.definition().settings.lighting,
    )?)?;
    let base = add(
        add(
            add(source_bytes, original_extra)?,
            add(
                budget.additional_old_trace_bytes,
                budget.reserved_managed_owner_bytes,
            )?,
        )?,
        add(wrapper_bytes()?, stats.recipe_parameters_upper_bytes)?,
    )?;
    // Conservatively retain original Frozen upper bound for a different Arc;
    // never infer sharing of hidden definitions/maps/assets from payload equality.
    let phase = add(previous.base.input_bytes, previous.base.prepared_bytes)?;
    admit(
        base,
        add(phase, bytes(size_of::<TraceRecipeInput>())?)?,
        budget,
        &mut stats,
        managed,
    )?;
    checkpoint(cancelled)?;
    let parameters = source.definition().settings.parameters();
    let camera = camera_at(
        &parameters,
        previous.base.source_origin,
        previous.base.prepared_origin,
    )?;
    let settings = trace_settings_at(
        &parameters,
        previous.base.source_origin,
        previous.base.prepared_origin,
    )?;
    checkpoint(cancelled)?;
    if previous.plan.is_controlled()
        && (!previous.plan.matches_config(
            camera,
            settings,
            (parameters.output.size[0], parameters.output.size[1]),
            parameters.output.samples_per_pixel,
        ) || parameters.output.batch_pixels != 4096)
    {
        return Err(
            "Controlled Trace Recipe configuration changed; rebuild its qualified source plan"
                .into(),
        );
    }
    let render_plan = Arc::new(previous.plan.reconfigured(
        camera,
        settings,
        (parameters.output.size[0], parameters.output.size[1]),
        parameters.output.samples_per_pixel,
    )?);
    Ok(TraceRecipeInput {
        source,
        base: previous.base.clone(),
        camera,
        settings,
        output: parameters.output,
        statistics: stats,
        budget,
        plan: render_plan,
        _managed_scope: managed_scope,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "trace_recipe_input_tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "trace_recipe_controlled_tests.rs"]
mod controlled_tests;
