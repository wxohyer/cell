//! Minimal immutable source for asynchronous Native instance-pose preparation.
//! Original matrices are frozen once; geometry, textures and scene author state
//! stay with the independently charged PreparedScene owner.
use super::instance_pose::{
    OriginalWorlds, PoseDescription, PreparedInstancePose, validate_source_membership,
};
use crate::{
    cpu_budget::{CpuBudget, CpuLease, CpuOwned},
    input::{Matrix4, TraceScene},
    loader::LoadedScene,
    prepare::PreparedScene,
};
use std::{mem::size_of, ops::Deref, sync::Arc};

pub struct FrozenPoseSource {
    base: Arc<PreparedScene>,
    original_worlds: Vec<Matrix4>,
}
impl FrozenPoseSource {
    pub fn from_loaded(
        loaded: &LoadedScene,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CpuOwned<Self>, String> {
        Self::from_source(&loaded.scene, &loaded.prepared, budget, cancelled)
    }
    pub fn from_source(
        source: &TraceScene,
        base: &Arc<PreparedScene>,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CpuOwned<Self>, String> {
        validate_source_membership(source, base, cancelled)?;
        let original = OriginalWorlds::Instances(&source.instances);
        original.validate(base, cancelled)?;
        let base_bytes = base
            .retained_cpu_bytes()?
            .checked_add(2 * size_of::<usize>())
            .ok_or("frozen pose base layout overflow")?;
        // A zero reservation can only alias a base registered in this ledger.
        budget
            .reserve(0)
            .map_err(|e| e.to_string())?
            .bind_arc(base, base_bytes)
            .map_err(|e| e.to_string())?;
        let bytes = original
            .len()
            .checked_mul(size_of::<Matrix4>())
            .and_then(|bytes| bytes.checked_add(size_of::<Self>()))
            .ok_or("frozen pose source layout overflow")?;
        let mut phase = budget.reserve(bytes).map_err(|e| e.to_string())?;
        let original_worlds = original.copy(cancelled)?;
        if cancelled() {
            return Err("frozen pose source cancelled".into());
        }
        phase
            .own(
                Self {
                    base: Arc::clone(base),
                    original_worlds,
                },
                bytes,
            )
            .map_err(|e| e.to_string())
    }
    pub fn original_worlds(&self) -> &[Matrix4] {
        &self.original_worlds
    }
    pub fn instance_count(&self) -> usize {
        self.original_worlds.len()
    }
    pub fn base_scene(&self) -> &Arc<PreparedScene> {
        &self.base
    }
    pub fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.original_worlds.capacity() * size_of::<Matrix4>()
    }
    pub fn prepare_description(
        &self,
        description: &PoseDescription,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CpuOwned<PreparedInstancePose>, String> {
        description.prepare_from_worlds(
            &self.base,
            OriginalWorlds::Frozen(&self.original_worlds),
            budget,
            cancelled,
        )
    }
}

/// Cloning shares only the existing source Arc and its admission lease. Private
/// inner ownership prevents callers from detaching the Arc's header charge.
#[derive(Clone)]
pub struct SharedFrozenPoseSource {
    inner: Arc<CpuOwned<FrozenPoseSource>>,
    _header: CpuLease,
}
impl Deref for SharedFrozenPoseSource {
    type Target = FrozenPoseSource;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl SharedFrozenPoseSource {
    fn header_bytes() -> usize {
        2 * size_of::<usize>() + size_of::<CpuOwned<FrozenPoseSource>>()
            - size_of::<FrozenPoseSource>()
    }
    pub fn new(value: CpuOwned<FrozenPoseSource>, budget: &CpuBudget) -> Result<Self, String> {
        if !value.belongs_to(budget) {
            return Err("Shared frozen pose source belongs to another CPU ledger".into());
        }
        let bytes = Self::header_bytes();
        let mut phase = budget.reserve(bytes).map_err(|e| e.to_string())?;
        let header = phase.retain(bytes).map_err(|e| e.to_string())?;
        Ok(Self {
            inner: Arc::new(value),
            _header: header,
        })
    }
    pub fn from_source(
        source: &TraceScene,
        base: &Arc<PreparedScene>,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        // Admit the eventual Arc/CpuOwned wrapper before creating either owner.
        let bytes = Self::header_bytes();
        let mut phase = budget.reserve(bytes).map_err(|e| e.to_string())?;
        let value = FrozenPoseSource::from_source(source, base, budget, cancelled)?;
        let header = phase.retain(bytes).map_err(|e| e.to_string())?;
        Ok(Self {
            inner: Arc::new(value),
            _header: header,
        })
    }
    pub fn from_loaded(
        loaded: &LoadedScene,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        Self::from_source(&loaded.scene, &loaded.prepared, budget, cancelled)
    }
    pub fn prepare_description(
        &self,
        description: &PoseDescription,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CpuOwned<PreparedInstancePose>, String> {
        if !self.inner.belongs_to(budget) {
            return Err("Frozen pose preparation belongs to another CPU ledger".into());
        }
        self.inner
            .prepare_description(description, budget, cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        input::{IDENTITY, TraceInstance, TraceMaterial, TraceMesh},
        snapshot::instance_pose::{PoseOverride, SharedPreparedInstancePose},
    };
    use cell_3d::asset::DecodedPrimitive;
    use std::cell::Cell;

    fn loaded(budget: &CpuBudget) -> LoadedScene {
        let source = TraceScene {
            name: "shared frozen pose source".into(),
            meshes: vec![TraceMesh {
                name: "triangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    colors: None,
                    texcoords: vec![],
                    joints: None,
                    weights: None,
                },
            }],
            instances: (0..8)
                .map(|index| {
                    let mut world = IDENTITY;
                    world[0][1] = -0.;
                    world[3][0] = 1e9 + ((index * 5) % 8) as f64 * 2.;
                    world[3][1] = -2e9;
                    TraceInstance {
                        mesh: 0,
                        material: 0,
                        world,
                    }
                })
                .collect(),
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        };
        let bytes =
            crate::cpu_scene::retained_scene_bytes(&source).unwrap() + 2 * size_of::<usize>();
        let mut phase = budget.reserve(bytes).unwrap();
        let base = Arc::new(source);
        phase.bind_arc(&base, bytes).unwrap();
        drop(phase);
        let bytes = crate::cpu_scene::estimate_scene_copy(&base, true, &|| false).unwrap();
        let mut phase = budget.reserve(bytes).unwrap();
        let copy = crate::cpu_scene::copy_scene(&base, true, &|| false).unwrap();
        let retained = crate::cpu_scene::retained_scene_bytes(&copy).unwrap();
        let scene = phase.own(copy, retained).unwrap();
        drop(phase);
        let prepared = crate::cpu_prepare::prepare_with_budget(&scene, budget, &|| false).unwrap();
        LoadedScene {
            base,
            scene,
            prepared,
            model_path: None,
            environment_path: None,
            environment_receipt: None,
            keep_camera: false,
            source_views: None,
            frozen_model: None,
            canonical: None,
            raster: Err("CPU-only source fixture".into()),
        }
    }
    fn description(source: &FrozenPoseSource) -> PoseDescription {
        let mut a = source.original_worlds()[1];
        a[3][0] += 0.25;
        let mut b = source.original_worlds()[6];
        b[0][0] = -1.;
        b[1][1] = 0.75;
        PoseDescription {
            overrides: vec![
                PoseOverride::new(1, a).unwrap(),
                PoseOverride::new(6, b).unwrap(),
            ],
        }
    }
    fn used(budget: &CpuBudget) -> usize {
        budget.stats().unwrap().used
    }
    fn bits(values: &[Matrix4]) -> Vec<[[u64; 4]; 4]> {
        values
            .iter()
            .map(|world| world.map(|column| column.map(f64::to_bits)))
            .collect()
    }

    #[test]
    fn shared_source_clones_retain_only_one_matrix_copy_and_accounted_base() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let loaded = loaded(&budget);
        let baseline = used(&budget);
        let source_worlds = loaded
            .scene
            .instances
            .iter()
            .map(|instance| instance.world)
            .collect::<Vec<_>>();
        let original_scene = Arc::downgrade(&loaded.base);
        let prepared = Arc::downgrade(&loaded.prepared);
        let base_bytes = loaded.prepared.retained_cpu_bytes().unwrap() + 2 * size_of::<usize>();
        let source = SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| false).unwrap();
        let payload = size_of::<FrozenPoseSource>() + 128 * loaded.scene.instances.len();
        let header = SharedFrozenPoseSource::header_bytes();
        assert_eq!(
            size_of::<FrozenPoseSource>(),
            size_of::<Arc<PreparedScene>>() + size_of::<Vec<Matrix4>>()
        );
        assert_eq!(
            header,
            2 * size_of::<usize>() + size_of::<CpuOwned<FrozenPoseSource>>()
                - size_of::<FrozenPoseSource>()
        );
        assert_eq!(source.retained_bytes(), payload);
        assert_eq!(used(&budget), baseline + payload + header);
        assert_eq!(bits(source.original_worlds()), bits(&source_worlds));
        assert!(Arc::ptr_eq(source.base_scene(), &loaded.prepared));
        let worker = source.clone();
        assert!(Arc::ptr_eq(&source.inner, &worker.inner));
        assert_eq!(
            source.original_worlds().as_ptr(),
            worker.original_worlds().as_ptr()
        );
        assert_eq!(used(&budget), baseline + payload + header);
        drop(loaded);
        drop(source);
        assert_eq!(used(&budget), base_bytes + payload + header);
        assert!(
            original_scene.upgrade().is_none(),
            "worker must not retain TraceScene geometry/texture owners"
        );
        assert!(prepared.upgrade().is_some());
        assert_eq!(bits(worker.original_worlds()), bits(&source_worlds));
        drop(worker);
        assert_eq!(used(&budget), 0);
        assert!(prepared.upgrade().is_none());
    }

    #[test]
    fn loaded_and_frozen_sources_use_identical_sealed_pose_preparation() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let loaded = loaded(&budget);
        let source =
            SharedFrozenPoseSource::from_source(&loaded.scene, &loaded.prepared, &budget, &|| {
                false
            })
            .unwrap();
        let description = description(&source);
        let original_digest = loaded.prepared.render_input_digest();
        let original_bits = bits(source.original_worlds());
        let first = description
            .prepare_bound(&loaded, &budget, &|| false)
            .unwrap();
        let second = source
            .prepare_description(&description, &budget, &|| false)
            .unwrap();
        assert_eq!(first.description(), second.description());
        assert!(Arc::ptr_eq(
            first.candidate().base_scene(),
            second.candidate().base_scene()
        ));
        assert_eq!(
            first.candidate().render_input_digest(),
            second.candidate().render_input_digest()
        );
        assert_eq!(
            first.candidate().dynamic_digest(),
            second.candidate().dynamic_digest()
        );
        assert_eq!(source.base_scene().render_input_digest(), original_digest);
        assert_eq!(bits(source.original_worlds()), original_bits);
        let expected = first.candidate().render_input_digest();
        drop(first);
        drop(second);
        drop(loaded);
        let worker = source.clone();
        let worker_budget = budget.clone();
        let worker_description = description.clone();
        let join = std::thread::spawn(move || {
            let pose = worker
                .prepare_description(&worker_description, &worker_budget, &|| false)
                .unwrap();
            SharedPreparedInstancePose::new(pose, &worker_budget).unwrap()
        });
        drop(source);
        let prepared = join.join().unwrap();
        assert_eq!(prepared.description(), &description);
        assert_eq!(prepared.candidate().render_input_digest(), expected);
        drop(prepared);
        assert_eq!(used(&budget), 0);
    }

    #[test]
    fn source_validation_foreign_ledger_and_wrapper_failure_preserve_existing_owners() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let mut loaded = loaded(&budget);
        let baseline = used(&budget);
        let digest = loaded.prepared.render_input_digest();
        let other = CpuBudget::new(64 * 1024 * 1024);
        assert!(FrozenPoseSource::from_loaded(&loaded, &other, &|| false).is_err());
        assert_eq!(used(&other), 0);
        let owned = FrozenPoseSource::from_loaded(&loaded, &budget, &|| false).unwrap();
        assert!(SharedFrozenPoseSource::new(owned, &other).is_err());
        assert_eq!(used(&budget), baseline);
        assert_eq!(used(&other), 0);
        let source = SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| false).unwrap();
        assert!(
            source
                .prepare_description(&description(&source), &other, &|| false)
                .is_err()
        );
        assert_eq!(used(&other), 0);
        drop(source);
        let saved = loaded.scene.instances[0].clone();
        for field in 0..3 {
            match field {
                0 => loaded.scene.instances[0].mesh = usize::MAX,
                1 => loaded.scene.instances[0].material = usize::MAX,
                _ => loaded.scene.instances[0].world[0][0] = f64::NAN,
            }
            assert!(SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| false).is_err());
            loaded.scene.instances[0] = saved.clone();
            assert_eq!(used(&budget), baseline);
        }
        let last = loaded.scene.instances.pop().unwrap();
        assert!(FrozenPoseSource::from_loaded(&loaded, &budget, &|| false).is_err());
        loaded.scene.instances.push(last);
        assert_eq!(loaded.prepared.render_input_digest(), digest);
        assert_eq!(used(&budget), baseline);
    }

    #[test]
    fn shared_source_exact_incremental_peak_includes_wrapper_before_matrix_allocation() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let loaded = loaded(&budget);
        let before = budget.stats().unwrap();
        let bytes = size_of::<FrozenPoseSource>()
            + loaded.scene.instances.len() * size_of::<Matrix4>()
            + SharedFrozenPoseSource::header_bytes();
        let remaining = before.limit - before.used;
        let blocker = budget.reserve(remaining - bytes + 1).unwrap();
        let blocked = used(&budget);
        assert!(SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| false).is_err());
        assert_eq!(used(&budget), blocked);
        drop(blocker);
        let blocker = budget.reserve(remaining - bytes).unwrap();
        let source = SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| false).unwrap();
        assert_eq!(used(&budget), before.limit);
        let alias = source.clone();
        drop(source);
        assert_eq!(used(&budget), before.limit);
        drop(alias);
        assert_eq!(used(&budget), before.used + remaining - bytes);
        drop(blocker);
        assert_eq!(used(&budget), before.used);
    }

    #[test]
    fn every_freeze_and_shared_prepare_cancellation_refunds_without_mutating_source() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let loaded = loaded(&budget);
        let baseline = used(&budget);
        let original = loaded.prepared.render_input_digest();
        let count = Cell::new(0usize);
        let source = SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| {
            count.set(count.get() + 1);
            false
        })
        .unwrap();
        let freezes = count.get();
        drop(source);
        assert_eq!(used(&budget), baseline);
        assert!(freezes > loaded.scene.instances.len() * 2 && freezes < 1000);
        for stop in 0..freezes {
            let count = Cell::new(0usize);
            let error = SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| {
                let at = count.get();
                count.set(at + 1);
                at >= stop
            })
            .err()
            .expect("cancelled freeze must fail");
            assert!(error.contains("cancel"));
            assert_eq!(used(&budget), baseline);
            assert_eq!(loaded.prepared.render_input_digest(), original);
        }
        let source = SharedFrozenPoseSource::from_loaded(&loaded, &budget, &|| false).unwrap();
        let before = used(&budget);
        let original_worlds = bits(source.original_worlds());
        let description = description(&source);
        let count = Cell::new(0usize);
        let pose = source
            .prepare_description(&description, &budget, &|| {
                count.set(count.get() + 1);
                false
            })
            .unwrap();
        let stages = count.get();
        drop(pose);
        assert_eq!(used(&budget), before);
        assert!(stages > loaded.scene.instances.len() * 2 && stages < 1000);
        for stop in 0..stages {
            let count = Cell::new(0usize);
            let error = source
                .prepare_description(&description, &budget, &|| {
                    let at = count.get();
                    count.set(at + 1);
                    at >= stop
                })
                .err()
                .expect("cancelled preparation must fail");
            assert!(error.contains("cancel"));
            assert_eq!(used(&budget), before);
            assert_eq!(bits(source.original_worlds()), original_worlds);
            assert_eq!(loaded.prepared.render_input_digest(), original);
        }
        eprintln!("FROZEN_POSE_SOURCE_CANCEL freeze={freezes} prepare={stages}");
    }
}
