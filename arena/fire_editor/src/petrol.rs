//! 四冲程剖面演示。机械动画和烟火由同一个固定步时钟驱动。

use anyhow::{Context, Result, bail, ensure};
use gltf::animation::{Interpolation, util::ReadOutputs};
use math::core::{Mat4, Quat, Vec3};

use cell_fire_lab::{
    PreviewAppearance, PreviewScript,
    library::{
        fire_simulation::{FIXED_DT, FireSimulation},
        handles::{
            AnalyticCollider, Collider, EmitterPreview, EmitterShape, ObjectId, RigidTransform,
        },
        scene_lights::ScenePointLight,
    },
};

const CYCLE_STEPS: u64 = 480;
const STROKE_STEPS: u64 = CYCLE_STEPS / 4;
const IGNITION: u64 = 2 * STROKE_STEPS;
const POWER_END: u64 = 339;
const INTAKE_MOUTH: f32 = 0.60;
const INTAKE_REVEAL_END: f32 = 0.68;
const INTAKE_TRAIL_FADE: u64 = 50;
const EXHAUST_PULSE_STEPS: u64 = 14;
const EXHAUST_CLOSE_TAPER: u64 = 12;
const EXHAUST_TAIL_STEPS: u64 = 42;
// 位移小于两毫米时仍视为气门座密封，避开关键帧插值的微小抖动。
const VALVE_OPEN_LIFT: f32 = 0.002;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetrolRole {
    Intake,
    IntakeDisk,
    Ignition,
    PistonFlame,
    Power,
    Exhaust,
    ExhaustJet,
    ExhaustJetPulse,
    ExhaustPuff,
}

impl PetrolRole {
    pub fn key(self) -> &'static str {
        match self {
            Self::Intake => "intake",
            Self::IntakeDisk => "intake_disk",
            Self::Ignition => "ignition",
            Self::PistonFlame => "piston_flame",
            Self::Power => "power",
            Self::Exhaust => "exhaust",
            Self::ExhaustJet => "exhaust_jet",
            Self::ExhaustJetPulse => "exhaust_jet_pulse",
            Self::ExhaustPuff => "exhaust_puff",
        }
    }
}

impl TryFrom<&str> for PetrolRole {
    type Error = anyhow::Error;

    fn try_from(key: &str) -> Result<Self> {
        [
            Self::Intake,
            Self::IntakeDisk,
            Self::Ignition,
            Self::PistonFlame,
            Self::Power,
            Self::Exhaust,
            Self::ExhaustJet,
            Self::ExhaustJetPulse,
            Self::ExhaustPuff,
        ]
        .into_iter()
        .find(|role| role.key() == key)
        .context("未知的四冲程发射角色")
    }
}

pub(crate) fn stroke(tick: u64) -> &'static str {
    ["吸气冲程", "压缩冲程", "做功冲程", "排气冲程"][(tick % CYCLE_STEPS / STROKE_STEPS) as usize]
}

#[derive(Clone, Copy)]
struct Transform {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}

enum Samples {
    Translation(Vec<Vec3>),
    Rotation(Vec<Quat>),
    Scale(Vec<Vec3>),
}

struct Track {
    node: usize,
    times: Vec<f32>,
    samples: Samples,
    step: bool,
}

impl Track {
    fn apply(&self, seconds: f32, transform: &mut Transform) {
        let a = self
            .times
            .partition_point(|time| *time <= seconds)
            .saturating_sub(1);
        let b = (a + 1).min(self.times.len() - 1);
        let mix = if self.step || a == b {
            0.
        } else {
            ((seconds - self.times[a]) / (self.times[b] - self.times[a])).clamp(0., 1.)
        };
        match &self.samples {
            Samples::Translation(values) => transform.translation = values[a].lerp(values[b], mix),
            Samples::Rotation(values) => transform.rotation = values[a].slerp(values[b], mix),
            Samples::Scale(values) => transform.scale = values[a].lerp(values[b], mix),
        }
    }
}

pub(crate) struct Motion {
    worlds: Vec<Box<[Mat4]>>,
    piston: usize,
    intake_valve: usize,
    exhaust_valve: usize,
}

