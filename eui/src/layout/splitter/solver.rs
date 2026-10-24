//! Bounded water filling. Infeasible limits degrade explicitly, never overflow the slot.

pub(super) fn solve(
    wanted: &[f32],
    low: &[f32],
    high: &[f32],
    total: f32,
    open: &[bool],
) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let total = total.max(0.) as f64;
    let mut lo: Vec<f64> = low.iter().map(|v| *v as f64).collect();
    let mut hi: Vec<f64> = high.iter().map(|v| (*v as f64).min(total)).collect();
    let sum: f64 = lo.iter().sum();
    if sum > total && sum > 0. {
        for v in &mut lo {
            *v *= total / sum;
        }
    }
    for (h, l) in hi.iter_mut().zip(&lo) {
        *h = h.max(*l);
    }
    let maximum: f64 = hi.iter().sum();
    if maximum < total
        && let Some(i) = open.iter().rposition(|v| *v)
    {
        hi[i] += total - maximum;
    }
    let mut values: Vec<f64> = wanted
        .iter()
        .enumerate()
        .map(|(i, v)| (*v as f64).clamp(lo[i], hi[i]))
        .collect();
    for _ in 0..=wanted.len() {
        let delta = total - values.iter().sum::<f64>();
        if delta.abs() < 1e-8 {
            break;
        }
        let eligible: Vec<usize> = (0..values.len())
            .filter(|i| {
                if delta > 0. {
                    values[*i] < hi[*i]
                } else {
                    values[*i] > lo[*i]
                }
            })
            .collect();
        if eligible.is_empty() {
            break;
        }
        let share = delta / eligible.len() as f64;
        for i in eligible {
            values[i] = (values[i] + share).clamp(lo[i], hi[i]);
        }
    }
    (
        values.into_iter().map(|v| v as f32).collect(),
        lo.into_iter().map(|v| v as f32).collect(),
        hi.into_iter().map(|v| v as f32).collect(),
    )
}
