//! Pure phase/anchor sampling. GPU density integration consumes only the frozen result.
use super::{
    evaluate::{bezier, distance, matrix_mul, sample_array, sample_scalar, transform_point},
    *,
};
use crate::asset::{AssetError, AssetResult, require};
use math::core::Affine3d;

pub(super) fn affine(matrix: [[f64; 4]; 4]) -> Affine3d {
    Affine3d::from_columns(matrix.map(|column| [column[0], column[1], column[2]]))
}

fn matrix(affine: Affine3d) -> [[f64; 4]; 4] {
    let columns = affine.columns();
    std::array::from_fn(|i| {
        [
            columns[i][0],
            columns[i][1],
            columns[i][2],
            if i == 3 { 1. } else { 0. },
        ]
    })
}

pub(super) fn evaluate_volume(
    volume: &ProceduralGasVolume,
    asset: &EffectAsset,
    phase: f64,
    seed: u32,
    instance: &EffectInstance,
    anchor: impl Fn(&LocalId) -> [[f64; 4]; 4],
) -> AssetResult<VolumeDraw> {
    let local_to_world = matrix_mul(anchor(&volume.anchor), volume.transform.matrix());
    let forward = affine(local_to_world);
    let inverse = forward
        .try_inverse()
        .ok_or(AssetError::Invalid("singular volume frame"))?;
    let u = phase / f64::from(asset.duration_ticks);
    let point = |binding: &VolumeAnchorPoint| {
        let p = inverse.transform_point(transform_point(anchor(&binding.anchor), binding.point));
        std::array::from_fn(|i| p[i] + binding.offset[i])
    };
    let floor = point(&volume.chamber.floor)[1];
    let compression = volume.chamber.compression.as_ref().map_or(1., |table| {
        (table.sample(table.reference_floor) / table.sample(floor))
            .clamp(table.density_clamp[0], table.density_clamp[1])
    });
    let occluders: Vec<_> = volume
        .occluders
        .iter()
        .map(|o| VolumeOccluderDraw {
            center: point(&o.center),
            profile: o.profile.clone(),
            feather: o.feather,
        })
        .collect();
    let mut flows = Vec::with_capacity(volume.flows.len());
    for flow in &volume.flows {
        let path = asset
            .paths
            .iter()
            .find(|path| path.id == flow.path)
            .ok_or(AssetError::Invalid("missing volume flow path"))?;
        let path_matrix = path.transform.matrix();
        let displacement = flow.deformation.as_ref().map(|deformation| {
            let current = point(&deformation.driver);
            std::array::from_fn::<_, 3, _>(|i| current[i] - deformation.reference[i])
        });
        let mut nodes: Vec<VolumeFlowNode> = Vec::with_capacity(flow.segments as usize + 1);
        let mut travel = 0.;
        let mut arc = 0.;
        for i in 0..=flow.segments {
            let fraction = f64::from(i) / f64::from(flow.segments);
            let v = fraction * path.segments.len() as f64;
            let index = (v.floor() as usize).min(path.segments.len() - 1);
            let mut controls = path.segments[index].map(|p| transform_point(path_matrix, p));
            if let Some((displacement, deformation)) = displacement.zip(flow.deformation.as_ref()) {
                for (control, weight) in controls.iter_mut().zip(deformation.weights[index]) {
                    for axis in 0..3 {
                        control[axis] += displacement[axis] * weight;
                    }
                }
            }
            let position = bezier(&controls, (v - index as f64).clamp(0., 1.));
            let radius = sample_scalar(&flow.radius_over_path, fraction);
            let cone = flow.area_occluder.map_or(0., |index| {
                let o = &occluders[index as usize];
                let radial_distance = (position[0] - o.center[0]).hypot(position[2] - o.center[2]);
                if radial_distance <= radius + o.feather {
                    o.radius_at(position[1])
                } else {
                    0.
                }
            });
            let area =
                (radius * radius - cone * cone).max(radius * radius * flow.minimum_area_fraction);
            let speed = (flow.base_speed * flow.reference_radius * flow.reference_radius / area)
                .clamp(flow.base_speed, flow.max_speed);
            if let Some(previous) = nodes.last() {
                let length = distance(position, previous.position);
                require(
                    length.is_finite() && length > 1e-9,
                    "collapsed sampled volume flow segment",
                )?;
                arc += length;
                travel += length * 0.5 * (1. / previous.speed + 1. / speed);
            }
            nodes.push(VolumeFlowNode {
                position,
                radius,
                travel,
                arc,
                speed,
            });
        }
        let driver = point(&flow.clock.driver);
        let coordinate: f64 = driver.iter().zip(flow.clock.axis).map(|(a, b)| a * b).sum();
        let fraction = ((coordinate - flow.clock.input_range[0])
            / (flow.clock.input_range[1] - flow.clock.input_range[0]))
            .clamp(0., 1.);
        flows.push(VolumeFlowDraw {
            nodes,
            envelope: sample_scalar(&flow.envelope_over_phase, u),
            clock: flow.clock.output_range[0] * (1. - fraction)
                + flow.clock.output_range[1] * fraction,
            reversed: flow.reversed,
            entrance_fade: flow.entrance_fade,
            concentration: flow.concentration,
            density: flow.density,
        });
    }
    let ignition = volume.ignition.as_ref().map(|ignition| VolumeIgnitionDraw {
        point: point(&ignition.point),
        elapsed_seconds: (phase - f64::from(ignition.start_tick)) / f64::from(TICK_RATE),
        front_rate: ignition.front_rate,
        distance_scale: ignition.distance_scale,
        turbulence: ignition.turbulence,
        bias: ignition.bias,
        heat: if phase < f64::from(ignition.start_tick) {
            0.
        } else {
            sample_scalar(&ignition.heat_over_phase, u)
        },
        warm_color: ignition.warm_color,
        hot_color: ignition.hot_color,
    });
    let scale = forward.columns()[..3]
        .iter()
        .map(|column| column[0].hypot(column[1]).hypot(column[2]))
        .fold(0., f64::max);
    let light = volume.light.as_ref().map(|light| VolumeLightDraw {
        position: forward.transform_point(point(&light.point)),
        color: std::array::from_fn(|i| light.color[i] * instance.tint[i]),
        range: light.range * scale,
        intensity: sample_scalar(&light.intensity_over_phase, u)
            * instance.intensity
            * instance.tint[3],
    });
    let draw = VolumeDraw {
        id: volume.id.clone(),
        local_to_world,
        world_to_local: matrix(inverse),
        bounds_min: volume.bounds_min,
        bounds_max: volume.bounds_max,
        mask: volume.mask.clone(),
        ray_steps: volume.ray_steps,
        phase_seconds: phase / f64::from(TICK_RATE),
        seed,
        tint: instance.tint,
        intensity: instance.intensity,
        chamber: VolumeChamberDraw {
            center_xz: volume.chamber.center_xz,
            radius: volume.chamber.radius,
            floor,
            ceiling: volume.chamber.ceiling,
            feather: volume.chamber.feather,
            head_box: volume.chamber.head_box,
            reference_height: volume.chamber.reference_height,
            minimum_height: volume.chamber.minimum_height,
            fill: sample_scalar(&volume.chamber.fill_over_phase, u),
            compression,
        },
        occluders,
        flows,
        noise: volume.noise,
        optics: volume.optics,
        cold_color: sample_array(&volume.color_over_phase, u),
        smoke: sample_scalar(&volume.smoke_over_phase, u),
        ignition,
        light,
    };
    draw.validate()?;
    Ok(draw)
}

impl VolumeCompression {
    /// Bounded linear lookup in an already validated chamber table.
    pub(super) fn sample(&self, height: f64) -> f64 {
        let k =
            ((height - self.first_height) / self.step).clamp(0., (self.volumes.len() - 1) as f64);
        let index = (k.floor() as usize).min(self.volumes.len() - 2);
        let fraction = k - index as f64;
        (self.volumes[index] * (1. - fraction) + self.volumes[index + 1] * fraction).max(1e-12)
    }
}

impl VolumeOccluderDraw {
    /// Profile height is relative to the frozen center; outside the profile there is no solid.
    pub fn radius_at(&self, volume_y: f64) -> f64 {
        let y = volume_y - self.center[1];
        self.profile
            .windows(2)
            .find(|pair| y >= pair[0][0] && y <= pair[1][0])
            .map_or(0., |pair| {
                let fraction = (y - pair[0][0]) / (pair[1][0] - pair[0][0]);
                pair[0][1] * (1. - fraction) + pair[1][1] * fraction
            })
    }
}
