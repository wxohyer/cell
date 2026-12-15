//! Projected work for the joint camera only. The solver, opaque-depth
//! remarch and actual GPU time are deliberately outside this estimate.

const MAX_REDUCED_PIXELS: u64 = 2048 * 2048; // 32 MiB of linear premultiplied RGBA16F.
const MAX_DIVISOR: u32 = 4;
const MIN_RAYS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JointCameraStats {
    /// Finest authored / quality-tier request.
    pub base_divisor: u32,
    /// After adaptation. A large intermediate may still fall back to direct rendering.
    pub requested_divisor: u32,
    /// Actual sky-ray divisor and extent; opaque depth always uses full-resolution rays.
    pub divisor: u32,
    pub size: [u32; 2],
    pub sample_target: Option<u64>,
    pub baseline_samples: u64,
    pub estimated_samples: u64,
    /// The minimum legal steps and resolution still exceed the target.
    pub over_target: bool,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Demand {
    pub pixels: f32,
    pub limit: u32,
}

pub(super) fn resolution(size: [u32; 2], requested: u32) -> (u32, [u32; 2]) {
    let divisor = requested.clamp(1, MAX_DIVISOR);
    let reduced = size.map(|n| n.div_ceil(divisor));
    if u64::from(reduced[0]) * u64::from(reduced[1]) > MAX_REDUCED_PIXELS {
        (1, size)
    } else {
        (divisor, reduced)
    }
}

pub(super) fn plan(
    size: [u32; 2],
    base: u32,
    demands: &mut [Demand],
    target: Option<u64>,
    previous: Option<u32>,
) -> JointCameraStats {
    let full = f64::from(size[0]) * f64::from(size[1]);
    let pixels = |d: &Demand, [w, h]: [u32; 2]| -> u64 {
        let fraction = if d.pixels.is_finite() {
            (f64::from(d.pixels) / full).clamp(0., 1.)
        } else {
            1.
        };
        (fraction * f64::from(w) * f64::from(h)).ceil() as u64
    };
    let estimate = |extent, inputs: &[Demand], floor: bool| {
        inputs.iter().fold(0u64, |total, d| {
            let limit = if floor {
                d.limit.min(MIN_RAYS)
            } else {
                d.limit
            };
            total.saturating_add(pixels(d, extent).saturating_mul(u64::from(limit)))
        })
    };
    let cost = |divisor| estimate(resolution(size, divisor).1, demands, false);
    let baseline = cost(base);
    // Keep at least half the LOD steps when possible. Restore the next
    // finer image only below 1.5x, so a small camera motion cannot alternate
    // allocations around a 2x boundary. Never raise the author's resolution.
    let mut request = base;
    let visible = demands.iter().filter(|d| d.pixels > 0.).count();
    let target = target.filter(|_| visible >= 2);
    if let Some(goal) = target {
        let minimum = |divisor| estimate(resolution(size, divisor).1, demands, true);
        request = previous.unwrap_or(base).clamp(base, MAX_DIVISOR);
        while request > base
            && cost(request - 1) <= goal.saturating_add(goal / 2)
            && minimum(request - 1) <= goal
        {
            request -= 1;
        }
        while request < MAX_DIVISOR
            && (cost(request) > goal.saturating_mul(2) || minimum(request) > goal)
        {
            request += 1;
        }
        let total = cost(request);
        if total > goal {
            // Preserve each domain's eight-step floor, then share the
            // remaining budget in proportion to its projected above-floor work.
            // Integer arithmetic makes rounding independent of domain order.
            let floor = minimum(request);
            let spare = goal.saturating_sub(floor);
            let elastic = (total - floor).max(1);
            for d in demands.iter_mut() {
                if d.limit > MIN_RAYS && d.pixels > 0. {
                    let extra = u128::from(d.limit - MIN_RAYS) * u128::from(spare);
                    d.limit = MIN_RAYS + (extra / u128::from(elastic)) as u32;
                }
            }
        }
    }
    let (divisor, extent) = resolution(size, request);
    let estimated = estimate(extent, demands, false);
    JointCameraStats {
        base_divisor: base,
        requested_divisor: request,
        divisor,
        size: extent,
        sample_target: target,
        baseline_samples: baseline,
        estimated_samples: estimated,
        over_target: target.is_some_and(|t| estimated > t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(limit: u32) -> Demand {
        Demand {
            pixels: 10_000.,
            limit,
        }
    }

    #[test]
    fn fire_joint_budget_keeps_fixed_single_and_hidden_media_at_authored_limits() {
        let mut d = [full(128), full(64)];
        let fixed = plan([100; 2], 2, &mut d, None, Some(4));
        assert_eq!((fixed.divisor, fixed.size), (2, [50; 2]));
        assert_eq!(fixed.baseline_samples, 480_000);
        assert_eq!(fixed.estimated_samples, fixed.baseline_samples);
        d[1].pixels = 0.;
        let one = plan([100; 2], 2, &mut d, Some(1), Some(4));
        assert_eq!(
            (one.divisor, one.estimated_samples, d[0].limit),
            (2, 320_000, 128)
        );
        assert_eq!(d[1].limit, 64);
        assert!(one.sample_target.is_none());
    }

    #[test]
    fn fire_joint_budget_reduces_actual_extent_and_shares_elastic_steps() {
        let mut d = [full(128), full(64)];
        let mut reversed = [d[1], d[0]];
        let p = plan([100; 2], 2, &mut d, Some(65_000), None);
        assert_eq!(p, plan([100; 2], 2, &mut reversed, Some(65_000), None));
        assert_eq!((p.divisor, p.size), (4, [25; 2]));
        assert_eq!(d.map(|v| v.limit), [68, 36]);
        assert_eq!(reversed.map(|v| v.limit), [36, 68]);
        assert_eq!(p.estimated_samples, 65_000);
        assert!(!p.over_target);
        let floor = plan([100; 2], 2, &mut d, Some(1), None);
        assert!(floor.over_target);
        assert_eq!(floor.estimated_samples, 10_000);
        assert_eq!(d.map(|v| v.limit), [8; 2]);
    }

    #[test]
    fn fire_joint_budget_hysteresis_preserves_odd_extents_and_rejects_oversize_targets() {
        let run = |previous, target| {
            plan(
                [100; 2],
                2,
                &mut [full(64); 2],
                Some(target),
                Some(previous),
            )
            .divisor
        };
        assert_eq!(run(2, 180_000), 2);
        assert_eq!(run(3, 180_000), 3);
        assert_eq!(run(3, 220_000), 2);
        assert_eq!(run(2, 150_000), 3);
        assert_eq!(resolution([67, 65], 3), (3, [23, 22]));
        assert_eq!(resolution([4096; 2], 2), (2, [2048; 2]));
        assert_eq!(resolution([4097, 4096], 2), (1, [4097, 4096]));
        assert_eq!(resolution([8193; 2], 4), (1, [8193; 2]));
        assert_eq!(run(4, u64::MAX), 2);
        let floor = plan([100; 2], 2, &mut [full(8); 2], Some(35_000), None);
        assert_eq!(floor.divisor, 3);
        assert!(!floor.over_target);
    }

    #[test]
    fn fire_joint_budget_interactive_at_full_hd_preserves_fixed_capture() {
        let mut d = [Demand {
            pixels: 1920. * 1080.,
            limit: 128,
        }; 4];
        let capture = plan([1920, 1080], 2, &mut d, None, None);
        assert_eq!(capture.size, [960, 540]);
        assert_eq!(d.map(|v| v.limit), [128; 4]);
        let editor = plan([1920, 1080], 2, &mut d, Some(96_000_000), None);
        assert_eq!(editor.size, [640, 360]);
        assert_eq!(d.map(|v| v.limit), [104; 4]);
        assert_eq!(editor.estimated_samples, 95_846_400);
        assert!(!editor.over_target);
    }
}
