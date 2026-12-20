//! Analytic daylight for the transient model viewport. Linear RGB, +Y up.
use std::f32::consts::PI;

pub const SKY_PRESET: usize = 13;
pub const DEFAULT_SKY_TIME_HOURS: f32 = 14.5;
pub const SKY_TIME_MIN_HOURS: f32 = 6.0;
pub const SKY_TIME_MAX_HOURS: f32 = 18.0;

/// Map daylight clock hours (`6.0..=18.0`) to `(elevation_deg, azimuth_rotation_deg)`.
pub fn sky_time_to_elevation_and_rotation_deg(hours: f32) -> (f32, f32) {
    let clamped = hours.clamp(SKY_TIME_MIN_HOURS, SKY_TIME_MAX_HOURS);
    let t = (clamped - SKY_TIME_MIN_HOURS) / (SKY_TIME_MAX_HOURS - SKY_TIME_MIN_HOURS);
    let elevation = (t * PI).sin().powf(0.85) * 68.0 + 2.0;
    let rotation_deg = (t - 0.5) * 180.0;
    (elevation, rotation_deg)
}

pub fn format_sky_time(hours: f32) -> String {
    let clamped = hours.clamp(SKY_TIME_MIN_HOURS, SKY_TIME_MAX_HOURS);
    let total_minutes = (clamped * 60.0).round() as u32;
    format!("{:02}:{:02}", total_minutes / 60, total_minutes % 60)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyField {
    Elevation,
    Size,
    Sun,
    Sky,
    Haze,
    Warmth,
    Ground,
}

impl SkyField {
    pub const ALL: [Self; 7] = [
        Self::Elevation,
        Self::Size,
        Self::Sun,
        Self::Sky,
        Self::Haze,
        Self::Warmth,
        Self::Ground,
    ];

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Elevation => (0., 85.),
            Self::Size => (1., 20.),
            Self::Sun => (0., 4.),
            Self::Sky => (0., 3.),
            Self::Haze | Self::Ground => (0., 1.),
            Self::Warmth => (-1., 1.),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkySettings([f32; 7]);

impl Default for SkySettings {
    fn default() -> Self {
        Self([14., 4., 1., 1., 0.32, 0.18, 0.24])
    }
}

impl SkySettings {
    pub fn get(self, field: SkyField) -> f32 {
        self.0[field as usize]
    }

    pub fn set(&mut self, field: SkyField, value: f32) -> bool {
        let (min, max) = field.range();
        if !(min..=max).contains(&value) {
            return false;
        }
        self.0[field as usize] = value;
        true
    }

    // The existing environment rotation controls azimuth. Reuse the same
    // evaluator for the wide preset thumbnail, sun-arc widget, and illumination map.
    pub(crate) fn sampler(self, texel: f32) -> impl Fn([f32; 3]) -> [f32; 3] {
        let [elevation, size, sun, sky, haze, warmth, ground] = self.0;
        let (alt, horizontal) = elevation.to_radians().sin_cos();
        let radius = size.to_radians() * 0.5;
        let amber = (1. - alt).powi(4);
        let tint = [1. + warmth * 0.35, 1., 1. - warmth * 0.38];
        let sunlight = [1.2, 1. - amber * 0.47, 0.88 - amber * 0.72];
        // Integrate the disc over its solid angle. A larger sun softens
        // highlights without multiplying the incident energy by its area.
        let solid_angle = 2. * PI * (1. - radius.cos());
        // A tiny emitter otherwise falls between samples of the raster irradiance
        // cube. Keep a defined disc and distribute the remaining flux over a
        // normalized spherical lobe shared by the raster and trace maps.
        let peak = (1. / solid_angle).min(6.);
        let variance = (0.115 + 0.48 * radius).powi(2);
        let spread = (1. - peak * solid_angle) / (2. * PI * variance);
        let power = sun * (1. - 0.65 * haze) * (0.55 + 0.95 * alt);
        let horizon = [1.22 + amber * 0.52, 1.04, 0.92 - amber * 0.42];
        let zenith = [0.14, 0.38, 0.89];
        let ground_tint = [0.94, 0.86, 0.79];
        move |[x, y, z]| {
            let cos_angle = (horizontal * (0.6 * x + 0.8 * z) + alt * y).clamp(-1., 1.);
            let angle = cos_angle.acos();
            let disk = ((radius - angle) / texel + 0.5).clamp(0., 1.);
            let halo = (-(1. - cos_angle) / (0.009 + 0.085 * haze)).exp();
            let beam = disk * peak
                + spread * ((cos_angle - 1.) / variance).exp()
                + halo * (2.8 - 1.6 * haze);
            let mist = (-y.abs() / (0.05 + 0.24 * haze)).exp();
            let blend = y.max(0.).sqrt() * (1. - 0.63 * haze);
            let above = (y / texel + 0.5).clamp(0., 1.);
            std::array::from_fn(|i| {
                let dome = sky * (horizon[i] * (1. - blend) + zenith[i] * blend);
                let land = ground_tint[i] * ground * (sky + power * alt);
                let below = land + (horizon[i] * sky - land) * mist;
                let direct = power * sunlight[i] * beam;
                tint[i] * (above * (dome + direct) + (1. - above) * below)
            })
        }
    }

    pub(crate) fn thumbnail(self) -> image::RgbaImage {
        let sample = self.sampler(0.009);
        image::RgbaImage::from_fn(512, 96, |x, y| {
            let (up, ring) = (0.49 - y as f32 * 0.008).sin_cos();
            let (z, x) = ((x as f32 - 186.) * 0.008 + 0.9273).sin_cos();
            let [r, g, b] = sample([ring * x, up, ring * z]).map(|v| {
                let v = v * 0.72;
                (255. * ((v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14)).powf(1. / 2.2))
                    as u8
            });
            image::Rgba([r, g, b, 255])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widening_the_sun_softens_the_peak_without_changing_total_light() {
        let measure = |size| {
            let mut settings = SkySettings::default();
            settings.set(SkyField::Size, size);
            settings.set(SkyField::Elevation, 45.);
            settings.set(SkyField::Sky, 0.);
            settings.set(SkyField::Ground, 0.);
            let step = PI / 256.;
            let sample = settings.sampler(step);
            let (mut flux, mut peak) = (0_f64, 0_f32);
            for row in 0..128 {
                let (ring, y) = ((row as f32 + 0.5) * step).sin_cos();
                for col in 0..512 {
                    let (z, x) = ((col as f32 + 0.5) * step).sin_cos();
                    let red = sample([x * ring, y, z * ring])[0];
                    flux += f64::from(red * ring);
                    peak = peak.max(red);
                }
            }
            (flux, peak)
        };
        let (small, sharp) = measure(1.);
        let (large, soft) = measure(20.);
        assert!(sharp > soft && sharp < 40., "{sharp} vs {soft}");
        assert!((small / large - 1.).abs() < 0.02, "{small} vs {large}");
    }

    #[test]
    fn sky_is_bounded_and_each_control_affects_linear_radiance() {
        let defaults = SkySettings::default();
        let sample = |settings: SkySettings| {
            let f = settings.sampler(PI / 256.);
            let (y, r) = 14_f32.to_radians().sin_cos();
            [
                [0.6 * r, y, 0.8 * r],
                [0., 1., 0.],
                [0., -1., 0.],
                [1., 0., 0.],
            ]
            .map(f)
        };
        let baseline = sample(defaults);
        assert!(baseline[0][0] > 1.);
        for field in SkyField::ALL {
            let mut settings = defaults;
            let (min, max) = field.range();
            for v in [max + 1., min - 1., f32::NAN] {
                assert!(!settings.set(field, v));
                assert_eq!(settings, defaults);
            }
            for v in [min, max] {
                assert!(settings.set(field, v));
                let result = sample(settings);
                assert_ne!(result, baseline, "{field:?} at {v}");
                assert!(result.iter().flatten().all(|v| (0.0..=60000.).contains(v)));
            }
        }
    }
}
