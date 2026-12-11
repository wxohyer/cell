use super::*;

#[derive(Clone, Copy)]
pub(crate) struct Repulsion {
    pub tip: Vec2,
    pub center: Vec2,
    pub strength: f32,
}

#[derive(Clone, Copy)]
struct Contact {
    pos: Vec2,
    radius: f32,
}

impl Contact {
    fn project(self, pointer: Vec2) -> Vec2 {
        let d = pointer.distance(self.pos);
        if d >= self.radius {
            pointer
        } else if d > 0.00001 {
            self.pos + (pointer - self.pos) * (self.radius / d)
        } else {
            self.pos - Vec2::new(self.radius, 0.)
        }
    }

    // Project onto the nearest exposed arc of the union of both exclusion discs.
    fn constrain(self, pointer: Vec2, other: Self) -> Vec2 {
        let a = self.project(pointer);
        let b = other.project(pointer);
        let valid_a = a.distance(other.pos) >= other.radius;
        let valid_b = b.distance(self.pos) >= self.radius;
        if valid_a && (!valid_b || pointer.distance(a) <= pointer.distance(b)) {
            return a;
        }
        if valid_b {
            return b;
        }
        let d = self.pos.distance(other.pos);
        if d <= (self.radius - other.radius).abs() {
            return if self.radius >= other.radius { a } else { b };
        }
        let axis = (other.pos - self.pos) / d;
        let x = (d * d + self.radius * self.radius - other.radius * other.radius) / (2. * d);
        let h = (self.radius * self.radius - x * x).max(0.).sqrt();
        let base = self.pos + axis * x;
        let offset = Vec2::new(-axis.y, axis.x) * h;
        let left = base + offset;
        let right = base - offset;
        if pointer.distance(left) < pointer.distance(right)
            || (pointer.distance(left) == pointer.distance(right) && left.x < right.x)
        {
            left
        } else {
            right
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
        let contact = |(pos, ty)| Contact {
            pos,
            // Include half of both strokes. Enclose the rounded flow marker.
            radius: (REPULSION_TIP_RADIUS
                + WIRE_RING_WIDTH * 0.5
                + if ty == PinType::Flow { 11. } else { 6.65 })
                * scale,
        };
        let a = contact(first);
        let b = second.map(contact);
        let tip = b.map_or_else(|| a.project(pointer), |b| a.constrain(pointer, b));
        let pressure = |pin: Contact| {
            let range = (config.range * scale).max(pin.radius + scale);
            let t = ((range - pointer.distance(pin.pos)) / (range - pin.radius)).clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let mut center = tip.lerp(a.pos, 0.5);
        let mut strength = pressure(a);
        if let Some(b) = b {
            strength = strength.max(pressure(b));
            let ab = a.pos.distance(b.pos);
            let ta = tip.distance(a.pos);
            let tb = tip.distance(b.pos);
            // Barycentric incenter. For collinear centers the limit is the median.
            if ab > 0.0001 {
                center = tip + ((a.pos - tip) * tb + (b.pos - tip) * ta) / (ab + ta + tb);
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
        assert_eq!(solve(32.).strength, 0.);
        assert!(solve(30.).strength < solve(20.).strength);
        assert!(solve(20.).strength < solve(13.).strength);
        assert_eq!(solve(1.).strength, 1.);
        assert!((solve(1.).tip.x - 13.15).abs() < 0.001);
        assert_eq!(solve(1.).center, solve(1.).tip * 0.5);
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
                assert!((p.tip.distance(pin.0) - 13.15 * scale).abs() < 0.001);
            }
            assert!((p.center.y - 12. * scale).abs() < 0.001);
            assert!(p.tip.x < p.center.x && p.center.x < 0.);
        }
    }
}
