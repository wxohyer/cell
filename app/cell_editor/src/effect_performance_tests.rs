//! Opt-in CPU evidence using a saved project, production adapters and the production Scene path.
//! No test issues a Project Command. The opt-in renderer preparation comparison creates a GPU
//! device but does not encode or present frames; the other probes are CPU-only.
#![cfg(not(target_arch = "wasm32"))]

use crate::scene_effects::SceneEffects;
use cell_3d::{
    asset::AssetRef,
    document::SceneComponentKind,
    effects::EffectInstance,
    projection::{
        ProjectedComponentId, ResourceVersion, apply_node_animation_to_instance,
        sample_model_node_transform,
    },
    runtime::TimeSample,
};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectDomainAdapter, ProjectLocator,
    ProjectRevision, ProjectSessionPort,
};
use cell_storage::OperationContext;
use db::{AssetKind, AssetPath};
use scene_editor::{SceneResourceSnapshot, SceneSnapshotLimits};
use serde_json::{Value, json};
use std::{hint::black_box, path::PathBuf, sync::Arc, time::Instant};

const SAMPLE_COUNT: usize = 120;
const WARMUP_COUNT: usize = 8;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Real project read-only CPU cache probe, independent of the optional FX lesson assets.
/// `CELL_SCENE_PROJECT=/absolute/path/Petrol_Engine.cell cargo test --locked -p cell_editor
/// --lib saved_main_scene_cache_probe -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore = "requires CELL_SCENE_PROJECT; reads a real Main.scene without modifying the project"]
fn saved_main_scene_cache_probe() -> Result<()> {
    pollster::block_on(async {
        let path =
            PathBuf::from(std::env::var_os("CELL_SCENE_PROJECT").ok_or("set CELL_SCENE_PROJECT")?);
        if !path.is_absolute() || !path.exists() {
            return Err("CELL_SCENE_PROJECT must be an existing absolute project path".into());
        }
        let user_state = tempfile::tempdir()?;
        let provider = DesktopProjectStoreProvider::with_user_state_root(user_state.path());
        let session = crate::project_controller::document_project::open_v3_session(
            &provider,
            ProjectLocator::DesktopPath(path),
            ProjectAccessMode::ReadOnly,
        )
        .await?;
        let port = session.as_ref();
        register(port)?;
        let catalog = port.current_catalog()?;
        let asset = catalog
            .asset_by_path(&AssetPath::new("Main.scene")?)
            .filter(|asset| asset.kind == AssetKind::Scene)
            .ok_or("project has no Scene asset at Main.scene")?;
        let project = port.manifest().project_id;
        let revision = ProjectRevision::new(port.current_explorer_snapshot()?.generation);
        let cache = Arc::new(scene_editor::resource_cache::ResourceCache::new(
            Default::default(),
        ));
        let limits = SceneSnapshotLimits {
            max_resource_bytes: 768 * 1024 * 1024,
            ..Default::default()
        };
        let mut results = Vec::new();
        for _ in 0..2 {
            let start = Instant::now();
            let snapshot = SceneResourceSnapshot::load_with_cache(
                port,
                asset.id,
                scene_editor::SceneSnapshotRequest {
                    project,
                    revision,
                    limits,
                    context: OperationContext::default(),
                },
                None,
                cell_3d::display::ResourceDemand::FLAT,
                Some(cache.clone()),
            )
            .await?;
            results.push((
                start.elapsed().as_secs_f64() * 1000.,
                snapshot.stats,
                snapshot.projection.draws.len(),
                cache.stats(),
            ));
        }
        assert_eq!(results[0].2, results[1].2);
        if results[0].1.resource_bytes_read > 0 {
            assert_eq!(results[1].1.resource_bytes_read, 0);
            assert!(results[1].3.cache_hits > results[0].3.cache_hits);
        }
        eprintln!(
            "Main.scene read-only cold={:?} warm={:?}",
            results[0], results[1]
        );
        Ok(())
    })
}