impl Motion {
    fn load(bytes: &[u8]) -> Result<Self> {
        let glb = gltf::Gltf::from_slice(bytes).context("读取发动机动画")?;
        let blob = glb.blob.as_deref().context("发动机缺少二进制动画数据")?;
        let clip = glb
            .animations()
            .find(|clip| clip.name() == Some("Cycle_720"))
            .context("发动机缺少 Cycle_720 动画")?;
        let nodes: Vec<_> = glb.nodes().collect();
        let find_node = |name| {
            nodes
                .iter()
                .find(|node| node.name() == Some(name))
                .map(gltf::Node::index)
                .with_context(|| format!("发动机缺少动画节点 {name}"))
        };
        let piston = find_node("MECH_Piston")?;
        let intake_valve = find_node("MECH_Valve_Intake")?;
        let exhaust_valve = find_node("MECH_Valve_Exhaust")?;
        let defaults: Vec<_> = nodes
            .iter()
            .map(|node| {
                let ([x, y, z], [qx, qy, qz, qw], [sx, sy, sz]) = node.transform().decomposed();
                Transform {
                    translation: Vec3::new(x, y, z),
                    rotation: Quat::new(qx, qy, qz, qw),
                    scale: Vec3::new(sx, sy, sz),
                }
            })
            .collect();
        let tracks = clip
            .channels()
            .map(|channel| {
                let mode = channel.sampler().interpolation();
                ensure!(
                    mode != Interpolation::CubicSpline,
                    "发动机动画只支持线性和阶梯采样"
                );
                let reader = channel.reader(|buffer| {
                    matches!(buffer.source(), gltf::buffer::Source::Bin).then_some(blob)
                });
                let times: Vec<_> = reader
                    .read_inputs()
                    .context("发动机动画缺少时间")?
                    .collect();
                ensure!(
                    !times.is_empty()
                        && times.iter().all(|t| t.is_finite())
                        && times.windows(2).all(|pair| pair[0] < pair[1]),
                    "发动机动画时间无效"
                );
                let samples = match reader.read_outputs().context("发动机动画缺少采样")? {
                    ReadOutputs::Translations(values) => {
                        Samples::Translation(values.map(|[x, y, z]| Vec3::new(x, y, z)).collect())
                    }
                    ReadOutputs::Rotations(values) => Samples::Rotation(
                        values
                            .into_f32()
                            .map(|[x, y, z, w]| Quat::new(x, y, z, w))
                            .collect(),
                    ),
                    ReadOutputs::Scales(values) => {
                        Samples::Scale(values.map(|[x, y, z]| Vec3::new(x, y, z)).collect())
                    }
                    _ => bail!("发动机动画包含不支持的变形通道"),
                };
                let count = match &samples {
                    Samples::Translation(values) | Samples::Scale(values) => values.len(),
                    Samples::Rotation(values) => values.len(),
                };
                ensure!(count == times.len(), "发动机动画采样数不匹配");
                Ok(Track {
                    node: channel.target().node().index(),
                    times,
                    samples,
                    step: mode == Interpolation::Step,
                })
            })
            .collect::<Result<Vec<_>>>()?;

        let scene = glb.default_scene().context("发动机缺少默认舞台")?;
        let mut local = defaults.clone();
        // 预烘焙整数步的世界矩阵，渲染端只上传实例数据，求解端直接取活塞高度。
        let worlds = (0..CYCLE_STEPS)
            .map(|tick| {
                local.copy_from_slice(&defaults);
                for track in &tracks {
                    track.apply((tick as f64 * FIXED_DT) as f32, &mut local[track.node]);
                }
                let mut matrices = vec![Mat4::IDENTITY; nodes.len()].into_boxed_slice();
                let parent = Mat4::compose(
                    Vec3::new(0., -0.015, 0.),
                    Quat::IDENTITY,
                    Vec3::new(15., 15., 15.),
                );
                for node in scene.nodes() {
                    world_matrices(node, parent, &local, &mut matrices);
                }
                matrices
            })
            .collect();
        Ok(Self {
            worlds,
            piston,
            intake_valve,
            exhaust_valve,
        })
    }

    pub(crate) fn worlds(&self, tick: u64) -> &[Mat4] {
        &self.worlds[(tick % CYCLE_STEPS) as usize]
    }

    pub(crate) fn crown(&self, tick: u64) -> [f32; 3] {
        let [x, y, z, _] = self.worlds(tick)[self.piston].to_cols_array_2d()[3];
        [x, y + 0.465, z]
    }

    fn valve_open(&self, frame: &[Mat4], node: usize) -> bool {
        let seated = self.worlds[0][node].to_cols_array_2d()[3];
        let current = frame[node].to_cols_array_2d()[3];
        let travel_squared: f32 = (0..3)
            .map(|axis| (current[axis] - seated[axis]).powi(2))
            .sum();
        travel_squared >= VALVE_OPEN_LIFT.powi(2)
    }

    fn valve_window(&self, node: usize) -> Option<(u64, u64)> {
        let mut open = (0..CYCLE_STEPS).filter(|&tick| self.valve_open(self.worlds(tick), node));
        let start = open.next()?;
        Some((start, open.next_back().unwrap_or(start)))
    }

