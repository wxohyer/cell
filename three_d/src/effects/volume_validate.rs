//! The descriptor and public frozen-frame boundaries share the same finite gas limits.
use super::*;
use crate::asset::{AssetError, AssetResult, require};

const MAX_CURVE_KEYS: usize = 8192;
const MAX_RAY_WORK: usize = 65_536;
fn range(value: f64, min: f64, max: f64) -> bool {
    value.is_finite() && value >= min && value <= max
}
fn vector<const N: usize>(value: &[f64; N], min: f64, max: f64) -> bool {
    value.iter().all(|value| range(*value, min, max))
}
fn bounds(min: &[f64; 3], max: &[f64; 3]) -> AssetResult<()> {
    require(
        vector(min, -10_000., 10_000.)
            && vector(max, -10_000., 10_000.)
            && (0..3).all(|i| range(max[i] - min[i], 1e-6, 1000.)),
        "volume bounds",
    )
}
fn unit(axis: &[f64; 3]) -> bool {
    vector(axis, -1., 1.) && (axis.iter().map(|a| a * a).sum::<f64>() - 1.).abs() <= 1e-6
}
fn box_region(region: &VolumeBox) -> AssetResult<()> {
    bounds(&region.min, &region.max)?;
    require(
        vector(&region.feather, 1e-7, 100.)
            && (0..3).all(|i| region.feather[i] * 2. <= region.max[i] - region.min[i]),
        "volume box feather",
    )
}
fn profile(points: &[[f64; 2]], feather: f64) -> AssetResult<()> {
    require(
        (2..=MAX_VOLUME_PROFILE_POINTS).contains(&points.len()) && range(feather, 1e-7, 100.),
        "volume radial profile size/feather",
    )?;
    for (i, point) in points.iter().enumerate() {
        require(
            range(point[0], -10_000., 10_000.)
                && range(point[1], 0., 100.)
                && (i == 0 || point[0] - points[i - 1][0] >= 1e-7),
            "volume radial profile order/radius",
        )?;
    }
    Ok(())
}
fn curve<T>(keys: &[CurveKey<T>], valid: impl Fn(&T) -> bool) -> AssetResult<usize> {
    require(
        (2..=256).contains(&keys.len()) && keys[0].u == 0. && keys[keys.len() - 1].u == 1.,
        "volume curve count/endpoints",
    )?;
    for (i, key) in keys.iter().enumerate() {
        require(
            range(key.u, 0., 1.) && valid(&key.value) && (i == 0 || key.u > keys[i - 1].u),
            "volume curve value/order",
        )?;
    }
    Ok(keys.len())
}
fn scalar_curve(keys: &[CurveKey<f64>], min: f64, max: f64) -> AssetResult<usize> {
    curve(keys, |value| range(*value, min, max))
}
fn point(asset: &EffectAsset, point: &VolumeAnchorPoint) -> AssetResult<()> {
    require(
        asset.anchors.iter().any(|a| a.id == point.anchor)
            && vector(&point.point, -10_000., 10_000.)
            && vector(&point.offset, -10_000., 10_000.),
        "volume anchor point",
    )
}
fn optics(optics: &VolumeOptics) -> AssetResult<()> {
    require(
        range(optics.extinction, 0., 100_000.)
            && range(optics.density, 0., 16.)
            && range(optics.smoke_density, 0., 16.)
            && range(optics.soot, 0., 1.)
            && range(optics.billow, 0., 4.)
            && vector(&optics.soot_color, 0., 16.)
            && vector(&optics.lighting, 0., 16.)
            && range(optics.lighting_noise_scale, 0., 10_000.),
        "volume optics",
    )
}
fn noise(noise: &VolumeNoise) -> AssetResult<()> {
    require(
        range(noise.scale, 1e-6, 10_000.)
            && vector(&noise.advection, -1000., 1000.)
            && range(noise.rotation_speed, -100., 100.)
            && range(noise.distortion_scale, 0., 10_000.)
            && range(noise.distortion_strength, 0., 16.)
            && range(noise.detail_scale, 0., 10_000.)
            && vector(&noise.detail_advection, -1000., 1000.)
            && range(noise.fill_threshold, 0., 1.)
            && range(noise.fill_gain, 0., 16.)
            && range(noise.flow_frequency, 0., 1000.)
            && range(noise.flow_twist, -1000., 1000.),
        "volume noise",
    )
}
fn flow_appearance(fade: [f64; 2], concentration: [f64; 2], density: f64) -> AssetResult<()> {
    require(
        vector(&fade, 0., 1.)
            && fade[0] < fade[1]
            && vector(&concentration, 0., 16.)
            && range(density, 0., 16.),
        "volume flow appearance",
    )
}
fn ignition(
    front_rate: f64,
    distance_scale: f64,
    turbulence: f64,
    bias: f64,
    warm: &[f64; 3],
    hot: &[f64; 3],
) -> AssetResult<()> {
    require(
        range(front_rate, 0., 10_000.)
            && range(distance_scale, 0., 100_000.)
            && range(turbulence, 0., 16.)
            && range(bias, -16., 16.)
            && vector(warm, 0., 16.)
            && vector(hot, 0., 16.),
        "volume ignition",
    )
}