/// Run only when requested, for example:
/// CELL_FX_PROJECT=/absolute/path/Petrol_Engine_Effects.cell <test-binary>
/// effect_performance_tests::saved_main_scene_cpu_performance --ignored --nocapture --test-threads=1
///
/// Report timings bracket the API call. Returned values and diagnostic counts are inspected and
/// dropped outside the measured interval. This is CPU evidence, not GPU/first-visible-frame time.
#[test]
#[ignore = "requires CELL_FX_PROJECT pointing to the saved FX acceptance project; CPU benchmark"]
fn saved_main_scene_cpu_performance() -> Result<()> {
    pollster::block_on(run(false, cell_3d::display::ResourceDemand::FULL))
}

/// Read the current authorized author snapshot without saving or discarding its working state.
#[test]
#[ignore = "requires CELL_FX_PROJECT; read-only current-author CPU benchmark"]
fn current_main_scene_cpu_performance() -> Result<()> {
    pollster::block_on(run(true, cell_3d::display::ResourceDemand::FULL))
}

#[test]
#[ignore = "requires CELL_FX_PROJECT; read-only Edit Fast CPU benchmark"]
fn current_main_scene_edit_fast_cpu_performance() -> Result<()> {
    pollster::block_on(run(true, cell_3d::display::ResourceDemand::FLAT))
}