    fn gases(&self, tick: u64) -> CycleGas {
        let cycle = tick % CYCLE_STEPS;
        let frame = self.worlds(tick);
        let intake = self.valve_open(frame, self.intake_valve);
        let exhaust = self.valve_open(frame, self.exhaust_valve);
        let previous = self.worlds(tick.saturating_sub(1));
        CycleGas {
            intake,
            exhaust,
            // 点火在压缩冲程结束的上止点，持续火焰从下一步开始。
            ignition: cycle == IGNITION && !intake && !exhaust,
            power: (IGNITION + 1..POWER_END).contains(&cycle) && !intake && !exhaust,
            exhaust_puff: exhaust && !self.valve_open(previous, self.exhaust_valve),
        }
    }
}

struct CycleGas {
    intake: bool,
    ignition: bool,
    power: bool,
    exhaust: bool,
    exhaust_puff: bool,
}

impl CycleGas {
    fn active(&self, role: PetrolRole) -> bool {
        match role {
            PetrolRole::Intake | PetrolRole::IntakeDisk => self.intake,
            PetrolRole::PistonFlame | PetrolRole::Power => self.power,
            PetrolRole::Exhaust | PetrolRole::ExhaustJet | PetrolRole::ExhaustJetPulse => {
                self.exhaust
            }
            PetrolRole::Ignition => self.ignition,
            PetrolRole::ExhaustPuff => self.exhaust_puff,
        }
    }
}

fn world_matrices(node: gltf::Node<'_>, parent: Mat4, local: &[Transform], output: &mut [Mat4]) {
    let Transform {
        translation,
        rotation,
        scale,
    } = local[node.index()];
    let world = parent.mul_mat4(&Mat4::compose(translation, rotation, scale));
    output[node.index()] = world;
    for child in node.children() {
        world_matrices(child, world, local, output);
    }
}

pub(crate) struct PetrolRuntime {
    pub(crate) motion: Motion,
    pub(crate) emitters: Vec<(ObjectId, PetrolRole)>,
    pub(crate) intake: Option<IntakeAnimation>,
    piston: ObjectId,
    gates: [ObjectId; 2],
    last_burst: Option<u64>,
    exhaust_window: Option<(u64, u64)>,
}

fn smooth_unit(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy)]
pub(crate) struct IntakeAnimation {
    start: u64,
    end: u64,
}

impl IntakeAnimation {
    fn is_open(self, tick: u64) -> bool {
        (self.start..=self.end).contains(&(tick % CYCLE_STEPS))
    }

    fn progress(self, tick: u64) -> f32 {
        let phase = tick % CYCLE_STEPS;
        (phase.saturating_sub(self.start) as f32 / (self.end - self.start).max(1) as f32).min(1.0)
    }

    // 求解与 Gizmo 共用圆盘运动，作者设置始终以未动画的位姿为准。
    pub(crate) fn apply(self, emitter: &mut EmitterPreview, tick: u64) {
        if self.is_open(tick)
            && emitter.options.active
            && !emitter.burst_mode
            && emitter.shape == EmitterShape::Disk
        {
            animate_intake_disk(emitter, self.progress(tick));
        }
    }

    pub(crate) fn gizmo(
        self,
        mut emitter: EmitterPreview,
        tick: u64,
        playing: bool,
    ) -> Option<EmitterPreview> {
        // 关阀后隐藏播放中的圆盘，暂停时仍显示可编辑的基准位姿。
        if playing && !self.is_open(tick) {
            return None;
        }
        self.apply(&mut emitter, tick);
        Some(emitter)
    }
}

impl PetrolRuntime {
    fn intake_visibility(&self, scene: &FireSimulation, tick: u64) -> f32 {
        let Some(intake) = self.intake else {
            return 1.0;
        };
        let progress = intake.progress(tick);
        if progress >= INTAKE_REVEAL_END {
            return 1.0;
        }
        let has_disk = self.emitters.iter().any(|&(id, role)| {
            role == PetrolRole::IntakeDisk
                && scene.emitter_preview(id).is_some_and(|emitter| {
                    emitter.options.active
                        && !emitter.burst_mode
                        && emitter.shape == EmitterShape::Disk
                })
        });
        if !has_disk {
            return 1.0;
        }
        // 口外先累积整条拖尾，越过管口后按固定步一起淡入。
        smooth_unit((progress - INTAKE_MOUTH) / (INTAKE_REVEAL_END - INTAKE_MOUTH))
    }

    fn intake_tail(&self, tick: u64) -> f32 {
        self.intake.map_or(1.0, |intake| {
            let age = (tick % CYCLE_STEPS).saturating_sub(intake.end + 1);
            1.0 - smooth_unit(age as f32 / INTAKE_TRAIL_FADE as f32)
        })
    }

    fn exhaust_nozzle_clearance(&self, tick: u64) -> f32 {
        let Some((start, end)) = self.exhaust_window else {
            return 1.0;
        };
        let phase = tick % CYCLE_STEPS;
        if (start..=end).contains(&phase) {
            return 0.0;
        }
        if tick < start {
            return 1.0;
        }
        // 关阀后的同一条烟尾跨越循环边界，直到下一轮排气才恢复喷口增益。
        let steps_since_close = (phase + CYCLE_STEPS - end) % CYCLE_STEPS;
        (steps_since_close as f32 / EXHAUST_TAIL_STEPS as f32).min(1.0)
    }

