//! Atomic CPU-only instance refit and bounded dynamic candidates sharing one base.
use super::*;
use std::{fmt, mem::size_of, sync::Arc};

/// Layout admission for the existing exclusive snapshot plus refit scratch.
/// Excludes borrowed matrices, allocator bookkeeping, stack and GPU resources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceRefitEstimate {
    pub retained_bytes: usize,
    pub scratch_bytes: usize,
    pub managed_peak_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceRefitStatistics {
    /// Instances whose packed GPU matrix/sign bytes changed relative to the base.
    pub changed_instances: usize,
    /// TLAS nodes recomputed; historical BLAS build statistics are unchanged.
    pub refitted_nodes: usize,
    /// All emitter records recomputed, not only records with changed bytes.
    pub updated_emitters: usize,
    /// The existing exclusive-refit estimate, including the retained base.
    /// Candidate owners use InstanceRefitCandidateEstimate for incremental admission.
    pub estimate: InstanceRefitEstimate,
}

/// Incremental candidate layout, excluding the shared base's existing allocation.
/// Includes the candidate value itself and exact dynamic Vec payload capacities.
/// Scratch holds unexpanded instance/node bounds and temporary proposal weights.
/// Arc/container wrappers supplied by a Host require their own admission.
/// Borrowed matrices, temporary stack, allocator bookkeeping and GPU resources
/// remain outside this managed-layout estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceRefitCandidateEstimate {
    pub retained_bytes: usize,
    pub scratch_bytes: usize,
    pub managed_peak_bytes: usize,
}

/// Immutable desired dynamic data tied to one exact PreparedScene owner.
/// No triangles, BLAS, materials, texels or complete packed records are copied.
/// The dynamic digest is not a persistent scene identity: consumers must also
/// check Arc::ptr_eq(base_scene(), their base). changed_instances is relative
/// to that base and cannot decide whether an already refitted GPU state changes.
pub struct InstanceRefitCandidate {
    pub(in crate::pathtrace) base: Arc<PreparedScene>,
    pub(in crate::pathtrace) nodes: Vec<GpuBvhNode>,
    pub(in crate::pathtrace) instances: Vec<GpuInstance>,
    pub(in crate::pathtrace) lights: Vec<GpuLight>,
    pub(in crate::pathtrace) bounds_min: [f32; 3],
    pub(in crate::pathtrace) bounds_max: [f32; 3],
    pub(in crate::pathtrace) light_power: [f32; 2],
    pub(in crate::pathtrace) dynamic_digest: [u8; 32],
    statistics: InstanceRefitStatistics,
}
impl fmt::Debug for InstanceRefitCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstanceRefitCandidate")
            .field("tlas_nodes", &self.nodes.len())
            .field("instances", &self.instances.len())
            .field("lights", &self.lights.len())
            .field("bounds", &self.bounds())
            .field("dynamic_digest", &self.dynamic_digest)
            .field("statistics", &self.statistics)
            .finish_non_exhaustive()
    }
}
impl InstanceRefitCandidate {
    pub fn base_scene(&self) -> &Arc<PreparedScene> {
        &self.base
    }
    pub fn retained_cpu_bytes(&self) -> TraceResult<usize> {
        layout_bytes(
            size_of::<Self>(),
            &[
                (self.nodes.capacity(), size_of::<GpuBvhNode>()),
                (self.instances.capacity(), size_of::<GpuInstance>()),
                (self.lights.capacity(), size_of::<GpuLight>()),
            ],
        )
    }
    pub fn bounds(&self) -> [[f32; 3]; 2] {
        [self.bounds_min, self.bounds_max]
    }
    pub fn dynamic_digest(&self) -> [u8; 32] {
        self.dynamic_digest
    }
    pub fn statistics(&self) -> InstanceRefitStatistics {
        self.statistics
    }
}

