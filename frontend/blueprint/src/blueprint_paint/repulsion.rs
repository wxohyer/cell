use blueprint_editor::PinType;
use math::Vec2;

use super::{
    REPULSION_TIP_RADIUS, WIRE_RING_WIDTH,
    pin::{FLOW_CORNER, FLOW_HALF, FLOW_STROKE},
};
use crate::pin_effects::PinRepulsionConfig;

#[derive(Clone, Copy)]
pub(crate) struct Repulsion {
    pub tip: Vec2,
    pub center: Vec2,
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contact {
    pos: Vec2,
    // The offset contour is a box swept by a disc. A data pin has a zero-size box.
    core: Vec2,
    radius: f32,
}

impl Contact {
    pub(crate) fn marker(pos: Vec2, ty: PinType, scale: f32, projected: bool, group: bool) -> Self {
        if group {
            return Self {
                pos,
                core: Vec2::ZERO,
                radius: (4. * scale).max(2.),
            };
        }
        let (core, radius) = if ty == PinType::Flow {
            (
                FLOW_HALF - Vec2::splat(FLOW_CORNER),
                FLOW_CORNER + FLOW_STROKE * 0.5,
            )
        } else {
            (Vec2::ZERO, if projected { 6.5 } else { 6.65 })
        };
        Self {
            pos,
            core: core * scale,
            radius: radius * scale,
        }
    }

    fn boundary_towards(self, point: Vec2) -> Vec2 {
        let d = point - self.pos;
        let base = self.pos
            + Vec2::new(
                d.x.clamp(-self.core.x, self.core.x),
                d.y.clamp(-self.core.y, self.core.y),
            );
        let normal = point - base;
        if normal.length() > 0.00001 {
            base + normal * (self.radius / normal.length())
        } else {
            self.pos - Vec2::new(self.core.x + self.radius, 0.)
        }
    }

    fn gap(self, p: Vec2) -> f32 {
        let d = p - self.pos;
        (d.x.abs() - self.core.x)
            .max(0.)
            .hypot((d.y.abs() - self.core.y).max(0.))
            - self.radius
    }

    // Distance from the marker center to contact along the pointer ray.
    fn extent(self, dir: Vec2) -> f32 {
        if self.core == Vec2::ZERO {
            return self.radius;
        }
        let u = Vec2::new(dir.x.abs(), dir.y.abs());
        let half = self.core + Vec2::splat(self.radius);
        if half.x * u.y <= self.core.y * u.x {
            return half.x / u.x;
        }
        if half.y * u.x <= self.core.x * u.y {
            return half.y / u.y;
        }
        let along = u.dot(self.core);
        along
            + (along * along + self.radius * self.radius - self.core.length_squared())
                .max(0.)
                .sqrt()
    }

    fn project(self, pointer: Vec2) -> (Vec2, f32) {
        let d = pointer.distance(self.pos);
        let dir = if d > 0.00001 {
            (pointer - self.pos) / d
        } else {
            Vec2::new(-1., 0.)
        };
        let extent = self.extent(dir);
        (
            if d < extent {
                self.pos + dir * extent
            } else {
                pointer
            },
            extent,
        )
    }

