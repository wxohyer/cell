//! Direct-light-only horizontal shadow receiver, independent of scene geometry.
use serde::{Deserialize, Serialize};

/// Profile `direct-neutral-plane-v1`. Coordinates share the captured camera frame.
/// The receiver contributes black premultiplied shadow alpha, without reflection
/// or indirect illumination. It supports solid and transparent camera backgrounds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowCatcher {
    pub ground_height: f32,
}
impl ShadowCatcher {
    pub fn validate(self) -> Result<(), &'static str> {
        if !self.ground_height.is_finite() || self.ground_height.abs() > 1e18 {
            return Err("invalid bounded shadow receiver height");
        }
        Ok(())
    }
    pub fn rebase(self, delta_y: f64) -> Result<Self, &'static str> {
        let next = Self {
            ground_height: if delta_y == 0. {
                self.ground_height
            } else {
                (self.ground_height as f64 + delta_y) as f32
            },
        };
        next.validate()?;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_height_and_rebase_preserve_frame() {
        let catcher = ShadowCatcher { ground_height: -2. };
        assert_eq!(catcher.rebase(30.).unwrap().ground_height, 28.);
        assert_eq!(
            ShadowCatcher { ground_height: -0. }
                .rebase(0.)
                .unwrap()
                .ground_height
                .to_bits(),
            (-0f32).to_bits()
        );
        for height in [f32::NAN, f32::INFINITY, 1e19] {
            assert!(
                ShadowCatcher {
                    ground_height: height
                }
                .validate()
                .is_err()
            );
        }
        assert!(catcher.rebase(f64::INFINITY).is_err());
    }
}
