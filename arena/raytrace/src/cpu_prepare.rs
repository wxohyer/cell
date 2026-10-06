//! Host admission for the portable tracing preparation algorithm.
use crate::{
    cpu_budget::CpuBudget,
    input::{TraceResult, TraceScene},
    prepare::{self, PreparedScene},
};
use std::{mem::size_of, sync::Arc};

pub fn prepare_with_budget(
    scene: &TraceScene,
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Arc<PreparedScene>> {
    // The same two temporary arrays as the formal counting pass; no scan
    // allocation happens before this reservation. The core validates its limits.
    let counting_bytes = scene
        .meshes
        .len()
        .checked_mul(size_of::<usize>())
        .and_then(|v| {
            scene
                .materials
                .len()
                .checked_mul(4 * size_of::<(usize, u8, bool)>())
                .and_then(|k| v.checked_add(k))
        })
        .ok_or("CPU counting layout overflow")?;
    let counting = budget.reserve(counting_bytes).map_err(|e| e.to_string())?;
    let estimate = prepare::estimate_preparation_with_cancel(scene, cancelled)?;
    drop(counting);
    let arc_header = 2 * size_of::<usize>();
    let peak = estimate
        .managed_peak_bytes
        .checked_add(arc_header)
        .ok_or("CPU preparation layout overflow")?;
    let mut reservation = budget.reserve(peak).map_err(|e| e.to_string())?;
    let prepared = Arc::new(prepare::prepare_with_cancel(scene, cancelled)?);
    if cancelled() {
        return Err("preparation cancelled".into());
    }
    let retained = prepared
        .retained_cpu_bytes()?
        .checked_add(arc_header)
        .ok_or("CPU preparation layout overflow")?;
    reservation
        .bind_arc(&prepared, retained)
        .map_err(|e| e.to_string())?;
    Ok(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_prepared_arc_blocks_new_admission_until_every_owner_drops() {
        let scene = crate::samples::cornell_box();
        let estimate = prepare::estimate_preparation(&scene).unwrap();
        let budget = CpuBudget::new(estimate.managed_peak_bytes + 2 * size_of::<usize>());
        let prepared = prepare_with_budget(&scene, &budget, &|| false).unwrap();
        let retained = prepared.retained_cpu_bytes().unwrap() + 2 * size_of::<usize>();
        assert_eq!(budget.stats().unwrap().used, retained);
        let consumer = prepared.clone();
        drop(prepared);
        assert!(prepare_with_budget(&scene, &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, retained);
        assert_eq!(consumer.triangle_count(), estimate.triangles);
        drop(consumer);
        assert_eq!(budget.stats().unwrap().used, 0);
        let replacement = prepare_with_budget(&scene, &budget, &|| false).unwrap();
        drop(replacement);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn cancelled_preparation_and_invalid_source_refund_reservations() {
        let mut scene = crate::samples::cornell_box();
        let budget = CpuBudget::new(16 * 1024 * 1024);
        assert!(prepare_with_budget(&scene, &budget, &|| true).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
        scene.meshes[0].geometry.positions[0][0] = f32::NAN;
        assert!(prepare_with_budget(&scene, &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 0);
    }
}