    fn has_active_source(&self, scene: &FireSimulation, roles: &[PetrolRole]) -> bool {
        self.emitters.iter().any(|&(id, role)| {
            roles.contains(&role)
                && scene.emitter_preview(id).is_some_and(|emitter| {
                    let amount = if emitter.burst_mode {
                        emitter.burst.charge
                    } else {
                        emitter.options.emission
                    };
                    emitter.options.active
                        && (amount.smoke > 0.0 || amount.fuel > 0.0 || amount.flame > 0.0)
                })
        })
    }

    fn chamber_gas(&self, scene: &FireSimulation, tick: u64, crown: f32) -> [f32; 4] {
        let phase = tick % CYCLE_STEPS;
        if phase < IGNITION {
            let fill = self.intake.map_or(0.0, |intake| {
                smooth_unit((intake.progress(tick) - 0.78) / 0.26)
            });
            if fill <= 0.0
                || !self.has_active_source(scene, &[PetrolRole::IntakeDisk, PetrolRole::Intake])
            {
                return [0.; 4];
            }
            let low = self.motion.crown(STROKE_STEPS)[1];
            let high = self.motion.crown(IGNITION)[1];
            let squeeze = ((crown - low) / (high - low).max(0.01)).clamp(0.0, 1.0);
            return [crown, fill, squeeze, 2.0];
        }
        if (IGNITION + 1..POWER_END + 22).contains(&phase) {
            let flame = smooth_unit((phase - IGNITION) as f32 / 13.0)
                * (1.0 - smooth_unit(phase.saturating_sub(POWER_END - 26) as f32 / 48.0));
            if self.has_active_source(scene, &[PetrolRole::Power, PetrolRole::PistonFlame]) {
                return [crown, flame, 0.0, 3.0];
            }
        }
        if let Some((start, end)) = self.exhaust_window
            && (start..=end).contains(&phase)
            && self.has_active_source(
                scene,
                &[
                    PetrolRole::Exhaust,
                    PetrolRole::ExhaustJet,
                    PetrolRole::ExhaustJetPulse,
                    PetrolRole::ExhaustPuff,
                ],
            )
        {
            let smoke = smooth_unit((phase - start) as f32 / 8.0)
                * smooth_unit((end + 1 - phase) as f32 / 16.0);
            return [crown, smoke, 0.0, 4.0];
        }
        [0.; 4]
    }

    pub(crate) fn spark(&self, scene: &FireSimulation, tick: u64) -> [f32; 4] {
        let age = (tick % CYCLE_STEPS).checked_sub(IGNITION);
        let Some(age) = age.filter(|&age| age < 7) else {
            return [0.; 4];
        };
        if !self.motion.gases(tick - age).ignition {
            return [0.; 4];
        }
        self.emitters
            .iter()
            .filter(|(_, role)| *role == PetrolRole::Ignition)
            .find_map(|&(id, _)| {
                let emitter = scene.emitter_preview(id)?;
                let [x, y, z] = emitter.position;
                (emitter.options.active && emitter.burst_mode).then_some([
                    x,
                    y,
                    z,
                    1.0 - age as f32 / 7.0,
                ])
            })
            .unwrap_or([0.; 4])
    }

    pub(crate) fn new(
        scene: &mut FireSimulation,
        bytes: &[u8],
        emitters: Vec<(ObjectId, PetrolRole)>,
    ) -> Result<Self> {
        let motion = Motion::load(bytes)?;
        let intake = motion
            .valve_window(motion.intake_valve)
            .map(|(start, end)| IntakeAnimation { start, end });
        let exhaust_window = motion.valve_window(motion.exhaust_valve);
        let [x, crown, z] = motion.crown(0);
        let mut add_box = |position, size, yaw| {
            scene.add_collider(Collider::analytic(
                AnalyticCollider::Box { size },
                RigidTransform::euler_xyz(position, [0., yaw, 0.])?,
            )?)
        };
        let piston = add_box([x, crown - 0.2, z], [0.76, 0.4, 0.76], 0.)?;
        // 八片缸壁围出缸孔，缸盖和两侧管道负责约束进排气。
        for side in 0..8 {
            let yaw = side as f32 * 45.;
            let (sine, cosine) = yaw.to_radians().sin_cos();
            add_box([sine * 0.402, 2.5, cosine * 0.402], [0.34, 1.5, 0.18], yaw)?;
        }
        for (position, size) in [
            ([0., 3.59, -0.04], [2.16, 0.22, 0.84]),
            ([0., 3.38, 0.26], [2., 0.36, 0.16]),
            ([0., 3.38, -0.34], [2., 0.36, 0.16]),
        ] {
            add_box(position, size, 0.)?;
        }
        for side in [-1., 1.] {
            for (position, size) in [
                ([side * 0.96, 3.36, -0.04], [0.16, 0.32, 0.72]),
                ([side * 0.41, 3.16, -0.04], [0.2, 0.18, 0.72]),
                ([side * 0.82, 2.86, 0.14], [0.86, 0.68, 0.16]),
                ([side * 0.82, 2.86, -0.24], [0.86, 0.68, 0.16]),
                ([side * 0.92, 3.14, -0.05], [0.16, 0.34, 0.44]),
                ([side * 1.04, 3.04, -0.05], [0.42, 0.16, 0.44]),
                ([side * 0.86, 2.54, -0.05], [0.78, 0.18, 0.44]),
            ] {
                add_box(position, size, 0.)?;
            }
        }
        let gates = [
            add_box([-0.66, 3.18, -0.04], [0.38, 0.16, 0.52], 0.)?,
            add_box([0.66, 3.18, -0.04], [0.38, 0.16, 0.52], 0.)?,
        ];
        Ok(Self {
            motion,
            emitters,
            piston,
            gates,
            last_burst: None,
            intake,
            exhaust_window,
        })
    }
}