fn layout_bytes(mut bytes: usize, arrays: &[(usize, usize)]) -> TraceResult<usize> {
    for &(count, element) in arrays {
        bytes = bytes
            .checked_add(
                count
                    .checked_mul(element)
                    .ok_or("instance refit byte count overflow")?,
            )
            .ok_or("instance refit byte count overflow")?;
    }
    Ok(bytes)
}
fn tlas_count(scene: &PreparedScene) -> TraceResult<usize> {
    scene
        .nodes
        .len()
        .checked_sub(scene.tlas_root as usize)
        .ok_or("invalid TLAS root".into())
}
fn admit_candidate_peak(
    base_bytes: usize,
    estimate: InstanceRefitCandidateEstimate,
    maximum_incremental_peak_bytes: usize,
) -> TraceResult<()> {
    let global_peak = base_bytes
        .checked_add(estimate.managed_peak_bytes)
        .ok_or("instance refit byte count overflow")?;
    if estimate.managed_peak_bytes > maximum_incremental_peak_bytes || global_peak > MAX_CPU_BYTES {
        return Err(
            "instance refit candidate exceeds admitted incremental or global CPU peak budget"
                .into(),
        );
    }
    Ok(())
}
fn checked_inputs(
    scene: &PreparedScene,
    worlds: &[Matrix4],
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<InstanceRefitEstimate> {
    check()?;
    if worlds.len() != scene.instances.len() || scene.instance_local_bounds.len() != worlds.len() {
        return Err("instance refit requires the complete frozen membership".into());
    }
    scene.estimate_instance_refit()
}
fn copy_checked<T: Copy>(source: &[T], check: &dyn Fn() -> TraceResult<()>) -> TraceResult<Vec<T>> {
    check()?;
    let mut result = memory::reserved(source.len())?;
    for chunk in source.chunks(1024) {
        check()?;
        result.extend_from_slice(chunk);
    }
    Ok(result)
}

struct RefitPayload {
    nodes: Vec<GpuBvhNode>,
    instances: Vec<GpuInstance>,
    lights: Vec<GpuLight>,
    bounds: Bounds,
    light_power: [f32; 2],
}
struct RefitWork {
    statistics: InstanceRefitStatistics,
    /// Exclusive no-op avoids unnecessary output copies. Candidate callers copy
    /// the original three payloads after the temporary transform arrays retire.
    payload: Option<RefitPayload>,
}

/// Sole transform/TLAS/emitter/proposal algorithm for both public operations.
/// All arrays are exact reserved layouts covered by their callers' admission.
fn compute_refit(
    base: &PreparedScene,
    worlds: &[Matrix4],
    estimate: InstanceRefitEstimate,
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<RefitWork> {
    // Split retained GPU payload from temporary bounds: 160N + 24N replaces
    // M46's 184N tuple allocation without changing its exclusive peak estimate.
    let mut instances = memory::reserved(base.instances.len())?;
    let mut instance_bounds = memory::reserved(base.instances.len())?;
    let mut bounds = Bounds::empty();
    let mut changed_instances = 0;
    for (old, local) in base.instances.iter().zip(&base.instance_local_bounds) {
        check()?;
        let absolute = *worlds
            .get(old.meta[3] as usize)
            .ok_or("invalid source instance ordinal")?;
        let (world, gpu) = pack_instance_transform(absolute, base.origin, old.meta)?;
        // Original material/root metadata is passed through unchanged by this
        // worker. Thin state is base-owned; only the new packed world is checked.
        // Any error precedes all candidate/exclusive installation.
        base.thin_state
            .check_refit_instance(old.meta[3], &absolute, &gpu)?;
        let mut item = Bounds::empty();
        for corner in local.corners() {
            let point = point64(world, corner);
            if point.iter().any(|v| !v.is_finite() || v.abs() > 1e8) {
                return Err(
                    "instance refit exceeds fixed-origin precision budget; rebuild required".into(),
                );
            }
            item.add(point.map(|v| v as f32));
        }
        bounds = bounds.union(item);
        changed_instances += usize::from(bytemuck::bytes_of(old) != bytemuck::bytes_of(&gpu));
        instances.push(gpu);
        instance_bounds.push(item);
    }
    if (0..3).any(|i| bounds.max[i] as f64 - bounds.min[i] as f64 > 1e8) {
        return Err("scene extent exceeds precision budget".into());
    }
    check()?;
    if changed_instances == 0 {
        return Ok(RefitWork {
            statistics: InstanceRefitStatistics {
                changed_instances: 0,
                refitted_nodes: 0,
                updated_emitters: 0,
                estimate,
            },
            payload: None,
        });
    }
    // Closed glass and SSS retain geometry/containment, camera bounds and
    // absorption-offset qualification from their prepared transforms. Refit
    // cannot renew those facts. Keep exact packed no-ops, reject changed poses
    // before either public operation can install a candidate or mutate a scene.
    if base.has_solid() {
        return Err(
            "Closed-medium (solid glass/subsurface) refit requires fresh geometry/containment qualification"
                .into(),
        );
    }
    // prepare appends TLAS after every BLAS, in parent-before-child order.
    let root = base.tlas_root as usize;
    let mut nodes = copy_checked(&base.nodes[root..], check)?;
    let mut node_bounds = memory::reserved(nodes.len())?;
    while node_bounds.len() < nodes.len() {
        check()?;
        node_bounds.resize((node_bounds.len() + 1024).min(nodes.len()), Bounds::empty());
    }
    for i in (0..nodes.len()).rev() {
        check()?;
        let node = nodes[i];
        let mut b = Bounds::empty();
        if node.links[3] != 0 {
            let start = node.links[2] as usize;
            let end = start
                .checked_add(node.links[3] as usize)
                .ok_or("invalid TLAS leaf")?;
            for item in instance_bounds.get(start..end).ok_or("invalid TLAS leaf")? {
                b = b.union(*item);
            }
        } else {
            for child in &node.links[..2] {
                let local = (*child as usize)
                    .checked_sub(root)
                    .ok_or("TLAS child references BLAS")?;
                if local <= i {
                    return Err("invalid TLAS child order".into());
                }
                b = b.union(*node_bounds.get(local).ok_or("invalid TLAS child")?);
            }
        }
        node_bounds[i] = b;
        let epsilon = b
            .min
            .iter()
            .chain(&b.max)
            .map(|v| v.abs())
            .fold(1f32, f32::max)
            * 2e-6;
        for axis in 0..3 {
            let min = b.min[axis] - epsilon;
            let max = b.max[axis] + epsilon;
            if !min.is_finite() || !max.is_finite() || min > max {
                return Err("invalid refitted TLAS bounds".into());
            }
            nodes[i].min[axis] = min;
            nodes[i].max[axis] = max;
        }
    }
    let mut lights = memory::reserved(base.lights.len())?;
    let mut updated_emitters = 0;
    for old in &base.lights {
        check()?;
        let mut light = *old;
        if light.meta[0] == 4 {
            let instance = *instances
                .get(light.meta[1] as usize)
                .ok_or("invalid emitter instance")?;
            let tri = base
                .triangles
                .get(light.meta[2] as usize)
                .ok_or("invalid emitter triangle")?;
            let p = tri
                .positions
                .map(|p| point_rows(instance.world, [p[0], p[1], p[2]]));
            let area = 0.5 * len(cross(sub(p[1], p[0]), sub(p[2], p[0])));
            if p.iter().flatten().any(|v| !v.is_finite()) || !area.is_finite() || area <= 1e-16 {
                return Err("degenerate transformed emitter".into());
            }
            light.p0 = v4(p[0], 0.);
            light.p1 = v4(p[1], 0.);
            light.p2 = v4(p[2], 0.);
            light.emission[3] = area;
            // Restore sidedness before normalizing: the previous meta.w is CDF.
            light.meta[3] = base.materials[instance.meta[1] as usize].flags[0];
            updated_emitters += 1;
        }
        lights.push(light);
    }
    let (weights, projected_area) = lights::proposal_weights(base, &lights, bounds, check)?;
    let light_power = lights::normalize(
        &mut lights,
        &weights,
        base.environment_integral * projected_area * base.env_intensity as f64,
        check,
    )?;
    check()?;
    Ok(RefitWork {
        statistics: InstanceRefitStatistics {
            changed_instances,
            refitted_nodes: nodes.len(),
            updated_emitters,
            estimate,
        },
        payload: Some(RefitPayload {
            nodes,
            instances,
            lights,
            bounds,
            light_power,
        }),
    })
}

/// Length-delimited, little-endian dynamic payload bytes. No base data/identity,
/// capacity, pointer, statistics or source matrices enter this transient key.
fn dynamic_digest(
    nodes: &[GpuBvhNode],
    instances: &[GpuInstance],
    lights: &[GpuLight],
    bounds: Bounds,
    light_power: [f32; 2],
    check: &dyn Fn() -> TraceResult<()>,
) -> TraceResult<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"cell-pathtrace-instance-dynamic-v1\0");
    for payload in [
        bytemuck::cast_slice::<_, u8>(nodes),
        bytemuck::cast_slice::<_, u8>(instances),
        bytemuck::cast_slice::<_, u8>(lights),
    ] {
        hash.update((payload.len() as u64).to_le_bytes());
        for chunk in payload.chunks(4096) {
            check()?;
            #[cfg(target_endian = "little")]
            hash.update(chunk);
            #[cfg(target_endian = "big")]
            for word in chunk.chunks_exact(4) {
                hash.update(u32::from_ne_bytes(word.try_into().unwrap()).to_le_bytes());
            }
        }
    }
    for value in bounds.min.into_iter().chain(bounds.max).chain(light_power) {
        hash.update(value.to_bits().to_le_bytes());
    }
    check()?;
    Ok(hash.finalize().into())
}