    fn constrain(self, pointer: Vec2, other: Self, a: Vec2, b: Vec2) -> Vec2 {
        let valid_a = other.gap(a) >= 0.;
        let valid_b = self.gap(b) >= 0.;
        if valid_a && (!valid_b || pointer.distance(a) <= pointer.distance(b)) {
            return a;
        }
        if valid_b {
            return b;
        }

        // Both projections are blocked. Walk the larger contour in both directions
        // from its blocked point to an exposed point, keeping the nearest crossing.
        let (outer, inner, blocked) = if self.radius >= other.radius {
            (self, other, a)
        } else {
            (other, self, b)
        };
        let start = blocked - outer.pos;
        let away = outer.pos - inner.pos;
        let start_angle = start.y.atan2(start.x);
        let end_angle = away.y.atan2(away.x);
        let sweep = (end_angle - start_angle).rem_euclid(std::f32::consts::TAU);
        let crossing = |mut high: f32| {
            let mut low = 0.;
            let at = |angle: f32| {
                let (sin, cos) = (start_angle + angle).sin_cos();
                let dir = Vec2::new(cos, sin);
                outer.pos + dir * outer.extent(dir)
            };
            for _ in 0..22 {
                let mid = (low + high) * 0.5;
                if inner.gap(at(mid)) < 0. {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            at(high)
        };
        let p = crossing(sweep);
        let q = crossing(sweep - std::f32::consts::TAU);
        if pointer.distance(p) <= pointer.distance(q) {
            p
        } else {
            q
        }
    }
}

impl Repulsion {
    pub fn new(
        pointer: Vec2,
        first: (Vec2, PinType),
        second: Option<(Vec2, PinType)>,
        scale: f32,
        config: PinRepulsionConfig,
    ) -> Self {
        let marker = |(pos, ty)| Contact::marker(pos, ty, scale, false, false);
        let a = marker(first);
        let b = second.map(marker);
        Self::solve(
            pointer,
            a,
            b,
            scale,
            config,
            std::iter::once(a).chain(b),
            None,
        )
    }

    pub(crate) fn solve(
        pointer: Vec2,
        first: Contact,
        second: Option<Contact>,
        scale: f32,
        config: PinRepulsionConfig,
        markers: impl Iterator<Item = Contact> + Clone,
        fusion_radius: Option<f32>,
    ) -> Self {
        let tip_radius =
            (fusion_radius.unwrap_or(REPULSION_TIP_RADIUS) + WIRE_RING_WIDTH * 0.5) * scale;
        let expand = |pin: Contact| Contact {
            radius: pin.radius + tip_radius + config.min_gap * scale,
            ..pin
        };
        let a = expand(first);
        let (mut tip, extent) = a.project(pointer);
        let pressure = |pin: Contact, extent: f32| {
            let range = config.range * scale;
            let t = ((range - pointer.distance(pin.pos)) / (range - extent).max(scale * 0.01))
                .clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let mut strength = pressure(a, extent);
        let b = second.map(expand);
        if let Some(b) = b {
            let (other, extent) = b.project(pointer);
            tip = a.constrain(pointer, b, tip, other);
            strength = strength.max(pressure(b, extent));
        }
        let mut center = tip.lerp(a.pos, 0.5);
        if let Some(b) = b {
            let ab = a.pos.distance(b.pos);
            let ta = tip.distance(a.pos);
            let tb = tip.distance(b.pos);
            // Barycentric incenter. For collinear centers the limit is the median.
            if ab > 0.0001 {
                center = tip + ((a.pos - tip) * tb + (b.pos - tip) * ta) / (ab + ta + tb);
            }
        }
        // Preserve a valid midpoint/incenter. Otherwise use a contour point in
        // the gap, checking the source and non-target markers as well.
        let cursor = Contact {
            pos: tip,
            core: Vec2::ZERO,
            radius: tip_radius,
        };
        let obstacles = std::iter::once(cursor).chain(markers);
        let free = |p| obstacles.clone().all(|pin| pin.gap(p) >= -0.0001);
        if !free(center) {
            let original = center;
            let candidates = obstacles
                .clone()
                .filter(|pin| pin.gap(original) < 0.)
                .map(|pin| pin.boundary_towards(original))
                .chain(
                    std::iter::once(first)
                        .chain(second)
                        .map(|pin| pin.boundary_towards(tip)),
                );
            if let Some(valid) = candidates
                .filter(|&p| free(p))
                .min_by(|a, b| a.distance(original).total_cmp(&b.distance(original)))
            {
                center = valid;
            } else {
                // Stacked nodes can completely cover the contact region.
                strength = 0.;
            }
        }
        Self {
            tip,
            center,
            strength,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin_effects::PinEffectsTuning;

    #[test]
    fn repulsion_ramps_up_to_contact_and_stops_there() {
        let solve = |x| {
            Repulsion::new(
                Vec2::new(x, 0.),
                (Vec2::ZERO, PinType::Boolean),
                None,
                1.,
                PinEffectsTuning::DEFAULT.repulsion,
            )
        };
        assert_eq!(solve(20.).strength, 0.);
        assert!(solve(19.).strength < solve(16.).strength);
        assert!(solve(16.).strength < solve(13.).strength);
        assert_eq!(solve(1.).strength, 1.);
        assert!((solve(1.).tip.x - 13.25).abs() < 0.001);
        assert!((solve(1.).center.x - 6.65).abs() < 0.001);
    }

    #[test]
    fn repulsion_gap_includes_tangency_at_all_scales() {
        for scale in [0.25, 1., 3.] {
            for min_gap in [0., 0.5, 2.] {
                let mut config = PinEffectsTuning::DEFAULT.repulsion;
                config.min_gap = min_gap;
                for ty in [PinType::Boolean, PinType::Flow] {
                    let pin = Contact::marker(Vec2::ZERO, ty, scale, false, false);
                    let effect = Repulsion::new(Vec2::ZERO, (pin.pos, ty), None, scale, config);
                    assert!((pin.gap(effect.tip) / scale - 6.5 - min_gap).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn repulsion_projects_out_of_both_discs_at_once() {
        for scale in [0.25, 1., 3.] {
            let a = (Vec2::ZERO, PinType::Boolean);
            let b = (Vec2::new(0., 24. * scale), PinType::Boolean);
            let p = Repulsion::new(
                Vec2::new(-1., 12.) * scale,
                a,
                Some(b),
                scale,
                PinEffectsTuning::DEFAULT.repulsion,
            );
            for pin in [a, b] {
                assert!((p.tip.distance(pin.0) - 13.25 * scale).abs() < 0.001);
            }
            assert!((p.center.y - 12. * scale).abs() < 0.001);
            // The geometric incenter is inside the cursor in this narrow gap.
            assert!((p.center.x - p.tip.x - 6.5 * scale).abs() < 0.001);
            assert!(p.strength > 0.);
        }
    }

    #[test]
    fn repulsion_flow_keeps_default_clearance_in_every_direction_and_keeps_brush_outside() {
        for scale in [0.25, 1., 3.] {
            let origin = Vec2::new(400., 250.);
            for i in 0..720 {
                let (y, x) = (i as f32 * std::f32::consts::PI / 360.).sin_cos();
                for distance in [5., 15., 18.] {
                    let pointer = origin + Vec2::new(x, y) * (distance * scale);
                    let effect = Repulsion::new(
                        pointer,
                        (origin, PinType::Flow),
                        None,
                        scale,
                        PinEffectsTuning::DEFAULT.repulsion,
                    );
                    let gap = |p: Vec2| {
                        let v = (p - origin) / scale;
                        (v.x.abs() - 3.84).max(0.).hypot((v.y.abs() - 0.84).max(0.)) - 7.06
                    };
                    assert!((gap(effect.tip) - gap(pointer).max(6.6)).abs() < 0.001);
                    assert!(effect.strength > 0.);
                    assert!(gap(effect.center) >= -0.001);
                    assert!(effect.center.distance(effect.tip) / scale >= 6.499);
                }
            }
        }
    }

    #[test]
    fn repulsion_incenter_avoids_cursor_and_unrelated_markers() {
        let pin = |x, y| Contact::marker(Vec2::new(x, y), PinType::Boolean, 1., false, false);
        let a = pin(24., 0.);
        let b = pin(0., 24.);
        let solve = |markers: &[Contact]| {
            Repulsion::solve(
                Vec2::ZERO,
                a,
                Some(b),
                1.,
                PinRepulsionConfig {
                    range: 32.,
                    ..PinEffectsTuning::DEFAULT.repulsion
                },
                markers.iter().copied(),
                None,
            )
        };
        let clean = solve(&[a, b]);
        assert!(clean.center.distance(Vec2::splat(24. - 12. * 2f32.sqrt())) < 0.001);
        let c = pin(10., 10.);
        let corrected = solve(&[a, b, c]);
        assert!(corrected.strength > 0.);
        assert!(corrected.center.length() >= 6.499);
        for marker in [a, b, c] {
            assert!(marker.gap(corrected.center) >= -0.001);
        }
    }

    #[test]
    fn repulsion_mixed_pair_keeps_both_contacts() {
        for ty in [PinType::Flow, PinType::Boolean] {
            let a = (Vec2::ZERO, PinType::Flow);
            let b = (Vec2::new(0., 24.), ty);
            let p = Repulsion::new(
                Vec2::new(-1., 12.),
                a,
                Some(b),
                1.,
                PinEffectsTuning::DEFAULT.repulsion,
            );
            assert!(p.strength > 0.);
            assert!(p.center.distance(p.tip) >= 6.499);
            for (pos, kind) in [a, b] {
                let marker = Contact::marker(pos, kind, 1., false, false);
                assert!((marker.gap(p.tip) - 6.6).abs() < 0.001);
                assert!(marker.gap(p.center) >= -0.001);
            }
        }
    }
}
