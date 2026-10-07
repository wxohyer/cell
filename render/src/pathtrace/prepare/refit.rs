//! Atomic CPU-only instance refit of one exclusive prepared snapshot.
use super::*;
use std::mem::size_of;

/// Layout admission for the existing snapshot plus all refit candidates.
/// Excludes borrowed matrices, allocator bookkeeping, stack and GPU resources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceRefitEstimate {
    pub retained_bytes: usize,
    pub scratch_bytes: usize,
    pub managed_peak_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceRefitStatistics {
    /// Instances whose packed GPU matrix/sign bytes changed.
    pub changed_instances: usize,
    /// TLAS nodes recomputed; historical BLAS build statistics are unchanged.
    pub refitted_nodes: usize,
    /// All emitter records recomputed, not only records with changed bytes.
    pub updated_emitters: usize,
    pub estimate: InstanceRefitEstimate,
}

impl PreparedScene {
    pub fn estimate_instance_refit(&self) -> TraceResult<InstanceRefitEstimate> {
        let root = self.tlas_root as usize;
        let tlas = self
            .nodes
            .len()
            .checked_sub(root)
            .ok_or("invalid TLAS root")?;
        let mut scratch_bytes = 0usize;
        for (count, element) in [
            (tlas, size_of::<GpuBvhNode>() + size_of::<Bounds>()),
            (self.instances.len(), size_of::<(Bounds, GpuInstance)>()),
            (self.lights.len(), size_of::<GpuLight>() + size_of::<f64>()),
        ] {
            scratch_bytes = scratch_bytes
                .checked_add(
                    count
                        .checked_mul(element)
                        .ok_or("instance refit byte count overflow")?,
                )
                .ok_or("instance refit byte count overflow")?;
        }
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

    /// Refit transforms supplied in the original frozen source-instance order.
    /// This is derived render data, not an authoring command or GPU patch. Hosts
    /// must own the snapshot exclusively and admit its peak through their CPU
    /// owner before calling; existing GPU jobs keep their old immutable snapshot.
    /// Geometry, materials, lights, membership and topology changes need prepare.
    /// Origin/default camera stay fixed. No fallible work occurs after commit.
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
        check()?;
        if worlds.len() != self.instances.len() || self.instance_local_bounds.len() != worlds.len()
        {
            return Err("instance refit requires the complete frozen membership".into());
        }
        let estimate = self.estimate_instance_refit()?;
        if estimate.managed_peak_bytes > maximum_peak_bytes.min(MAX_CPU_BYTES) {
            return Err("instance refit exceeds admitted CPU peak budget".into());
        }
        let mut candidates = memory::reserved(self.instances.len())?;
        let mut bounds = Bounds::empty();
        let mut changed_instances = 0;
        for (old, local) in self.instances.iter().zip(&self.instance_local_bounds) {
            check()?;
            let absolute = *worlds
                .get(old.meta[3] as usize)
                .ok_or("invalid source instance ordinal")?;
            let (world, gpu) = pack_instance_transform(absolute, self.origin, old.meta)?;
            let mut item = Bounds::empty();
            for corner in local.corners() {
                let point = point64(world, corner);
                if point.iter().any(|v| !v.is_finite() || v.abs() > 1e8) {
                    return Err(
                        "instance refit exceeds fixed-origin precision budget; rebuild required"
                            .into(),
                    );
                }
                item.add(point.map(|v| v as f32));
            }
            bounds = bounds.union(item);
            changed_instances += usize::from(bytemuck::bytes_of(old) != bytemuck::bytes_of(&gpu));
            candidates.push((item, gpu));
        }
        if (0..3).any(|i| bounds.max[i] as f64 - bounds.min[i] as f64 > 1e8) {
            return Err("scene extent exceeds precision budget".into());
        }
        check()?;
        if changed_instances == 0 {
            return Ok(InstanceRefitStatistics {
                changed_instances: 0,
                refitted_nodes: 0,
                updated_emitters: 0,
                estimate,
            });
        }
        // prepare appends TLAS after every BLAS, in parent-before-child order.
        // Work only on that suffix and preserve every link and leaf payload range.
        let root = self.tlas_root as usize;
        let mut nodes = memory::reserved(self.nodes.len() - root)?;
        for chunk in self.nodes[root..].chunks(1024) {
            check()?;
            nodes.extend_from_slice(chunk);
        }
        // Keep unexpanded child bounds separately: parent padding must not
        // compound through tree depth. This scratch is part of the admission.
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
                for (item, _) in candidates.get(start..end).ok_or("invalid TLAS leaf")? {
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
        let mut light_candidates = memory::reserved(self.lights.len())?;
        let mut updated_emitters = 0;
        for old in &self.lights {
            check()?;
            let mut light = *old;
            if light.meta[0] == 4 {
                let instance = candidates
                    .get(light.meta[1] as usize)
                    .ok_or("invalid emitter instance")?
                    .1;
                let tri = self
                    .triangles
                    .get(light.meta[2] as usize)
                    .ok_or("invalid emitter triangle")?;
                let p = tri
                    .positions
                    .map(|p| point_rows(instance.world, [p[0], p[1], p[2]]));
                let area = 0.5 * len(cross(sub(p[1], p[0]), sub(p[2], p[0])));
                if p.iter().flatten().any(|v| !v.is_finite()) || !area.is_finite() || area <= 1e-16
                {
                    return Err("degenerate transformed emitter".into());
                }
                light.p0 = v4(p[0], 0.);
                light.p1 = v4(p[1], 0.);
                light.p2 = v4(p[2], 0.);
                light.emission[3] = area;
                // meta.w was overwritten by the previous proposal CDF. Restore
                // the authored sidedness marker before recomputing weights.
                light.meta[3] = self.materials[instance.meta[1] as usize].flags[0];
                updated_emitters += 1;
            }
            light_candidates.push(light);
        }
        let (weights, projected_area) =
            lights::proposal_weights(self, &light_candidates, bounds, &check)?;
        let light_power = lights::normalize(
            &mut light_candidates,
            &weights,
            self.environment_integral * projected_area * self.env_intensity as f64,
            &check,
        )?;
        check()?;
        // Atomic publication: all allocations, validation and cancellation are
        // finished. Existing typed/packed allocations are rewritten in place.
        self.nodes[root..].copy_from_slice(&nodes);
        for (into, (_, gpu)) in self.instances.iter_mut().zip(candidates) {
            *into = gpu;
        }
        self.lights.copy_from_slice(&light_candidates);
        self.bounds_min = bounds.min;
        self.bounds_max = bounds.max;
        self.light_power = light_power;
        let node_start = self.record_offsets[0] as usize + root * size_of::<GpuBvhNode>() / 16;
        self.records[node_start..node_start + nodes.len() * size_of::<GpuBvhNode>() / 16]
            .copy_from_slice(bytemuck::cast_slice(&nodes));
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
        Ok(InstanceRefitStatistics {
            changed_instances,
            refitted_nodes: nodes.len(),
            updated_emitters,
            estimate,
        })
    }
}

#[cfg(test)]
#[path = "refit_tests.rs"]
mod tests;