async fn run(allow_author_dirty: bool, demand: cell_3d::display::ResourceDemand) -> Result<()> {
    let path = PathBuf::from(
        std::env::var_os("CELL_FX_PROJECT")
            .ok_or("set CELL_FX_PROJECT to the saved .cell project to measure")?,
    );
    if !path.is_absolute() || !path.exists() {
        return Err("CELL_FX_PROJECT must be an existing absolute project path".into());
    }
    let started = Instant::now();
    // Any provider UI bookkeeping is isolated in tmp; the project itself opens ReadOnly.
    let provider = DesktopProjectStoreProvider::with_user_state_root(
        std::env::temp_dir().join(format!("cell-fx-performance-state-{}", std::process::id())),
    );
    let session = crate::project_controller::document_project::open_v3_session(
        &provider,
        ProjectLocator::DesktopPath(path.clone()),
        ProjectAccessMode::ReadOnly,
    )
    .await?;
    let open_ms = started.elapsed().as_secs_f64() * 1000.;
    let port = session.as_ref();
    let started = Instant::now();
    register(port)?;
    let register_ms = started.elapsed().as_secs_f64() * 1000.;
    let catalog_before = port.current_catalog()?;
    let revision = ProjectRevision::new(port.current_explorer_snapshot()?.generation);
    let project = port.manifest().project_id;
    let main = catalog_before
        .asset_by_path(&AssetPath::new("Main.scene")?)
        .filter(|a| a.kind == AssetKind::Scene)
        .ok_or("saved project has no Scene asset at Main.scene")?;
    let engine = catalog_before
        .asset_by_path(&AssetPath::new("Effects/EngineCycle.fx")?)
        .filter(|a| a.kind == scene_editor::effect_asset_kind())
        .ok_or("saved project has no Effect at Effects/EngineCycle.fx")?;
    let engine_version = ResourceVersion {
        asset: engine.id,
        revision: engine
            .current_revision
            .ok_or("EngineCycle has no saved revision")?,
    };
    let started = Instant::now();
    let snapshot = SceneResourceSnapshot::load_with_demand(
        port,
        main.id,
        scene_editor::SceneSnapshotRequest {
            project,
            revision,
            limits: SceneSnapshotLimits {
                max_resource_bytes: 768 * 1024 * 1024,
                ..Default::default()
            },
            context: OperationContext::default(),
        },
        None,
        demand,
    )
    .await?;
    let snapshot_load_ms = started.elapsed().as_secs_f64() * 1000.;
    if !allow_author_dirty {
        assert!(!snapshot.author_dirty, "benchmark requires a saved Scene");
    }
    let clips: Vec<_> = snapshot
        .animations
        .iter()
        .filter(|(_, a)| a.clip.name == "Cycle_720")
        .collect();
    assert_eq!(
        clips.len(),
        1,
        "Cycle_720 must resolve to one exact version"
    );
    let (clip_version, animation) = clips[0];
    let clip_ref = AssetRef {
        asset: clip_version.asset,
        revision: Some(clip_version.revision),
    };
    let effect = snapshot
        .effects
        .get(&engine_version)
        .ok_or("Main.scene does not reference the saved EngineCycle revision")?;
    let bound = snapshot.effect_instances()?;
    let engine_bindings: Vec<_> = bound
        .iter()
        .filter(|i| i.effect == engine_version)
        .collect();
    assert_eq!(
        engine_bindings.len(),
        1,
        "Main.scene must have exactly one EngineCycle instance"
    );
    let binding = engine_bindings[0];
    let animator = binding
        .animator
        .ok_or("EngineCycle is not attached to an Animator clock")?;
    let renderer = snapshot.resolve_animator_renderer(animator, clip_ref)?;
    let speed = authored_speed(&snapshot, animator).ok_or("Animator speed not found")?;
    assert!(
        speed.is_finite() && speed > 0.,
        "benchmark requires a positive Animator speed"
    );
    let model = snapshot
        .resources
        .models
        .get(&renderer.model.asset)
        .filter(|m| m.version == renderer.model)
        .ok_or("exact mechanical Model revision missing")?;
    let mapping = binding
        .binding
        .clip_phase_maps
        .iter()
        .find(|m| {
            effect_render_shared::resolve(&m.clip, &snapshot.current_versions)
                == Some(*clip_version)
        })
        .ok_or("Cycle_720 has no exact Effect phase map")?;
    assert_eq!(
        (mapping.phase_start_tick, mapping.phase_end_tick),
        (0, effect.duration_ticks),
        "EngineCycle benchmark must use the full-cycle map, not a short stage"
    );

    let started = Instant::now();
    let program = effect.compile()?;
    let isolated_compile_ms = started.elapsed().as_secs_f64() * 1000.;
    // Preserve authored visual overrides. Preview anchors isolate the pure Effect kernel from
    // Scene target/animated-node queries; changing an anchor does not change the particle count.
    let instance = EffectInstance {
        enabled: binding.binding.enabled,
        seed_override: binding.binding.seed_override,
        tint: binding.binding.tint.map(f64::from),
        intensity: f64::from(binding.binding.intensity),
        ..Default::default()
    };
    let times: Vec<_> = (0..SAMPLE_COUNT)
        .map(|i| {
            // Cover all four strokes rather than timing only the first two seconds/intake.
            // The fractional offset also exercises interpolation between the 120 Hz tick grid.
            let u = (i as f64 + 0.0375) / SAMPLE_COUNT as f64;
            let clip_seconds = u * animation.clip.duration;
            let group = TimeSample::from_ticks(clip_seconds / speed * 120., i as u64).unwrap();
            let effect_ticks =
                u * f64::from(effect.duration_ticks) + binding.binding.phase_offset_ticks as f64;
            (
                group,
                TimeSample::from_ticks(effect_ticks, i as u64).unwrap(),
                clip_seconds,
            )
        })
        .collect();
    let mut scene = SceneEffects::default();
    let started = Instant::now();
    let first_projection = scene.sample(
        &snapshot,
        Some(*clip_version),
        times[0].0,
        true,
        false,
        None,
    )?;
    let scene_first_sample_ms = started.elapsed().as_secs_f64() * 1000.;
    black_box(&first_projection);
    drop(first_projection);
    for i in 0..WARMUP_COUNT {
        let (time, fx_time, clip_seconds) = times[i * SAMPLE_COUNT / WARMUP_COUNT];
        black_box(scene.sample(&snapshot, Some(*clip_version), time, true, false, None)?);
        black_box(program.evaluate(fx_time, &instance)?);
        black_box(apply_node_animation_to_instance(
            &snapshot.projection,
            model.as_ref(),
            &animation.clip,
            clip_seconds,
            renderer.component,
        )?);
    }

    let mut scene_us = Vec::with_capacity(SAMPLE_COUNT);
    let mut kernel_us = Vec::with_capacity(SAMPLE_COUNT);
    let mut mechanical_us = Vec::with_capacity(SAMPLE_COUNT);
    let mut resolver_us = Vec::with_capacity(SAMPLE_COUNT);
    let mut anchors_us = Vec::with_capacity(SAMPLE_COUNT);
    let mut counts = Vec::with_capacity(SAMPLE_COUNT);
    let node_anchors: Vec<_> = binding
        .anchors
        .values()
        .filter(|a| a.model_node.is_some())
        .collect();
    for (index, &(time, fx_time, clip_seconds)) in times.iter().enumerate() {
        // Rotate call order so one implementation is not always favored by the preceding call's
        // cache state; each lane still evaluates exactly the same 120 samples once.
        let mut scene_count = (0usize, 0usize, 0usize);
        let mut kernel_count = (0usize, 0usize);
        let mut measured = [0.; 3];
        for lane in 0..3 {
            match (index + lane) % 3 {
                0 => {
                    let start = Instant::now();
                    let projection =
                        scene.sample(&snapshot, Some(*clip_version), time, true, false, None)?;
                    measured[0] = start.elapsed().as_secs_f64() * 1e6;
                    black_box(&projection);
                    let inputs = scene.inputs();
                    scene_count = (
                        inputs.iter().map(|i| i.frame.particles.len()).sum(),
                        inputs.iter().map(|i| i.frame.surfaces.len()).sum(),
                        projection.draws.len(),
                    );
                }
                1 => {
                    let start = Instant::now();
                    let frame = program.evaluate(fx_time, &instance)?;
                    measured[1] = start.elapsed().as_secs_f64() * 1e6;
                    black_box(&frame);
                    kernel_count = (frame.particles.len(), frame.surfaces.len());
                }
                _ => {
                    let start = Instant::now();
                    let projection = apply_node_animation_to_instance(
                        &snapshot.projection,
                        model.as_ref(),
                        &animation.clip,
                        clip_seconds,
                        renderer.component,
                    )?;
                    measured[2] = start.elapsed().as_secs_f64() * 1e6;
                    black_box(&projection);
                }
            }
        }
        scene_us.push(measured[0]);
        kernel_us.push(measured[1]);
        mechanical_us.push(measured[2]);
        counts.push(
            json!({"sample":index,"group_ticks":time.ticks(),"effect_ticks":fx_time.ticks(),
            "scene_particles":scene_count.0,"scene_surfaces":scene_count.1,"draws":scene_count.2,
            "kernel_particles":kernel_count.0,"kernel_surfaces":kernel_count.1}),
        );
        // Separate query probes identify coordination cost without adding those probes to the
        // Scene sample timing. The production Scene lane already performs these same queries.
        let start = Instant::now();
        black_box(snapshot.resolve_animator_renderer(animator, clip_ref)?);
        resolver_us.push(start.elapsed().as_secs_f64() * 1e6);
        if !node_anchors.is_empty() {
            let start = Instant::now();
            for anchor in &node_anchors {
                let node = anchor.model_node.as_ref().unwrap();
                let version =
                    effect_render_shared::resolve(&node.model, &snapshot.current_versions)
                        .ok_or("anchor Model version missing")?;
                let source = snapshot
                    .resources
                    .models
                    .get(&version.asset)
                    .filter(|m| m.version == version)
                    .ok_or("anchor Model not in snapshot")?;
                let pose = (anchor.component == renderer.component)
                    .then_some((&animation.clip, clip_seconds));
                black_box(sample_model_node_transform(
                    &source.document,
                    &node.node,
                    pose,
                )?);
            }
            anchors_us.push(start.elapsed().as_secs_f64() * 1e6);
        }
    }
    let after = port.current_catalog()?;
    assert_eq!(
        after.assets, catalog_before.assets,
        "author catalog changed during read-only probe"
    );
    assert_eq!(
        port.current_explorer_snapshot()?.generation,
        revision.value(),
        "saved project revision changed during benchmark; rerun on a stable saved project"
    );
    assert!(
        counts
            .iter()
            .any(|c| c["kernel_particles"].as_u64().unwrap_or(0) > 0)
    );
    assert!(
        counts
            .iter()
            .any(|c| c["kernel_surfaces"].as_u64().unwrap_or(0) > 0)
    );
    let extra: Vec<_> = scene_us
        .iter()
        .zip(&mechanical_us)
        .map(|(a, b)| a - b)
        .collect();
    let report = json!({
        "schema_id":"cell.fx-performance-report",
        "kind":"cell_effect_cpu_performance_v1","project_path":path,"project":project.to_string(),
        "visual_payload_demand":if demand == cell_3d::display::ResourceDemand::FLAT {"edit_fast"}else{"full_visual_payload"},
        "project_revision":revision.value(),"scene_asset":snapshot.scene_asset.to_string(),
        "scene_author_dirty":snapshot.author_dirty,"author_source":if allow_author_dirty {"current_author"}else{"saved_only"},
        "scene_author_revision":snapshot.author_revision,"schema_version":1,"scene_author_schema_version":snapshot.scene.schema_version,
        "scene_effect_instances":bound.len(),"resolved_asset_versions":snapshot.current_versions.len(),
        "clip":{"name":animation.clip.name,"asset":clip_version.asset.to_string(),
            "revision":clip_version.revision.to_string(),"duration_seconds":animation.clip.duration,
            "authored_speed":speed,"tracks":animation.clip.tracks.len()},
        "effect":{"name":effect.name,"asset":engine_version.asset.to_string(),
            "revision":engine_version.revision.to_string(),"profile":effect.profile,
            "emitters":effect.emitter_count(),"surfaces":effect.surfaces.len(),"anchors":effect.anchors.len(),
            "model_node_anchors":node_anchors.len(),"resource_refs":effect.resources.len(),
            "path_segments":effect.paths.iter().map(|p|p.segments.len()).sum::<usize>(),
            "particle_budget":effect.max_particle_candidates()?},
        "model":{"asset":renderer.model.asset.to_string(),"revision":renderer.model.revision.to_string(),
            "nodes":model.document.nodes.len(),"draws":snapshot.projection.draws.len()},
        "environment":{"arch":std::env::consts::ARCH,"os":std::env::consts::OS,
            "debug_assertions":cfg!(debug_assertions),"sample_count":SAMPLE_COUNT,"warmup_count":WARMUP_COUNT,
            "sampling":"120 uniform phases over the full Cycle_720, with a fractional tick offset; no real-time pacing",
            "load_cache":"first load within this process; OS/filesystem cache was not purged",
            "gpu":"not initialized or measured"},
        "first_use_ms":{"open_read_only_project":open_ms,"register_query_adapters":register_ms,
            "scene_snapshot_load":snapshot_load_ms,"isolated_effect_compile":isolated_compile_ms,
            "scene_first_sample_including_effect_compile_and_texture_decode":scene_first_sample_ms},
        "snapshot_bytes":{"descriptors":snapshot.stats.descriptor_bytes_read,
            "resources":snapshot.stats.resource_bytes_read,"reused":snapshot.stats.reused_resource_bytes,
            "unique":snapshot.stats.unique_resource_bytes},
        "warm_api_call_us":{"scene_sample":distribution(&scene_us),"effect_kernel":distribution(&kernel_us),
            "mechanical_only_api":distribution(&mechanical_us),"renderer_resolution":distribution(&resolver_us),
            "all_model_node_anchor_queries":distribution(&anchors_us),
            "paired_scene_minus_mechanical":distribution(&extra)},
        "comparison_note":"Scene-minus-mechanical includes Scene coordination, lookup, anchor work, extra projection ownership, and FX. It is not a GPU number or an isolated particle cost. Effect-kernel uses the real saved asset and authored appearance overrides with preview anchor transforms, excluding Scene anchor resolution. Timers bracket API calls; output inspection/destruction is outside.",
        "compiled_source_blobs":{
            "scene_effects":db::BlobId::for_bytes(include_bytes!("../../../player/src/scene/scene_effects.rs")).to_string(),
            "effect_evaluate":db::BlobId::for_bytes(include_bytes!("../../../three_d/src/effects/evaluate.rs")).to_string(),
            "effect_validate":db::BlobId::for_bytes(include_bytes!("../../../three_d/src/effects/validate.rs")).to_string(),
            "effect_schema":db::BlobId::for_bytes(include_bytes!("../../../three_d/docs/effect-format-v1.schema.json")).to_string(),
            "scene_snapshot":db::BlobId::for_bytes(include_bytes!("../../../editor/scene/src/resource_snapshot.rs")).to_string(),
            "effect_snapshot":db::BlobId::for_bytes(include_bytes!("../../../editor/scene/src/effect_snapshot.rs")).to_string()},
        "read_only_author_invariants":"catalog assets and project revision unchanged",
        "samples":counts,
    });
    println!(
        "CELL_FX_CPU_PERFORMANCE={}",
        serde_json::to_string(&report)?
    );
    Ok(())
}