impl PreviewScript for PetrolRuntime {
    fn reset(&mut self) {
        self.last_burst = None;
    }

    fn step(
        &mut self,
        scene: &mut FireSimulation,
        tick: u64,
        advance: &mut dyn FnMut(&mut FireSimulation) -> Result<()>,
    ) -> Result<()> {
        let gases = self.motion.gases(tick);
        let [x, crown, z] = self.motion.crown(tick);
        for (id, position) in [
            (self.piston, [x, crown - 0.2, z]),
            (
                self.gates[0],
                [if gases.intake { -4. } else { -0.66 }, 3.18, -0.04],
            ),
            (
                self.gates[1],
                [if gases.exhaust { 4. } else { 0.66 }, 3.18, -0.04],
            ),
        ] {
            if let Some(collider) = scene.collider_mut(id) {
                collider.set_transform(RigidTransform::translation(position)?);
            }
        }
        // 求解时启用当前阶段的发射器，随后恢复作者的开关和位姿。
        let mut restore = Vec::with_capacity(self.emitters.len());
        let mut restore_meshes = Vec::new();
        let fire_burst = (gases.ignition || gases.exhaust_puff) && self.last_burst != Some(tick);
        let result = (|| {
            for &(id, role) in &self.emitters {
                let Some(authored) = scene.emitter_preview(id) else {
                    continue;
                };
                let active = gases.active(role);
                if authored.burst_mode {
                    if fire_burst
                        && authored.options.active
                        && active
                        && matches!(role, PetrolRole::Ignition | PetrolRole::ExhaustPuff)
                    {
                        scene.trigger_emitter_burst(id)?;
                    }
                    continue;
                }
                let mut animated = authored;
                animated.options.active &= active;
                if active
                    && let Some((start, end)) = self.exhaust_window
                    && matches!(
                        role,
                        PetrolRole::Exhaust | PetrolRole::ExhaustJet | PetrolRole::ExhaustJetPulse
                    )
                {
                    let phase = tick % CYCLE_STEPS;
                    let age = phase - start;
                    // 阀门回座前逐渐减小新增烟气，存量烟气的速度继续由求解器输运。
                    let feed = smooth_unit((end + 1 - phase) as f32 / EXHAUST_CLOSE_TAPER as f32);
                    let emission = &mut animated.options.emission;
                    emission.flame *= feed;
                    emission.heat *= feed;
                    emission.smoke *= feed;
                    emission.fuel *= feed;
                    if role == PetrolRole::ExhaustJetPulse {
                        animated.options.active &= age < EXHAUST_PULSE_STEPS;
                        emission.smoke *=
                            1.0 - smooth_unit(age as f32 / EXHAUST_PULSE_STEPS as f32);
                    } else if role == PetrolRole::ExhaustJet
                        && let Some(velocity) = &mut animated.options.velocity
                    {
                        velocity.speed *= 1.24 - 0.24 * smooth_unit(age as f32 / 32.0);
                    }
                }
                if role == PetrolRole::IntakeDisk
                    && let Some(intake) = self.intake
                {
                    intake.apply(&mut animated, tick);
                }
                if role == PetrolRole::PistonFlame {
                    animated.position[1] += (crown + 0.14).min(3.22) - 3.22;
                }
                if animated != authored {
                    // 球体直接复原方向，避免每步重复归一化。圆盘缩径时复用原采样。
                    let authored_emitter = (animated.shape == EmitterShape::Sphere
                        || (animated.shape == EmitterShape::Disk
                            && animated.options.radius != authored.options.radius))
                        .then(|| scene.emitter(id).cloned())
                        .flatten();
                    scene.configure_emitter_preview(id, animated)?;
                    if let Some(authored_emitter) = authored_emitter {
                        restore_meshes.push((id, authored_emitter));
                    } else {
                        restore.push((id, authored));
                    }
                }
            }
            if fire_burst {
                self.last_burst = Some(tick);
            }
            advance(scene)
        })();
        for (id, authored_mesh) in restore_meshes {
            if let Some(emitter) = scene.emitter_mut(id) {
                *emitter = authored_mesh;
            }
        }
        for (id, authored) in restore {
            scene.configure_emitter_preview(id, authored)?;
        }
        result
    }
    fn status(&self, tick: u64) -> Option<&'static str> {
        Some(stroke(tick))
    }

    fn node_poses(&self, tick: u64) -> Option<&[Mat4]> {
        Some(self.motion.worlds(tick))
    }

    fn appearance(&self, scene: &FireSimulation, tick: u64) -> PreviewAppearance {
        let [x, y, z, flash] = self.spark(scene, tick);
        let crown = self.motion.crown(tick)[1];
        let chamber = self.chamber_gas(scene, tick, crown);
        let overlay = if flash > 0.0 {
            [x, y, z, flash]
        } else if chamber[1] > 0.0 {
            chamber
        } else {
            [0.; 4]
        };
        PreviewAppearance {
            overlay,
            overlay_light: (flash > 0.0).then_some(ScenePointLight {
                position: [x, y, z],
                color: [0.22, 0.57, 1.0],
                intensity: 0.095 * flash,
                distance: 0.34,
            }),
            // 仅传递随时间变化的材质参数，剖切尺寸在演示着色器中定义。
            volume_material: [
                crown,
                self.intake_visibility(scene, tick),
                self.intake_tail(tick),
                // 正值是缸内混合气浓度，负值是排气关阀后喷口的清空进度。
                if chamber[3] == 2.0 {
                    chamber[1]
                } else {
                    -self.exhaust_nozzle_clearance(tick)
                },
            ],
            volume_light: Some([[-0.42, 0.64, 0.65, 1.8], [1.; 4], [0.31, 0.34, 0.38, 0.0]]),
        }
    }
}