impl PreparedScene {
    pub fn estimate_instance_refit(&self) -> TraceResult<InstanceRefitEstimate> {
        // M46's exclusive semantics are unchanged: retained base plus temporary
        // arrays, excluding stack/container values. Splitting tuples adds no bytes.
        let scratch_bytes = layout_bytes(
            0,
            &[
                (
                    tlas_count(self)?,
                    size_of::<GpuBvhNode>() + size_of::<Bounds>(),
                ),
                (
                    self.instances.len(),
                    size_of::<GpuInstance>() + size_of::<Bounds>(),
                ),
                (self.lights.len(), size_of::<GpuLight>() + size_of::<f64>()),
            ],
        )?;
        let retained_bytes = self.retained_cpu_bytes()?;
        let managed_peak_bytes = retained_bytes
            .checked_add(scratch_bytes)
            .ok_or("instance refit byte count overflow")?;
        Ok(InstanceRefitEstimate {
            retained_bytes,
            scratch_bytes,
            managed_peak_bytes,
        })
    }

    pub fn estimate_instance_refit_candidate(&self) -> TraceResult<InstanceRefitCandidateEstimate> {
        let tlas = tlas_count(self)?;
        let retained_bytes = layout_bytes(
            size_of::<InstanceRefitCandidate>(),
            &[
                (tlas, size_of::<GpuBvhNode>()),
                (self.instances.len(), size_of::<GpuInstance>()),
                (self.lights.len(), size_of::<GpuLight>()),
            ],
        )?;
        let scratch_bytes = layout_bytes(
            0,
            &[
                (tlas, size_of::<Bounds>()),
                (self.instances.len(), size_of::<Bounds>()),
                (self.lights.len(), size_of::<f64>()),
            ],
        )?;
        let managed_peak_bytes = retained_bytes
            .checked_add(scratch_bytes)
            .ok_or("instance refit byte count overflow")?;
        Ok(InstanceRefitCandidateEstimate {
            retained_bytes,
            scratch_bytes,
            managed_peak_bytes,
        })
    }