impl VolumeMaskAtlas {
    pub fn validate(&self) -> AssetResult<()> {
        bounds(&self.bounds_min, &self.bounds_max)?;
        require(
            self.dimensions.iter().all(|d| (2..=2048).contains(d))
                && self.dimensions[2] <= 256
                && (1..=32).contains(&self.columns)
                && (1..=32).contains(&self.rows)
                && self.dimensions[2] <= self.columns * self.rows
                && self.dimensions[0] * self.columns <= 2048
                && self.dimensions[1] * self.rows <= 2048,
            "volume mask atlas layout",
        )?;
        Ok(())
    }
    /// Each tile contains exactly one XY slice, without padding or mip filtering.
    pub fn validate_dimensions(&self, width: u32, height: u32) -> AssetResult<()> {
        self.validate()?;
        require(
            width == self.dimensions[0] * self.columns && height == self.dimensions[1] * self.rows,
            "volume mask atlas dimensions",
        )
    }
}

pub(super) fn validate_volumes(asset: &EffectAsset) -> AssetResult<()> {
    let mut keys = 0usize;
    let mut ray_work = 0usize;
    for volume in &asset.volumes {
        require(
            asset.anchors.iter().any(|a| a.id == volume.anchor)
                && volume.window[0] < volume.window[1]
                && volume.window[1] <= asset.duration_ticks
                && (16..=128).contains(&volume.ray_steps)
                && volume.occluders.len() <= MAX_VOLUME_OCCLUDERS
                && volume.flows.len() <= MAX_VOLUME_FLOWS,
            "volume identity/window/counts",
        )?;
        volume.transform.validate()?;
        bounds(&volume.bounds_min, &volume.bounds_max)?;
        volume.mask.validate()?;
        require(
            asset
                .resources
                .iter()
                .any(|r| r.id == volume.mask.texture && r.kind == ResourceKind::Texture)
                && (0..3).all(|i| {
                    volume.bounds_min[i] >= volume.mask.bounds_min[i]
                        && volume.bounds_max[i] <= volume.mask.bounds_max[i]
                }),
            "volume mask resource/coverage",
        )?;
        let c = &volume.chamber;
        point(asset, &c.floor)?;
        require(
            vector(&c.center_xz, -10_000., 10_000.)
                && range(c.radius, 1e-6, 100.)
                && range(c.ceiling, -10_000., 10_000.)
                && vector(&c.feather, 1e-7, 100.)
                && c.feather[0] <= c.radius
                && range(c.reference_height, 1e-6, 1000.)
                && range(c.minimum_height, 1e-6, c.reference_height),
            "volume chamber geometry",
        )?;
        if let Some(head) = &c.head_box {
            box_region(head)?;
        }
        keys += scalar_curve(&c.fill_over_phase, 0., 1.)?;
        if let Some(table) = &c.compression {
            require(
                (2..=256).contains(&table.volumes.len())
                    && range(table.first_height, -10_000., 10_000.)
                    && range(table.step, 1e-7, 100.)
                    && table.volumes.iter().all(|v| range(*v, 0., 1e9))
                    && table.volumes.iter().any(|v| *v > 0.)
                    && table.volumes.windows(2).all(|w| w[0] >= w[1])
                    && range(
                        table.reference_floor,
                        table.first_height,
                        table.first_height + table.step * (table.volumes.len() - 1) as f64,
                    )
                    && range(table.density_clamp[0], 0., 16.)
                    && range(table.density_clamp[1], table.density_clamp[0], 16.),
                "volume compression table",
            )?;
            keys += table.volumes.len();
        }
        for o in &volume.occluders {
            point(asset, &o.center)?;
            profile(&o.profile, o.feather)?;
        }
        let mut flow_segments = 0usize;
        for flow in &volume.flows {
            let path = asset
                .paths
                .iter()
                .find(|p| p.id == flow.path)
                .ok_or(AssetError::Invalid("missing volume flow path"))?;
            require(
                (2..MAX_VOLUME_FLOW_NODES as u32).contains(&flow.segments)
                    && flow
                        .area_occluder
                        .is_none_or(|i| (i as usize) < volume.occluders.len())
                    && range(flow.base_speed, 1e-6, 100.)
                    && range(flow.max_speed, flow.base_speed, 100.)
                    && range(flow.reference_radius, 1e-6, 100.)
                    && range(flow.minimum_area_fraction, 1e-6, 1.),
                "volume flow geometry/speed",
            )?;
            keys += scalar_curve(&flow.radius_over_path, 1e-6, 100.)?;
            keys += scalar_curve(&flow.envelope_over_phase, 0., 1.)?;
            flow_appearance(flow.entrance_fade, flow.concentration, flow.density)?;
            point(asset, &flow.clock.driver)?;
            require(
                unit(&flow.clock.axis)
                    && vector(&flow.clock.input_range, -10_000., 10_000.)
                    && (flow.clock.input_range[1] - flow.clock.input_range[0]).abs() >= 1e-7
                    && vector(&flow.clock.output_range, -1000., 1000.),
                "volume flow clock",
            )?;
            if let Some(deformation) = &flow.deformation {
                point(asset, &deformation.driver)?;
                require(
                    vector(&deformation.reference, -10_000., 10_000.)
                        && deformation.weights.len() == path.segments.len()
                        && deformation
                            .weights
                            .iter()
                            .all(|weights| vector(weights, 0., 1.))
                        && deformation.weights.windows(2).all(|w| w[0][3] == w[1][0]),
                    "volume flow deformation",
                )?;
                keys += deformation.weights.len() * 4;
            }
            flow_segments += flow.segments as usize;
        }
        optics(&volume.optics)?;
        noise(&volume.noise)?;
        keys += curve(&volume.color_over_phase, |v| vector(v, 0., 16.))?;
        keys += scalar_curve(&volume.smoke_over_phase, 0., 1.)?;
        if let Some(i) = &volume.ignition {
            point(asset, &i.point)?;
            require(i.start_tick < asset.duration_ticks, "volume ignition time")?;
            ignition(
                i.front_rate,
                i.distance_scale,
                i.turbulence,
                i.bias,
                &i.warm_color,
                &i.hot_color,
            )?;
            keys += scalar_curve(&i.heat_over_phase, 0., 16.)?;
        }
        if let Some(light) = &volume.light {
            point(asset, &light.point)?;
            require(
                vector(&light.color, 0., 1.) && range(light.range, 1e-6, 1000.),
                "volume light color/range",
            )?;
            keys += scalar_curve(&light.intensity_over_phase, 0., 1_000_000.)?;
        }
        ray_work += volume.ray_steps as usize
            * (1 + flow_segments
                + volume
                    .occluders
                    .iter()
                    .map(|o| o.profile.len())
                    .sum::<usize>());
    }
    if keys > MAX_CURVE_KEYS || ray_work > MAX_RAY_WORK {
        return Err(AssetError::Budget);
    }
    Ok(())
}

