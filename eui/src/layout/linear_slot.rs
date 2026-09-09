//! Parent-owned item policy for horizontal and vertical flow layouts.

use super::slot::{Align, ItemLayout, LayoutError};

/// A linear child's requested size, margins, growth and cross-axis alignment.
/// Positive growth requires the child's requested main-axis length to be Auto.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinearSlot {
    pub item: ItemLayout,
    pub grow: f32,
    pub cross_align: Align,
}

impl LinearSlot {
    pub fn validate(&self) -> Result<(), LayoutError> {
        self.item.validate()?;
        if !self.grow.is_finite() || self.grow < 0.0 {
            return Err(LayoutError::new("grow", "must be finite and nonnegative"));
        }
        self.cross_align.validate()
    }
}

/// Placement of positive free space after fixed sizes, growth and spacing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinearDistribution {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

/// Weighted water filling with hard bounds. Each round freezes at least one
/// item, so the redistribution has at most `limits.len()` rounds. There is no
/// shrink phase: insufficient space deliberately overflows at the minima.
pub(crate) fn distribute_grow(
    space: f64,
    limits: &[(f32, f32, Option<f32>)],
) -> Result<Vec<f32>, LayoutError> {
    if !space.is_finite() {
        return Err(LayoutError::new("grow.space", "must be finite"));
    }
    let mut result = vec![0.0f64; limits.len()];
    for &(weight, min, max) in limits {
        if !weight.is_finite()
            || weight <= 0.0
            || !min.is_finite()
            || min < 0.0
            || max.is_some_and(|max| !max.is_finite() || max < min)
        {
            return Err(LayoutError::new(
                "grow.limits",
                "invalid weight or size limits",
            ));
        }
    }
    let minima: f64 = limits.iter().map(|(_, min, _)| f64::from(*min)).sum();
    if space <= minima {
        return Ok(limits.iter().map(|(_, min, _)| *min).collect());
    }
    let mut active: Vec<usize> = (0..limits.len()).collect();
    let mut remaining = space;
    while !active.is_empty() {
        let weight: f64 = active.iter().map(|&index| f64::from(limits[index].0)).sum();
        let candidates: Vec<(usize, f64, f64)> = active
            .iter()
            .map(|&index| {
                let (grow, min, max) = limits[index];
                let share = remaining.max(0.0) * f64::from(grow) / weight;
                let clamped = share
                    .max(f64::from(min))
                    .min(max.map_or(f64::INFINITY, f64::from));
                (index, share, clamped)
            })
            .collect();
        let clamped_total: f64 = candidates.iter().map(|(_, _, value)| *value).sum();
        if clamped_total == remaining
            || candidates
                .iter()
                .all(|(_, share, clamped)| share == clamped)
        {
            for (index, _, clamped) in candidates {
                result[index] = clamped;
            }
            break;
        }
        // Freezing min and max violations simultaneously can overallocate one
        // of the surviving items. Only freeze the side causing the imbalance.
        let freeze_min = clamped_total > remaining;
        let mut frozen = Vec::new();
        for (index, share, clamped) in candidates {
            if (freeze_min && clamped > share) || (!freeze_min && clamped < share) {
                result[index] = clamped;
                remaining -= clamped;
                frozen.push(index);
            }
        }
        if frozen.is_empty() {
            return Err(LayoutError::new("grow", "redistribution made no progress"));
        }
        active.retain(|index| !frozen.contains(index));
    }
    result
        .into_iter()
        .map(|value| {
            if value > f64::from(f32::MAX) || !value.is_finite() {
                Err(LayoutError::new("grow", "result is not representable"))
            } else {
                Ok(value as f32)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growth_redistributes_after_a_maximum_freezes() {
        assert_eq!(
            distribute_grow(600.0, &[(1.0, 0.0, Some(100.0)), (1.0, 0.0, None)]).unwrap(),
            vec![100.0, 500.0]
        );
    }

    #[test]
    fn simultaneous_minimum_and_maximum_do_not_freeze_the_wrong_item() {
        assert_eq!(
            distribute_grow(
                100.0,
                &[(1.0, 40.0, None), (1.0, 0.0, Some(1.0)), (1.0, 0.0, None)]
            )
            .unwrap(),
            vec![49.5, 1.0, 49.5]
        );
    }

    #[test]
    fn minimum_overflow_and_finite_maxima_leave_no_implicit_shrink() {
        assert_eq!(
            distribute_grow(10.0, &[(1.0, 30.0, None), (1.0, 40.0, None)]).unwrap(),
            vec![30.0, 40.0]
        );
        assert_eq!(
            distribute_grow(100.0, &[(1.0, 0.0, Some(20.0)), (1.0, 0.0, Some(30.0))]).unwrap(),
            vec![20.0, 30.0]
        );
    }

    #[test]
    fn slot_rejects_invalid_growth() {
        for grow in [-1.0, f32::NAN, f32::INFINITY] {
            assert!(
                LinearSlot {
                    grow,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
    }
}