    /// Prepare a candidate from complete absolute transforms in source order.
    /// The caller admits incremental memory; this also enforces the existing
    /// 512MiB bound for base plus incremental peak. Failure never mutates base.
    /// Closed glass/SSS scenes accept exact packed no-ops only; changed poses
    /// require fresh preparation to renew geometry/containment qualification.
    pub fn prepare_instance_refit(
        base: &Arc<Self>,
        worlds: &[Matrix4],
        maximum_incremental_peak_bytes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<InstanceRefitCandidate> {
        let check = || {
            if cancelled() {
                Err("instance refit cancelled".into())
            } else {
                Ok(())
            }
        };
        let statistics_estimate = checked_inputs(base, worlds, &check)?;
        let estimate = base.estimate_instance_refit_candidate()?;
        admit_candidate_peak(
            statistics_estimate.retained_bytes,
            estimate,
            maximum_incremental_peak_bytes,
        )?;
        let work = compute_refit(base, worlds, statistics_estimate, &check)?;
        let payload = match work.payload {
            Some(payload) => payload,
            None => RefitPayload {
                // A base-return candidate is meaningful even when another GPU
                // state is active. Preserve the original base payload bytes.
                nodes: copy_checked(&base.nodes[base.tlas_root as usize..], &check)?,
                instances: copy_checked(&base.instances, &check)?,
                lights: copy_checked(&base.lights, &check)?,
                bounds: Bounds {
                    min: base.bounds_min,
                    max: base.bounds_max,
                },
                light_power: base.light_power,
            },
        };
        let digest = dynamic_digest(
            &payload.nodes,
            &payload.instances,
            &payload.lights,
            payload.bounds,
            payload.light_power,
            &check,
        )?;
        let candidate = InstanceRefitCandidate {
            base: Arc::clone(base),
            nodes: payload.nodes,
            instances: payload.instances,
            lights: payload.lights,
            bounds_min: payload.bounds.min,
            bounds_max: payload.bounds.max,
            light_power: payload.light_power,
            dynamic_digest: digest,
            statistics: work.statistics,
        };
        debug_assert_eq!(candidate.retained_cpu_bytes()?, estimate.retained_bytes);
        Ok(candidate)
    }

    /// Internal initial-state key; avoids allocating a no-op candidate just to
    /// initialize a consumer. Arc identity still binds this digest to its base.
    #[cfg(test)]
    pub(in crate::pathtrace) fn instance_dynamic_digest(&self) -> [u8; 32] {
        dynamic_digest(
            &self.nodes[self.tlas_root as usize..],
            &self.instances,
            &self.lights,
            Bounds {
                min: self.bounds_min,
                max: self.bounds_max,
            },
            self.light_power,
            &|| Ok(()),
        )
        .expect("uncancelled dynamic digest has no fallible work")
    }

    /// The original exclusive operation. All fallible work precedes commit;
    /// existing typed/packed allocations and M46's admission meaning are retained.
    /// Closed glass/SSS scenes require fresh preparation for changed poses.
    pub fn refit_instances_with_cancel(
        &mut self,
        worlds: &[Matrix4],
        maximum_peak_bytes: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<InstanceRefitStatistics> {
        let check = || {
            if cancelled() {
                Err("instance refit cancelled".into())
            } else {
                Ok(())
            }
        };
        let estimate = checked_inputs(self, worlds, &check)?;
        if estimate.managed_peak_bytes > maximum_peak_bytes.min(MAX_CPU_BYTES) {
            return Err("instance refit exceeds admitted CPU peak budget".into());
        }
        let work = compute_refit(self, worlds, estimate, &check)?;
        let Some(payload) = work.payload else {
            return Ok(work.statistics);
        };
        // All allocations, validation and cancellation finished in the worker.
        let root = self.tlas_root as usize;
        self.nodes[root..].copy_from_slice(&payload.nodes);
        self.instances.copy_from_slice(&payload.instances);
        self.lights.copy_from_slice(&payload.lights);
        self.bounds_min = payload.bounds.min;
        self.bounds_max = payload.bounds.max;
        self.light_power = payload.light_power;
        let node_start = self.record_offsets[0] as usize + root * size_of::<GpuBvhNode>() / 16;
        self.records[node_start..node_start + payload.nodes.len() * size_of::<GpuBvhNode>() / 16]
            .copy_from_slice(bytemuck::cast_slice(&payload.nodes));
        for (start, bytes) in [
            (
                self.record_offsets[1] as usize,
                bytemuck::cast_slice::<GpuInstance, [u32; 4]>(&self.instances),
            ),
            (
                self.record_offsets[3] as usize,
                bytemuck::cast_slice::<GpuLight, [u32; 4]>(&self.lights),
            ),
        ] {
            self.records[start..start + bytes.len()].copy_from_slice(bytes);
        }
        Ok(work.statistics)
    }
}

#[cfg(test)]
#[path = "refit_tests.rs"]
mod tests;