impl VolumeDraw {
    /// Checks all public CPU/GPU boundary fields, including hand-constructed frames.
    pub fn validate(&self) -> AssetResult<()> {
        bounds(&self.bounds_min, &self.bounds_max)?;
        self.mask.validate()?;
        require(
            (0..3).all(|i| {
                self.bounds_min[i] >= self.mask.bounds_min[i]
                    && self.bounds_max[i] <= self.mask.bounds_max[i]
            }) && (16..=128).contains(&self.ray_steps)
                && range(self.phase_seconds, 0., 60.)
                && vector(&self.tint, 0., 1.)
                && range(self.intensity, 0., 16.)
                && vector(&self.cold_color, 0., 16.)
                && range(self.smoke, 0., 1.)
                && self.occluders.len() <= MAX_VOLUME_OCCLUDERS
                && self.flows.len() <= MAX_VOLUME_FLOWS,
            "frozen volume limits",
        )?;
        for m in [self.local_to_world, self.world_to_local] {
            require(
                m.iter().all(|column| vector(column, -1e8, 1e8))
                    && m[0][3] == 0.
                    && m[1][3] == 0.
                    && m[2][3] == 0.
                    && m[3][3] == 1.,
                "frozen volume affine frame",
            )?;
        }
        let forward = super::volume_evaluate::affine(self.local_to_world);
        require(
            forward.try_inverse().is_some(),
            "singular frozen volume frame",
        )?;
        for product in [
            matrix_mul(self.local_to_world, self.world_to_local),
            matrix_mul(self.world_to_local, self.local_to_world),
        ] {
            require(
                product.iter().enumerate().all(|(c, column)| {
                    column
                        .iter()
                        .enumerate()
                        .all(|(r, value)| (value - if c == r { 1. } else { 0. }).abs() <= 1e-5)
                }),
                "frozen volume inverse mismatch",
            )?;
        }
        for corner in 0..8 {
            let p = forward.transform_point(std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    self.bounds_min[axis]
                } else {
                    self.bounds_max[axis]
                }
            }));
            require(vector(&p, -1e8, 1e8), "frozen volume world bounds")?;
        }
        let c = &self.chamber;
        require(
            vector(&c.center_xz, -10_000., 10_000.)
                && range(c.radius, 1e-6, 100.)
                && range(c.floor, -10_000., 10_000.)
                && range(c.ceiling, -10_000., 10_000.)
                && vector(&c.feather, 1e-7, 100.)
                && c.feather[0] <= c.radius
                && range(c.reference_height, 1e-6, 1000.)
                && range(c.minimum_height, 1e-6, c.reference_height)
                && range(c.fill, 0., 1.)
                && range(c.compression, 0., 16.),
            "frozen volume chamber",
        )?;
        if let Some(head) = &c.head_box {
            box_region(head)?;
        }
        for o in &self.occluders {
            require(
                vector(&o.center, -10_000., 10_000.),
                "frozen volume occluder center",
            )?;
            profile(&o.profile, o.feather)?;
        }
        for f in &self.flows {
            require(
                (3..=MAX_VOLUME_FLOW_NODES).contains(&f.nodes.len())
                    && range(f.envelope, 0., 1.)
                    && range(f.clock, -1000., 1000.),
                "frozen volume flow",
            )?;
            flow_appearance(f.entrance_fade, f.concentration, f.density)?;
            for (i, node) in f.nodes.iter().enumerate() {
                require(
                    vector(&node.position, -10_000., 10_000.)
                        && range(node.radius, 1e-6, 100.)
                        && range(node.speed, 1e-6, 100.)
                        && range(node.arc, 0., 1e6)
                        && range(node.travel, 0., 1e12)
                        && if i == 0 {
                            node.arc == 0. && node.travel == 0.
                        } else {
                            node.arc > f.nodes[i - 1].arc
                                && node.travel > f.nodes[i - 1].travel
                                && super::evaluate::distance(node.position, f.nodes[i - 1].position)
                                    > 1e-9
                        },
                    "frozen volume flow node",
                )?;
            }
        }
        optics(&self.optics)?;
        noise(&self.noise)?;
        if let Some(i) = &self.ignition {
            require(
                vector(&i.point, -10_000., 10_000.)
                    && range(i.elapsed_seconds, -60., 60.)
                    && range(i.heat, 0., 16.)
                    && (i.elapsed_seconds >= 0. || i.heat == 0.),
                "frozen volume ignition time/point",
            )?;
            ignition(
                i.front_rate,
                i.distance_scale,
                i.turbulence,
                i.bias,
                &i.warm_color,
                &i.hot_color,
            )?;
        }
        if let Some(light) = &self.light {
            require(
                vector(&light.position, -1e8, 1e8)
                    && vector(&light.color, 0., 1.)
                    && range(light.range, 1e-9, 1e8)
                    && range(light.intensity, 0., 16_000_000.),
                "frozen volume light",
            )?;
        }
        if self
            .sample_work_units()
            .is_none_or(|work| work > MAX_RAY_WORK)
        {
            return Err(AssetError::Budget);
        }
        Ok(())
    }

    /// Conservative ray-step × bounded lookup work, independent of target pixel count.
    pub fn sample_work_units(&self) -> Option<usize> {
        let profiles = self
            .occluders
            .iter()
            .try_fold(0usize, |sum, o| sum.checked_add(o.profile.len()))?;
        let segments = self.flows.iter().try_fold(0usize, |sum, f| {
            sum.checked_add(f.nodes.len().saturating_sub(1))
        })?;
        (1usize.checked_add(profiles)?.checked_add(segments)?).checked_mul(self.ray_steps as usize)
    }

    /// Heap allocations retained directly by this draw, excluding the enclosing Vec element.
    /// Uses capacity so a cleared or over-reserved public Vec cannot hide its memory cost.
    pub fn direct_heap_bytes(&self) -> Option<usize> {
        let mut bytes = self
            .id
            .heap_capacity_bytes()
            .checked_add(self.mask.texture.heap_capacity_bytes())?;
        bytes = bytes.checked_add(
            self.occluders
                .capacity()
                .checked_mul(std::mem::size_of::<VolumeOccluderDraw>())?,
        )?;
        bytes = bytes.checked_add(
            self.flows
                .capacity()
                .checked_mul(std::mem::size_of::<VolumeFlowDraw>())?,
        )?;
        for o in &self.occluders {
            bytes = bytes.checked_add(
                o.profile
                    .capacity()
                    .checked_mul(std::mem::size_of::<[f64; 2]>())?,
            )?;
        }
        for f in &self.flows {
            bytes = bytes.checked_add(
                f.nodes
                    .capacity()
                    .checked_mul(std::mem::size_of::<VolumeFlowNode>())?,
            )?;
        }
        Some(bytes)
    }
}
