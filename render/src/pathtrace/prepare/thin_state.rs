//! Private geometry qualification owned by one PreparedScene.
//! Metadata only: no author/Source authority, renderer profile, or public setter.
use super::thin_capability::{
    FlatAxisSummary, ThinMaterialInputs, check_packed_instance, check_packed_triangle,
};
use super::{Bounds, GpuInstance, GpuTriangle, MAX_CPU_BYTES, MAX_INSTANCES, memory};
use crate::pathtrace::input::{Matrix4, TraceResult, TraceScene};
use std::mem::size_of;

type MeshRange = (u32, usize, usize, Bounds);
const SEEN_OPAQUE: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
struct FlatMeshSummary {
    representative: FlatAxisSummary,
    blas_root: u32,
    first_triangle: usize,
    end_triangle: usize,
}

#[derive(Clone, Debug)]
pub(super) struct PreparedThinState {
    has_thin: bool,
    mesh_summaries: Vec<Option<FlatMeshSummary>>,
    /// Original source ordinal, not prepared order or any persistent ID.
    instance_meshes: Vec<Option<usize>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ThinStateEstimate {
    has_thin: bool,
    meshes: usize,
    instances: usize,
    retained_heap_bytes: usize,
}
impl ThinStateEstimate {
    pub(super) const fn retained_heap_bytes(self) -> usize {
        self.retained_heap_bytes
    }
}
fn bytes(meshes: usize, instances: usize) -> TraceResult<usize> {
    meshes
        .checked_mul(size_of::<Option<FlatMeshSummary>>())
        .and_then(|a| {
            instances
                .checked_mul(size_of::<Option<usize>>())
                .and_then(|b| a.checked_add(b))
        })
        .ok_or("thin state byte count overflow".into())
}
fn positive(scene: &TraceScene<impl Sized>, material: usize) -> TraceResult<bool> {
    let material = scene
        .materials
        .get(material)
        .ok_or("thin state missing material")?;
    Ok(material.extensions.transmission.factor != 0.
        && !crate::pathtrace::solid::active(&material.extensions))
}
impl PreparedThinState {
    pub(super) const fn empty() -> Self {
        Self {
            has_thin: false,
            mesh_summaries: Vec::new(),
            instance_meshes: Vec::new(),
        }
    }
    pub(super) const fn has_thin(&self) -> bool {
        self.has_thin
    }
    /// All material slots retain the old full-table validation policy. Unused
    /// positive slots do not allocate summary heap, but do not bypass static cap.
    pub(super) fn estimate(
        scene: &TraceScene<impl Sized>,
        check: &dyn Fn() -> TraceResult<()>,
    ) -> TraceResult<ThinStateEstimate> {
        check()?;
        if scene.meshes.len() > 16384
            || scene.instances.len() > MAX_INSTANCES
            || scene.materials.len() > 4096
        {
            return Err("thin state object budget exceeded".into());
        }
        for material in &scene.materials {
            check()?;
            ThinMaterialInputs::from_trace_material(material).map_err(|e| e.to_string())?;
        }
        let mut has_thin = false;
        for source in &scene.instances {
            check()?;
            if source.mesh >= scene.meshes.len() {
                return Err("thin state missing mesh".into());
            }
            has_thin |= positive(scene, source.material)?;
        }
        if has_thin && scene.materials.iter().any(|m| m.alpha_blend) {
            return Err("thin scene does not support stochastic AlphaBlend".into());
        }
        let retained_heap_bytes = if has_thin {
            bytes(scene.meshes.len(), scene.instances.len())?
        } else {
            0
        };
        if retained_heap_bytes > MAX_CPU_BYTES {
            return Err("thin state exceeds CPU layout budget".into());
        }
        check()?;
        Ok(ThinStateEstimate {
            has_thin,
            meshes: scene.meshes.len(),
            instances: scene.instances.len(),
            retained_heap_bytes,
        })
    }
    /// Internal qualification only. Production callers provide arrays from the
    /// same canonical prepare, not independent equivalent-looking snapshots.
    /// Qualification is owned by the PreparedScene that retains these arrays.
    pub(super) fn build_checked(
        scene: &TraceScene<impl super::Borrow<super::DecodedPrimitive>>,
        triangles: &[GpuTriangle],
        instances: &[GpuInstance],
        mesh_ranges: &[MeshRange],
        admitted: ThinStateEstimate,
        check: &dyn Fn() -> TraceResult<()>,
    ) -> TraceResult<Self> {
        let expected = Self::estimate(scene, check)?;
        if expected != admitted {
            return Err("thin state differs from admitted membership/layout".into());
        }
        if !admitted.has_thin {
            return Ok(Self::empty());
        }
        if mesh_ranges.len() != scene.meshes.len() || instances.len() != scene.instances.len() {
            return Err("thin state requires complete mesh/instance membership".into());
        }
        let mut end = 0;
        for (_, first, last, _) in mesh_ranges {
            check()?;
            if *first != end || *last <= *first || *last > triangles.len() {
                return Err("thin state mesh ranges overlap, gap, or exceed triangles".into());
            }
            end = *last;
        }
        if end != triangles.len() {
            return Err("thin state mesh ranges do not cover triangles".into());
        }
        let mut state = Self {
            has_thin: true,
            mesh_summaries: memory::reserved(scene.meshes.len())?,
            instance_meshes: memory::reserved(scene.instances.len())?,
        };
        while state.mesh_summaries.len() < scene.meshes.len() {
            check()?;
            state.mesh_summaries.resize_with(
                (state.mesh_summaries.len() + 1024).min(scene.meshes.len()),
                || None,
            );
        }
        while state.instance_meshes.len() < scene.instances.len() {
            check()?;
            state.instance_meshes.resize_with(
                (state.instance_meshes.len() + 1024).min(scene.instances.len()),
                || None,
            );
        }
        if state.retained_heap_bytes()? != admitted.retained_heap_bytes {
            return Err("thin state allocator exceeded admitted layout".into());
        }
        for instance in instances {
            check()?;
            let ordinal = instance.meta[3] as usize;
            let source = scene
                .instances
                .get(ordinal)
                .ok_or("thin state invalid source ordinal")?;
            if state.instance_meshes[ordinal].is_some() {
                return Err("thin state duplicate source ordinal".into());
            }
            let &(root, first, last, _) = mesh_ranges
                .get(source.mesh)
                .ok_or("thin state missing mesh range")?;
            if instance.meta[0] != root || instance.meta[1] as usize != source.material {
                return Err("thin state packed root/material differs from source slot".into());
            }
            if !positive(scene, source.material)? {
                // Distinguish opaque seen from unseen without a third allocation.
                state.instance_meshes[ordinal] = Some(SEEN_OPAQUE);
                continue;
            }
            let summary = if let Some(summary) = state.mesh_summaries[source.mesh] {
                summary
            } else {
                let no_normals = scene.meshes[source.mesh]
                    .geometry
                    .borrow()
                    .normals
                    .is_none();
                let mut representative = None;
                for triangle in &triangles[first..last] {
                    check()?;
                    let qualified =
                        check_packed_triangle(triangle, no_normals).map_err(|e| e.to_string())?;
                    representative.get_or_insert(qualified);
                }
                let summary = FlatMeshSummary {
                    representative: representative.ok_or("thin mesh has no qualified triangles")?,
                    blas_root: root,
                    first_triangle: first,
                    end_triangle: last,
                };
                state.mesh_summaries[source.mesh] = Some(summary);
                summary
            };
            check_packed_instance(summary.representative, &source.world, instance)
                .map_err(|e| e.to_string())?;
            state.instance_meshes[ordinal] = Some(source.mesh);
        }
        // Check every ordinal before normalizing opaque sentinels, then return
        // one complete value. Cancellation/error never installs partial metadata.
        for membership in &mut state.instance_meshes {
            check()?;
            match membership {
                Some(mesh) if *mesh == SEEN_OPAQUE => *membership = None,
                Some(_) => {}
                None => return Err("thin state missing source ordinal".into()),
            }
        }
        check()?;
        Ok(state)
    }
    pub(super) fn retained_heap_bytes(&self) -> TraceResult<usize> {
        bytes(
            self.mesh_summaries.capacity(),
            self.instance_meshes.capacity(),
        )
    }
    /// Refit reuses this base-owned static summary; does not touch triangles or
    /// clone metadata. Source ordinal selects complete original membership.
    /// Caller is solely the refit worker, which packs the original old.meta
    /// unchanged. This is not a material patch API or a general payload validator.
    pub(super) fn check_refit_instance(
        &self,
        source_ordinal: u32,
        actual_world: &Matrix4,
        instance: &GpuInstance,
    ) -> TraceResult<()> {
        if !self.has_thin {
            return Ok(());
        }
        if instance.meta[3] != source_ordinal {
            return Err("thin refit source ordinal mismatch".into());
        }
        let mesh = self
            .instance_meshes
            .get(source_ordinal as usize)
            .ok_or("thin refit missing membership")?;
        let Some(mesh) = mesh else {
            return Ok(());
        };
        let summary = self
            .mesh_summaries
            .get(*mesh)
            .and_then(Option::as_ref)
            .ok_or("thin refit missing base mesh summary")?;
        if instance.meta[0] != summary.blas_root || summary.first_triangle >= summary.end_triangle {
            return Err("thin refit root/static summary mismatch".into());
        }
        check_packed_instance(summary.representative, actual_world, instance)
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathtrace::input::*;
    use crate::pathtrace::prepare::{estimate_preparation, prepare};
    use cell_3d::asset::DecodedPrimitive;
    use std::cell::Cell;

    fn scene() -> TraceScene {
        let geometry = |shift: f32| DecodedPrimitive {
            positions: vec![[shift, 0., 0.], [shift + 1., 0., 0.], [shift, 1., 0.]],
            indices: vec![0, 1, 2],
            normals: None,
            tangents: None,
            colors: None,
            texcoords: vec![],
            joints: None,
            weights: None,
        };
        let mut thin = TraceMaterial {
            roughness: 0.,
            double_sided: true,
            ..Default::default()
        };
        thin.extensions.transmission.factor = 0.5;
        let mut rotation = IDENTITY;
        rotation[0][0] = 0.;
        rotation[0][1] = 1.;
        rotation[1][0] = -1.;
        rotation[1][1] = 0.;
        TraceScene {
            meshes: vec![
                TraceMesh {
                    name: "shared unit plane".into(),
                    geometry: geometry(0.),
                },
                TraceMesh {
                    name: "opaque unit plane".into(),
                    geometry: geometry(4.),
                },
            ],
            instances: vec![
                TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: IDENTITY,
                },
                TraceInstance {
                    mesh: 0,
                    material: 1,
                    world: rotation,
                },
                TraceInstance {
                    mesh: 1,
                    material: 1,
                    world: IDENTITY,
                },
                TraceInstance {
                    mesh: 0,
                    material: 0,
                    world: IDENTITY,
                },
            ],
            materials: vec![thin, TraceMaterial::default()],
            ..Default::default()
        }
    }
    // Internal shape qualification draft tests. The packed geometry uses the opaque
    // path to isolate this summary check, then is
    // validated with the same borrowed topology and local test candidate factors.
    // Never publish these fixtures as saved/author snapshots or renderer sources.
    fn packed(source: &TraceScene) -> super::super::PreparedScene {
        let mut opaque = source.clone();
        for m in &mut opaque.materials {
            m.extensions.transmission.factor = 0.;
        }
        prepare(&opaque).unwrap()
    }
    fn ranges(source: &TraceScene, p: &super::super::PreparedScene) -> Vec<MeshRange> {
        // Each fixture mesh has one valid triangle; prepare appends mesh ranges
        // in source-mesh order and retains root in the actual reordered instance.
        (0..source.meshes.len())
            .map(|mesh| {
                let root = p
                    .instances
                    .iter()
                    .find(|i| source.instances[i.meta[3] as usize].mesh == mesh)
                    .unwrap()
                    .meta[0];
                (root, mesh, mesh + 1, Bounds::empty())
            })
            .collect()
    }
    fn draft(source: &TraceScene, p: &super::super::PreparedScene) -> PreparedThinState {
        let admission = PreparedThinState::estimate(source, &|| Ok(())).unwrap();
        PreparedThinState::build_checked(
            source,
            &p.triangles,
            &p.instances,
            &ranges(source, p),
            admission,
            &|| Ok(()),
        )
        .unwrap()
    }
    #[test]
    fn private_membership_preserves_shared_opaque_mesh_and_exact_two_vec_layout() {
        let source = scene();
        let p = packed(&source);
        let before = bytemuck::cast_slice::<_, u8>(&p.instances).to_vec();
        let state = draft(&source, &p);
        assert!(state.has_thin());
        assert!(state.mesh_summaries[0].is_some());
        assert!(state.mesh_summaries[1].is_none());
        assert_eq!(state.instance_meshes, [Some(0), None, None, Some(0)]);
        let admission = PreparedThinState::estimate(&source, &|| Ok(())).unwrap();
        assert_eq!(
            state.retained_heap_bytes().unwrap(),
            admission.retained_heap_bytes()
        );
        assert_eq!(state.mesh_summaries.capacity(), 2);
        assert_eq!(state.instance_meshes.capacity(), 4);
        assert_eq!(bytemuck::cast_slice::<_, u8>(&p.instances), before);
        for inst in &p.instances {
            assert!(
                state
                    .check_refit_instance(
                        inst.meta[3],
                        &source.instances[inst.meta[3] as usize].world,
                        inst
                    )
                    .is_ok()
            );
        }
        assert!(!p.has_thin_transmission()); // The private draft was not published.
    }
    #[test]
    fn opaque_and_unused_positive_allocate_no_state_heap_but_keep_static_cap() {
        let mut source = scene();
        for inst in &mut source.instances {
            inst.material = 1;
        }
        let p = packed(&source);
        let admission = PreparedThinState::estimate(&source, &|| Ok(())).unwrap();
        assert_eq!(admission.retained_heap_bytes(), 0);
        let state = PreparedThinState::build_checked(
            &source,
            &p.triangles,
            &p.instances,
            &ranges(&source, &p),
            admission,
            &|| Ok(()),
        )
        .unwrap();
        assert!(!state.has_thin());
        assert_eq!(state.mesh_summaries.capacity(), 0);
        assert_eq!(state.instance_meshes.capacity(), 0);
        let unused = prepare(&source).unwrap();
        assert!(!unused.has_thin_transmission());
        assert_eq!(unused.thin_state.retained_heap_bytes().unwrap(), 0);
        source.materials[0].extensions.transmission.factor = 0.;
        let ordinary = prepare(&source).unwrap();
        assert!(!ordinary.has_thin_transmission());
        assert_eq!(ordinary.thin_state.retained_heap_bytes().unwrap(), 0);
        assert!(
            ordinary.retained_cpu_bytes().unwrap()
                <= estimate_preparation(&source).unwrap().retained_bytes
        );
        // An unused positive slot still receives the full static cap check.
        source.materials[0].extensions.transmission.factor = 0.5;
        source.materials[0].roughness = 0.7;
        assert!(PreparedThinState::estimate(&source, &|| Ok(())).is_err());
    }
    #[test]
    fn all_original_ordinals_are_unique_even_for_opaque_membership() {
        let source = scene();
        let p = packed(&source);
        let range = ranges(&source, &p);
        let admission = PreparedThinState::estimate(&source, &|| Ok(())).unwrap();
        for (duplicate, missing) in [(1, 2), (0, 3), (0, 2), (1, 3)] {
            let mut instances = p.instances.clone();
            let old = *instances.iter().find(|i| i.meta[3] == duplicate).unwrap();
            let at = instances.iter().position(|i| i.meta[3] == missing).unwrap();
            instances[at] = old;
            let error = PreparedThinState::build_checked(
                &source,
                &p.triangles,
                &instances,
                &range,
                admission,
                &|| Ok(()),
            )
            .unwrap_err();
            assert!(error.contains("duplicate source ordinal"), "{error}");
        }
        let mut instances = p.instances.clone();
        instances[0].meta[3] = 4;
        assert!(
            PreparedThinState::build_checked(
                &source,
                &p.triangles,
                &instances,
                &range,
                admission,
                &|| Ok(())
            )
            .is_err()
        );
        assert!(
            PreparedThinState::build_checked(
                &source,
                &p.triangles,
                &p.instances[..3],
                &range,
                admission,
                &|| Ok(())
            )
            .is_err()
        );
    }
    #[test]
    fn packed_ranges_roots_materials_and_source_normals_are_checked() {
        let source = scene();
        let p = packed(&source);
        let range = ranges(&source, &p);
        let admission = PreparedThinState::estimate(&source, &|| Ok(())).unwrap();
        for variant in 0..4 {
            let mut bad = range.clone();
            match variant {
                0 => bad[1].1 = 0,
                1 => bad[1].1 = 2,
                2 => bad[1].2 = 3,
                _ => bad[0].0 += 1000,
            }
            assert!(
                PreparedThinState::build_checked(
                    &source,
                    &p.triangles,
                    &p.instances,
                    &bad,
                    admission,
                    &|| Ok(())
                )
                .is_err()
            );
        }
        for lane in [0, 1] {
            let mut bad = p.instances.clone();
            bad[0].meta[lane] += 10;
            assert!(
                PreparedThinState::build_checked(
                    &source,
                    &p.triangles,
                    &bad,
                    &range,
                    admission,
                    &|| Ok(())
                )
                .is_err()
            );
        }
        let mut provided = source.clone();
        provided.meshes[0].geometry.normals = Some(vec![[0., 0., 1.]; 3]);
        assert!(
            PreparedThinState::build_checked(
                &provided,
                &p.triangles,
                &p.instances,
                &range,
                admission,
                &|| Ok(())
            )
            .unwrap_err()
            .contains("source normals")
        );
        let mut blend = source.clone();
        blend.materials[1].alpha_blend = true;
        assert!(
            PreparedThinState::estimate(&blend, &|| Ok(()))
                .unwrap_err()
                .contains("AlphaBlend")
        );
    }
    #[test]
    fn layout_admission_and_every_cancel_checkpoint_never_install_partial_state() {
        let source = scene();
        let p = packed(&source);
        let range = ranges(&source, &p);
        let admission = PreparedThinState::estimate(&source, &|| Ok(())).unwrap();
        let mut short = admission;
        short.retained_heap_bytes -= 1;
        assert!(
            PreparedThinState::build_checked(
                &source,
                &p.triangles,
                &p.instances,
                &range,
                short,
                &|| Ok(())
            )
            .is_err()
        );
        assert!(bytes(usize::MAX, 0).is_err());
        assert!(bytes(0, usize::MAX).is_err());
        let checkpoints = Cell::new(0);
        PreparedThinState::build_checked(
            &source,
            &p.triangles,
            &p.instances,
            &range,
            admission,
            &|| {
                checkpoints.set(checkpoints.get() + 1);
                Ok(())
            },
        )
        .unwrap();
        let original = bytemuck::cast_slice::<_, u8>(&p.instances).to_vec();
        for stop in 1..=checkpoints.get() {
            let visits = Cell::new(0);
            assert!(
                PreparedThinState::build_checked(
                    &source,
                    &p.triangles,
                    &p.instances,
                    &range,
                    admission,
                    &|| {
                        visits.set(visits.get() + 1);
                        if visits.get() == stop {
                            Err("controlled cancellation".into())
                        } else {
                            Ok(())
                        }
                    }
                )
                .is_err()
            );
            assert_eq!(bytemuck::cast_slice::<_, u8>(&p.instances), original);
            assert!(!p.has_thin_transmission());
        }
    }
    #[test]
    fn each_used_mesh_triangle_range_is_checked_once_with_no_third_mask() {
        let source = scene();
        let p = packed(&source);
        let range = ranges(&source, &p);
        let admission = PreparedThinState::estimate(&source, &|| Ok(())).unwrap();
        let visits = Cell::new(0);
        let state = PreparedThinState::build_checked(
            &source,
            &p.triangles,
            &p.instances,
            &range,
            admission,
            &|| {
                visits.set(visits.get() + 1);
                Ok(())
            },
        )
        .unwrap();
        // estimate checks: start+2 mats+4 instances+end =8; build:2 ranges+4
        // instances+one unique triangle+4 normalize+final=12, plus two chunked
        // fills. No second scan for
        // the other positive instance sharing this mesh; this is test-only spy.
        assert_eq!(visits.get(), 22);
        assert_eq!(state.mesh_summaries.iter().flatten().count(), 1);
    }
    #[test]
    fn refit_rows_reuse_private_draft_without_installing_a_fake_positive_scene() {
        let source = scene();
        let base = packed(&source);
        let state = draft(&source, &base);
        let summary_pointer = state.mesh_summaries.as_ptr();
        let before = bytemuck::cast_slice::<_, u8>(&base.instances).to_vec();
        let old = base.instances.iter().find(|i| i.meta[3] == 0).unwrap();
        let mut bad = IDENTITY;
        bad[0][0] = 1. + f64::EPSILON;
        let (_, new_row) =
            super::super::pack_instance_transform(bad, base.origin, old.meta).unwrap();
        assert!(state.check_refit_instance(0, &bad, &new_row).is_err());
        let mut good = IDENTITY;
        for axis in 0..3 {
            good[axis][axis] = 1024.;
        }
        let (_, new_row) =
            super::super::pack_instance_transform(good, base.origin, old.meta).unwrap();
        assert!(state.check_refit_instance(0, &good, &new_row).is_ok());
        let opaque = base.instances.iter().find(|i| i.meta[3] == 1).unwrap();
        let (_, row) = super::super::pack_instance_transform(
            source.instances[1].world,
            base.origin,
            opaque.meta,
        )
        .unwrap();
        assert!(
            state
                .check_refit_instance(1, &source.instances[1].world, &row)
                .is_ok()
        );
        assert_eq!(state.mesh_summaries.as_ptr(), summary_pointer);
        assert_eq!(bytemuck::cast_slice::<_, u8>(&base.instances), before);
        assert!(!base.has_thin_transmission());
        assert_eq!(base.thin_state.retained_heap_bytes().unwrap(), 0);
        // This test isolates a private draft. Formal positive prepare/refit coverage
        // also checks the published owner rather than installing this test draft.
    }
    #[test]
    fn formal_positive_prepare_publishes_owner_qualified_membership() {
        let source = scene();
        let p = packed(&source);
        let state = draft(&source, &p);
        assert!(state.has_thin());
        let positive = prepare(&source).unwrap();
        assert!(positive.has_thin_transmission());
        assert_eq!(
            positive.input_profile(),
            super::super::THIN_PREPARED_INPUT_PROFILE
        );
        assert!(
            positive
                .materials
                .iter()
                .filter(|m| m.flags[1] != 0)
                .all(|m| m.extension_factors[0] == 0.5 && m.specular_color[3] == 1.5)
        );
        assert!(!p.has_thin_transmission());
        assert_eq!(p.input_profile(), super::super::PREPARED_INPUT_PROFILE);
        let owner = std::sync::Arc::new(positive);
        let before_digest = owner.render_input_digest();
        let original: Vec<_> = source.instances.iter().map(|i| i.world).collect();
        let mut invalid_worlds = original.clone();
        invalid_worlds[0][0][0] = 1.000000000000001;
        assert!(
            super::super::PreparedScene::prepare_instance_refit(
                &owner,
                &invalid_worlds,
                owner
                    .estimate_instance_refit_candidate()
                    .unwrap()
                    .managed_peak_bytes,
                &|| false
            )
            .is_err()
        );
        assert_eq!(owner.render_input_digest(), before_digest);
        let mut noncontrolled = source.clone();
        noncontrolled.instances[0].world[0][0] = 1.000000000000001;
        assert!(prepare(&noncontrolled).is_err());
    }
}