fn distribution(samples: &[f64]) -> Value {
    if samples.is_empty() {
        return json!({"count":0,"not_applicable":true});
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percentile = |p: f64| {
        sorted[((p * sorted.len() as f64).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1)]
    };
    json!({"count":samples.len(),"percentile_method":"nearest_rank","p50":percentile(0.5),
        "p95":percentile(0.95),"p99":percentile(0.99),"min":sorted[0],"max":sorted[sorted.len()-1],
        "mean":samples.iter().sum::<f64>()/samples.len() as f64,"raw":samples})
}
fn register(port: &dyn ProjectSessionPort) -> Result<()> {
    for adapter in [
        Arc::new(scene_editor::SceneProjectAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
        Arc::new(scene_editor::EffectAdapter::new()),
    ] {
        port.register_domain_adapter(adapter)?;
    }
    Ok(())
}
fn authored_speed(snapshot: &SceneResourceSnapshot, id: ProjectedComponentId) -> Option<f64> {
    let component = match id {
        ProjectedComponentId::Author(id) => snapshot.scene.components.get(&id)?,
        ProjectedComponentId::Prefab {
            instance,
            component,
        } => {
            let prefab = snapshot
                .scene
                .components
                .values()
                .find_map(|c| match c.kind {
                    SceneComponentKind::PrefabInstance {
                        prefab,
                        instance: i,
                        ..
                    } if i == instance => Some(prefab),
                    _ => None,
                })?;
            snapshot
                .resources
                .prefabs
                .get(&prefab)?
                .document
                .scene
                .components
                .get(&component)?
        }
    };
    match component.kind {
        SceneComponentKind::Animator { speed, .. } => Some(speed),
        _ => None,
    }
}

#[test]
#[ignore = "requires CELL_FX_PROJECT; two read-only full snapshots sharing CPU resources"]
fn current_main_scene_shared_cpu_resources() -> Result<()> {
    pollster::block_on(async {
        let path = PathBuf::from(std::env::var_os("CELL_FX_PROJECT").ok_or("set CELL_FX_PROJECT")?);
        let provider = DesktopProjectStoreProvider::with_user_state_root(
            std::env::temp_dir().join(format!("cell-r08-state-{}", std::process::id())),
        );
        let port = crate::project_controller::document_project::open_v3_session(
            &provider,
            ProjectLocator::DesktopPath(path),
            ProjectAccessMode::ReadOnly,
        )
        .await?;
        register(port.as_ref())?;
        let catalog = port.current_catalog()?;
        let revision = ProjectRevision::new(port.current_explorer_snapshot()?.generation);
        let scene = catalog
            .asset_by_path(&AssetPath::new("Main.scene")?)
            .ok_or("missing Main.scene")?
            .id;
        let cache = Arc::new(editor_resources::resource_cache::ResourceCache::new(
            editor_resources::resource_cache::ResourceCacheLimits {
                max_total_bytes: 1536 * 1024 * 1024,
                ..Default::default()
            },
        ));
        let load = || {
            SceneResourceSnapshot::load_with_cache(
                port.as_ref(),
                scene,
                scene_editor::SceneSnapshotRequest {
                    project: port.manifest().project_id,
                    revision,
                    limits: SceneSnapshotLimits {
                        max_resource_bytes: 768 * 1024 * 1024,
                        ..Default::default()
                    },
                    context: OperationContext::default(),
                },
                None,
                cell_3d::display::ResourceDemand::FULL,
                Some(cache.clone()),
            )
        };
        let start = Instant::now();
        let first = load().await?;
        let first_ms = start.elapsed().as_secs_f64() * 1000.;
        let prepared = cache.stats();
        let start = Instant::now();
        let second = load().await?;
        let second_ms = start.elapsed().as_secs_f64() * 1000.;
        let reused = cache.stats();
        assert_eq!(second.stats.resource_bytes_read, 0);
        assert_eq!(
            prepared.preparations, reused.preparations,
            "second view must not decode or read again"
        );
        for (blob, bytes) in &first.blocks {
            assert!(Arc::ptr_eq(bytes, &second.blocks[blob]));
        }
        for draw in &first.projection.draws {
            let model = &first.resources.models
                [&draw.geometry.model().expect("Model draw").model.asset]
                .document;
            let a = first
                .prepared
                .primitive(draw.geometry.model().expect("Model draw"), model)
                .ok_or("missing prepared primitive")?;
            let b = second
                .prepared
                .primitive(draw.geometry.model().expect("Model draw"), model)
                .ok_or("missing shared primitive")?;
            assert!(Arc::ptr_eq(&a, &b));
        }
        assert_eq!(first.scene, second.scene);
        assert_eq!(first.author_revision, second.author_revision);
        assert_eq!(first.author_dirty, second.author_dirty);
        assert_eq!(port.current_catalog()?.assets, catalog.assets);
        assert_eq!(
            port.current_explorer_snapshot()?.generation,
            revision.value()
        );
        eprintln!(
            "CELL_SHARED_CPU_RESOURCES={}",
            json!({
                "project_revision": revision.value(), "author_revision": first.author_revision, "author_dirty": first.author_dirty,
                "first_snapshot_including_decode_ms": first_ms, "second_snapshot_including_cache_ms": second_ms,
                "first_payload_read_bytes": first.stats.resource_bytes_read, "second_payload_read_bytes": second.stats.resource_bytes_read,
                "cache_raw_bytes": reused.raw_bytes, "cache_decoded_bytes": reused.decoded_bytes,
                "cache_total_bytes": reused.total_bytes, "cache_entries": reused.entries,
                "preparations_before_second": prepared.preparations, "preparations_after_second": reused.preparations,
                "cache_hits_after_second": reused.cache_hits, "shared_waits": reused.shared_waits,
                "scope": "CPU snapshots only; same cache, previous=None; OS cache not purged; no GPU/GUI timing"
            })
        );
        drop(first);
        cache.clear_unused();
        assert!(
            cache.stats().total_bytes > 0,
            "second snapshot still owns the cache data"
        );
        drop(second);
        cache.clear_unused();
        assert_eq!(cache.stats().total_bytes, 0);
        Ok(())
    })
}

/// Read-only CPU preparation comparison on real animated projections. A Metal device exists,
/// but no GPU uploads, command encoding or presentation occur inside this benchmark.
#[test]
#[ignore = "requires CELL_FX_PROJECT and native GPU; CPU prepare comparison only"]
fn current_main_scene_animation_prepare_cache() -> Result<()> {
    use cell_3d::asset::*;
    use cell_3d::projection::PrimitiveKey;
    use render::three_d::{SceneRenderSource, StaticSceneRenderer};
    struct Borrowed<'a>(crate::scene_preview::SnapshotSource<'a>);
    impl SceneRenderSource for Borrowed<'_> {
        fn resolve(&self, r: &AssetRef) -> Option<ResourceVersion> {
            self.0.resolve(r)
        }
        fn model(&self, v: ResourceVersion) -> Option<&ModelAsset> {
            self.0.model(v)
        }
        fn material(&self, v: ResourceVersion) -> Option<&MaterialAsset> {
            self.0.material(v)
        }
        fn texture(&self, v: ResourceVersion) -> Option<&TextureAsset> {
            self.0.texture(v)
        }
        fn block(&self, b: &DataBlock) -> Option<&[u8]> {
            self.0.block(b)
        }
        fn decoded_primitive(&self, k: &PrimitiveKey) -> Option<Arc<VerifiedPrimitive>> {
            self.0.decoded_primitive(k)
        }
        fn decoded_mips(&self, v: ResourceVersion) -> Option<Arc<VerifiedTextureMips>> {
            self.0.decoded_mips(v)
        }
        fn resource_demand(&self) -> cell_3d::display::ResourceDemand {
            self.0.resource_demand()
        }
    }
    pollster::block_on(async {
        let path = PathBuf::from(std::env::var_os("CELL_FX_PROJECT").ok_or("set CELL_FX_PROJECT")?);
        let provider = DesktopProjectStoreProvider::with_user_state_root(
            std::env::temp_dir().join(format!("cell-prepare-proof-{}", std::process::id())),
        );
        let port = crate::project_controller::document_project::open_v3_session(
            &provider,
            ProjectLocator::DesktopPath(path),
            ProjectAccessMode::ReadOnly,
        )
        .await?;
        register(port.as_ref())?;
        let catalog = port.current_catalog()?;
        let revision = ProjectRevision::new(port.current_explorer_snapshot()?.generation);
        let scene = catalog
            .asset_by_path(&AssetPath::new("Main.scene")?)
            .ok_or("missing Main.scene")?
            .id;
        let snapshot = SceneResourceSnapshot::load_with_cache(
            port.as_ref(),
            scene,
            scene_editor::SceneSnapshotRequest {
                project: port.manifest().project_id,
                revision,
                limits: SceneSnapshotLimits {
                    max_resource_bytes: 768 * 1024 * 1024,
                    ..Default::default()
                },
                context: OperationContext::default(),
            },
            None,
            cell_3d::display::ResourceDemand::FULL,
            Some(Arc::new(
                editor_resources::resource_cache::ResourceCache::new(
                    editor_resources::resource_cache::ResourceCacheLimits {
                        max_total_bytes: 1536 * 1024 * 1024,
                        ..Default::default()
                    },
                ),
            )),
        )
        .await?;
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await?;
        let adapter_info = format!("{:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;
        let context = render::RenderContext::new(instance, device, queue, None, None);
        // Match the production native Scene runtime limits for this 500 MiB project.
        let limits = render::three_d::StaticSceneLimits {
            max_texture_bytes: 768 * 1024 * 1024,
            max_decode_bytes: 768 * 1024 * 1024,
            ..Default::default()
        };
        let mut owned = StaticSceneRenderer::new(&context, limits);
        let mut borrowed = StaticSceneRenderer::new(&context, limits);
        let source = crate::scene_preview::SnapshotSource(&snapshot);
        let borrowed_source = Borrowed(crate::scene_preview::SnapshotSource(&snapshot));
        let clip = snapshot
            .animations
            .iter()
            .find(|(_, a)| a.clip.name == "Cycle_720")
            .ok_or("missing Cycle_720")?;
        let mut samples = SceneEffects::default();
        let mut timings = [Vec::new(), Vec::new()];
        let initial = samples.sample(
            &snapshot,
            Some(*clip.0),
            TimeSample::from_ticks(0., 0).unwrap(),
            true,
            false,
            None,
        )?;
        let mut first_ms = [0.; 2];
        for (lane, first) in first_ms.iter_mut().enumerate() {
            let start = Instant::now();
            if lane == 0 {
                owned.begin_streamed_update(&initial, &source)?;
            } else {
                borrowed.begin_streamed_update(&initial, &borrowed_source)?;
            }
            *first = start.elapsed().as_secs_f64() * 1000.;
        }
        let before = owned.preparation_stats();
        for i in 0..60 {
            let projection = samples.sample(
                &snapshot,
                Some(*clip.0),
                TimeSample::from_ticks(i as f64 * clip.1.clip.duration * 2., i).unwrap(),
                true,
                false,
                None,
            )?;
            for offset in 0..2 {
                let lane = (i as usize + offset) % 2;
                let start = Instant::now();
                if lane == 0 {
                    black_box(owned.update_streamed_projection(&projection, &source)?);
                } else {
                    black_box(borrowed.update_streamed_projection(&projection, &borrowed_source)?);
                }
                timings[lane].push(start.elapsed().as_secs_f64() * 1000.);
            }
        }
        let after = owned.preparation_stats();
        assert_eq!(before.geometry_fingerprints, after.geometry_fingerprints);
        assert_eq!(
            before.model_metadata_validations,
            after.model_metadata_validations
        );
        assert_eq!(before.decoded_source_queries, after.decoded_source_queries);
        assert_eq!(port.current_catalog()?.assets, catalog.assets);
        assert_eq!(
            port.current_explorer_snapshot()?.generation,
            revision.value()
        );
        eprintln!(
            "CELL_ANIMATION_PREPARE={}",
            json!({"scope":"debug CPU pending-resource prepare only; no GPU upload/submission or GUI frame timing; interleaved lanes on identical sampled projections", "adapter":adapter_info,"project_revision":revision.value(),"author_revision":snapshot.author_revision,"author_dirty":snapshot.author_dirty,"draws":initial.draws.len(),"first_owned_ms":first_ms[0],"first_borrowed_ms":first_ms[1],"owned_ms":distribution(&timings[0]),"borrowed_ms":distribution(&timings[1]),"owned_stats":format!("{after:?}"),"borrowed_stats":format!("{:?}",borrowed.preparation_stats())})
        );
        Ok(())
    })
}