fn animate_intake_disk(emitter: &mut EmitterPreview, progress: f32) {
    // 圆盘先在口外收束。进入后沿进气道拐向气门，盘面始终垂直于流向。
    const CYLINDER: f32 = 0.91;
    let approach = (progress / INTAKE_MOUTH).min(1.0);
    let turn = ((progress - INTAKE_MOUTH) / (CYLINDER - INTAKE_MOUTH)).clamp(0.0, 1.0);
    let radius = emitter.options.radius;
    let throat = radius.min(0.105);
    let shrink = approach * approach * (3.0 - 2.0 * approach);
    emitter.options.radius = radius + (throat - radius) * shrink;
    let p1 = Vec3::new(0.32, 0.03, 0.0);
    let p2 = Vec3::new(0.58, 0.71, 0.0);
    let p3 = Vec3::new(1.08, 0.34, 0.0);
    let rest = 1.0 - turn;
    let curve =
        p1 * (3.0 * rest * rest * turn) + p2 * (3.0 * rest * turn * turn) + p3 * turn.powi(3);
    let direction = p1 * rest.powi(2) + (p2 - p1) * (2.0 * rest * turn) + (p3 - p2) * turn.powi(2);
    emitter.position[0] += 1.22 * approach + curve.x;
    emitter.position[1] += 0.04 * approach + curve.y;
    emitter.rotation[2] += direction.y.atan2(direction.x).to_degrees();
    // 收束后单位面积的发射量增加，窄管里的气流不会被口外的大圆盘盖住。
    emitter.options.emission.smoke =
        (emitter.options.emission.smoke * (1.0 + 1.9 * shrink)).min(100.0);
    emitter.options.emission.fuel =
        (emitter.options.emission.fuel * (1.0 + 0.65 * shrink)).min(100.0);
    if let Some(velocity) = &mut emitter.options.velocity {
        // 网格发射速度在圆盘局部空间中读取，Y 轴正好是盘面法线。
        velocity.direction = [0.0, 1.0, 0.0];
        velocity.speed *= 1.0 + turn * 0.45;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intake_disk_contracts_before_entering_the_port() {
        let loaded = crate::preset_data::load(crate::preset_catalog::PETROL).unwrap();
        let &(disk, _) = loaded
            .petrol_emitters
            .iter()
            .find(|(_, role)| *role == PetrolRole::IntakeDisk)
            .unwrap();
        let authored = loaded.scene.emitter_preview(disk).unwrap();
        assert_eq!(authored.shape, EmitterShape::Disk);
        let mut approach = authored;
        let mut mouth = authored;
        let mut inside = authored;
        animate_intake_disk(&mut approach, 0.30);
        animate_intake_disk(&mut mouth, 0.60);
        animate_intake_disk(&mut inside, 1.0);
        assert!(authored.options.radius > approach.options.radius);
        assert!(approach.options.radius > mouth.options.radius);
        assert!((mouth.options.radius - 0.105).abs() < 1e-6);
        assert_eq!(mouth.options.radius, inside.options.radius);
        assert!(approach.position[0] < mouth.position[0] && mouth.position[0] < inside.position[0]);
        assert!(mouth.position[1] < inside.position[1]);
        assert!(inside.rotation[2] < mouth.rotation[2]);
    }

    #[test]
    fn intake_gizmo_hides_between_openings_but_can_be_edited_when_paused() {
        let loaded = crate::preset_data::load(crate::preset_catalog::PETROL).unwrap();
        let &(disk, _) = loaded
            .petrol_emitters
            .iter()
            .find(|(_, role)| *role == PetrolRole::IntakeDisk)
            .unwrap();
        let authored = loaded.scene.emitter_preview(disk).unwrap();
        let motion = Motion::load(crate::preset_catalog::PETROL_ASSETS.stages).unwrap();
        let (start, end) = motion.valve_window(motion.intake_valve).unwrap();
        let intake = IntakeAnimation { start, end };

        let first = intake.gizmo(authored, start, true).unwrap();
        let last = intake.gizmo(authored, end, true).unwrap();
        assert_eq!(first.position, authored.position);
        assert_ne!(last.position, first.position);
        for tick in end + 1..CYCLE_STEPS + start {
            assert!(intake.gizmo(authored, tick, true).is_none());
            assert_eq!(intake.gizmo(authored, tick, false), Some(authored));
        }
        assert_eq!(
            intake.gizmo(authored, CYCLE_STEPS + start, true),
            Some(first)
        );
    }

    #[test]
    fn intake_is_emitting_before_the_trail_reveals_at_the_mouth() {
        let mut preset = crate::preset_data::load(crate::preset_catalog::PETROL).unwrap();
        let &(disk, _) = preset
            .petrol_emitters
            .iter()
            .find(|(_, role)| *role == PetrolRole::IntakeDisk)
            .unwrap();
        let mut runtime = PetrolRuntime::new(
            &mut preset.scene,
            crate::preset_catalog::PETROL_ASSETS.stages,
            preset.petrol_emitters,
        )
        .unwrap();
        let IntakeAnimation { start, end } = runtime.intake.unwrap();
        let mouth = start + ((end - start) as f32 * INTAKE_MOUTH).floor() as u64;
        let authored = preset.scene.emitter_preview(disk).unwrap();
        let mut displayed = authored;
        let intake = runtime.intake.unwrap();
        intake.apply(&mut displayed, mouth - 10);
        runtime
            .step(&mut preset.scene, mouth - 10, &mut |scene| {
                let moving = scene.emitter_preview(disk).unwrap();
                assert!(moving.options.active);
                assert!(moving.position[0] > authored.position[0]);
                assert!(moving.options.emission.smoke > 0.0);
                assert_eq!(moving, displayed);
                Ok(())
            })
            .unwrap();
        assert_eq!(preset.scene.emitter_preview(disk), Some(authored));
        let mut seated = authored;
        intake.apply(&mut seated, end + 1);
        assert_eq!(seated, authored);
        assert_eq!(runtime.intake_visibility(&preset.scene, mouth), 0.0);
        let after_crossing = runtime.intake_visibility(&preset.scene, mouth + 3);
        assert!(after_crossing > 0.0 && after_crossing < 1.0);
        assert_eq!(runtime.intake_visibility(&preset.scene, end), 1.0);
        assert_eq!(runtime.intake_visibility(&preset.scene, CYCLE_STEPS), 0.0);
    }

    #[test]
    fn seated_exhaust_stops_feeding_and_the_tail_crosses_into_intake() {
        let mut preset = crate::preset_data::load(crate::preset_catalog::PETROL).unwrap();
        let roles = preset.petrol_emitters.clone();
        let mut runtime = PetrolRuntime::new(
            &mut preset.scene,
            crate::preset_catalog::PETROL_ASSETS.stages,
            preset.petrol_emitters,
        )
        .unwrap();
        let (start, end) = runtime.exhaust_window.unwrap();
        let authored: Vec<_> = roles
            .iter()
            .map(|&(id, role)| (id, role, preset.scene.emitter_preview(id).unwrap()))
            .collect();
        for tick in [end + 1 - EXHAUST_CLOSE_TAPER, end, end + 1, CYCLE_STEPS] {
            runtime
                .step(&mut preset.scene, tick, &mut |scene| {
                    for &(id, role, source) in &authored {
                        let animated = scene.emitter_preview(id).unwrap();
                        match role {
                            PetrolRole::Exhaust | PetrolRole::ExhaustJet if tick <= end => {
                                assert!(animated.options.active);
                                let smoke = animated.options.emission.smoke;
                                if tick == end {
                                    assert!(smoke > 0.0 && smoke < source.options.emission.smoke);
                                } else {
                                    assert_eq!(smoke, source.options.emission.smoke);
                                }
                            }
                            PetrolRole::Exhaust
                            | PetrolRole::ExhaustJet
                            | PetrolRole::ExhaustJetPulse => {
                                assert!(!animated.options.active);
                            }
                            _ => {}
                        }
                    }
                    Ok(())
                })
                .unwrap();
            for &(id, _, source) in &authored {
                assert_eq!(preset.scene.emitter_preview(id), Some(source));
            }
        }
        let clearance = |tick| runtime.exhaust_nozzle_clearance(tick);
        assert_eq!(clearance(end), 0.0);
        assert!((0.0..1.0).contains(&clearance(end + 1)));
        assert!(clearance(CYCLE_STEPS) > clearance(CYCLE_STEPS - 1));
        assert_eq!(clearance(end + EXHAUST_TAIL_STEPS), 1.0);
        assert_eq!(clearance(CYCLE_STEPS + start), 0.0);
    }

    #[test]
    fn retained_charge_follows_piston_until_ignition_and_exhaust_pulse_leads_jet() {
        let mut preset = crate::preset_data::load(crate::preset_catalog::PETROL).unwrap();
        let &(pulse, _) = preset
            .petrol_emitters
            .iter()
            .find(|(_, role)| *role == PetrolRole::ExhaustJetPulse)
            .unwrap();
        let mut runtime = PetrolRuntime::new(
            &mut preset.scene,
            crate::preset_catalog::PETROL_ASSETS.stages,
            preset.petrol_emitters,
        )
        .unwrap();
        let end = runtime.intake.unwrap().end;
        let closed = end + 1;
        assert_eq!(runtime.intake_tail(closed), 1.0);
        assert!((runtime.intake_tail(closed + INTAKE_TRAIL_FADE / 2) - 0.5).abs() < 1e-6);
        assert_eq!(runtime.intake_tail(closed + INTAKE_TRAIL_FADE), 0.0);
        let early = runtime.appearance(&preset.scene, STROKE_STEPS).overlay;
        let late = runtime.appearance(&preset.scene, IGNITION - 1).overlay;
        assert_eq!(early[3], 2.0);
        assert_eq!(late[3], 2.0);
        assert!(late[0] > early[0] && late[2] > early[2]);
        assert_eq!(runtime.appearance(&preset.scene, IGNITION).overlay[3], 1.0);
        assert_eq!(
            runtime.appearance(&preset.scene, IGNITION + 8).overlay[3],
            3.0
        );

        let (start, _) = runtime.exhaust_window.unwrap();
        assert_eq!(runtime.appearance(&preset.scene, start + 8).overlay[3], 4.0);
        for (tick, active) in [(start, true), (start + EXHAUST_PULSE_STEPS, false)] {
            runtime
                .step(&mut preset.scene, tick, &mut |scene| {
                    let preview = scene.emitter_preview(pulse).unwrap();
                    assert_eq!(preview.options.active, active);
                    let jet = preview.options.velocity.unwrap();
                    assert!(jet.direction[0] > 0.97 && jet.speed > 6.0);
                    Ok(())
                })
                .unwrap();
        }
        assert!(preset.scene.emitter_preview(pulse).unwrap().options.active);
    }

    #[test]
    fn cycle_gates_follow_valve_motion_and_fire_bursts_once_per_cycle() {
        let lift = Mat4::compose(
            Vec3::new(0.0, 0.01, 0.0),
            Quat::IDENTITY,
            Vec3::new(1.0, 1.0, 1.0),
        );
        let worlds = (0..CYCLE_STEPS)
            .map(|tick| {
                let mut valves = [Mat4::IDENTITY; 2];
                if (12..108).contains(&tick) {
                    valves[0] = lift;
                }
                if (372..468).contains(&tick) {
                    valves[1] = lift;
                }
                Box::<[Mat4]>::from(valves)
            })
            .collect();
        let motion = Motion {
            worlds,
            piston: 0,
            intake_valve: 0,
            exhaust_valve: 1,
        };

        for tick in 0..2 * CYCLE_STEPS {
            let phase = tick % CYCLE_STEPS;
            let gases = motion.gases(tick);
            assert_eq!(gases.intake, (12..108).contains(&phase), "{tick}");
            assert_eq!(gases.ignition, phase == 240, "{tick}");
            assert_eq!(gases.power, (241..339).contains(&phase), "{tick}");
            assert_eq!(gases.exhaust, (372..468).contains(&phase), "{tick}");
            assert_eq!(gases.exhaust_puff, phase == 372, "{tick}");
        }
    }
}
