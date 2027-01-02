//! 系统和烟火对象共用的属性投影。结构变化与字段修改都进入原特效草稿。
use super::super::force_kind::{FORCE_KINDS, force_index, force_preset};
use super::super::hierarchy::FireObjectType;
use super::fire_fields::fire_mut;
use super::fluid_fields::FluidPanel;
use super::*;
use cell_3d::effects::{
    EffectForce, FireBrickSize, FireColliderShape, FireForce, FireForceField, FireGridDivisor,
    FireObject, FireObjectKind, FirePreset, FireReconstructionFilter, FireShape,
    FireSimulationDefinition, MAX_EFFECT_COLLIDERS, MAX_EFFECT_EMITTERS, MAX_EFFECT_FORCES,
    MAX_EFFECT_SYSTEMS, MAX_FIRE_OBJECTS, MAX_FIRE_SYSTEMS, MAX_FLUID_SYSTEMS, fire_object_ops,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Anchor,
    Ground,
    Correction,
    Fuel,
    ColorRamp,
    Light,
    Half,
    Velocity,
    Brick,
    VelocityGrid,
    SmokeGrid,
    LightGrid,
    Filter,
    Mode,
    EmitterPath,
    InitialTrail,
    TimedEmission,
    EmitterShape,
    ColliderShape,
    ColliderPath,
    ForceKind,
    Scope,
    Target,
}

pub(super) struct SystemPanel {
    common: WidgetId,
    pub(super) bindings: force_bindings::BindingList,
    pub(super) collider_bindings: force_bindings::BindingList,
    pub(super) fluid: FluidPanel,
    order: WidgetId,
    pub(super) up: WidgetId,
    down: WidgetId,
    pub(super) name: WidgetId,
    pub(super) emitter_progress: WidgetId,
    pub(super) collider_progress: WidgetId,
    pub(super) enabled: WidgetId,
    pub(super) duplicate: WidgetId,
    pub(super) delete: WidgetId,
    pub(super) preset: WidgetId,
    pub(super) add_preset: WidgetId,
    preset_index: usize,
    pub(super) controls: Vec<(Control, WidgetId)>,
    groups: Vec<(Group, WidgetId)>,
}

#[derive(Clone, Copy)]
enum Group {
    Particles,
    Simulation,
    Fuel,
    ColorRamp,
    Emitter,
    PathMotion,
    InitialTrail,
    StaticEmitter,
    EmissionWindow,
    Continuous,
    SphereRadius,
    BoxSize,
    Burst,
    Force,
    PrivateScope,
    Scoped,
    Wind,
    Turbulence,
    Centered,
    Vortex,
    Collider,
    ColliderPath,
    ColliderMotion,
    ColliderBox,
    ColliderSphere,
    ColliderEllipsoid,
}

struct Builder<'a> {
    controls: Vec<(Control, WidgetId)>,
    groups: Vec<(Group, WidgetId)>,
    numbers: &'a mut Vec<(FieldSpec, WidgetId)>,
}

impl Builder<'_> {
    fn check(&mut self, body: &mut eui::VBox, label: &str, key: Control) {
        self.controls.push((key, add_checkbox_row(body, label)));
    }

    fn select(&mut self, body: &mut eui::VBox, label: &str, key: Control) {
        self.controls.push((key, add_select_row(body, label)));
    }

    fn group(&mut self, parent: &mut eui::VBox, group: Group, body: impl Widget + 'static) {
        self.groups
            .push((group, push_vis(parent, Box::new(body), false)));
    }

    fn scalar(
        &mut self,
        body: &mut eui::VBox,
        label: &str,
        key: FireField,
        min: f64,
        max: f64,
        step: f64,
    ) {
        let integer = matches!(key, FireField::Budget | FireField::Steps);
        add_num_row(
            body,
            self.numbers,
            label,
            fspec(NumField::Fire(key, 0), min, max, step, integer),
            None,
        );
    }

    fn vector(
        &mut self,
        body: &mut eui::VBox,
        label: &str,
        key: FireField,
        min: f64,
        max: f64,
        step: f64,
    ) {
        let [x, y, z] = [0, 1, 2].map(|i| fspec(NumField::Fire(key, i), min, max, step, false));
        if matches!(key, FireField::FlameColor | FireField::SmokeColor) {
            add_rgb_row(body, self.numbers, label, x, y, z);
        } else {
            add_xyz_row(body, self.numbers, label, x, y, z);
        }
    }

    fn simulation(&mut self, root: &mut eui::VBox) -> (WidgetId, WidgetId) {
        use FireField::*;
        let mut panel = inspector_collapse();
        let mut body = inspector_vbox();
        let preset = add_select_row(&mut body, "预设");
        let [add] = add_action_row(&mut body, ["从预设新建烟火模拟"]);
        section(&mut panel, "preset", "新建独立模拟", body, false);
        let mut body = inspector_vbox();
        self.select(&mut body, "锚点", Control::Anchor);
        self.check(&mut body, "地面碰撞", Control::Ground);
        self.scalar(&mut body, "体素截止值", Cutoff, 0., 1., 0.005);
        self.scalar(&mut body, "浮力", Buoyancy, 0., 20., 0.05);
        self.scalar(&mut body, "烟雾重量", Weight, 0., 20., 0.01);
        self.scalar(&mut body, "速度阻尼", Damping, 0., 20., 0.01);
        self.scalar(&mut body, "涡量约束", Vorticity, 0., 20., 0.05);
        section(&mut panel, "simulation", "模拟与运动", body, true);

        let mut body = inspector_vbox();
        self.vector(&mut body, "线性颜色", FlameColor, 0., 1., 0.01);
        self.scalar(&mut body, "亮度", Brightness, 0., 20., 0.05);
        self.scalar(&mut body, "消光", Opacity, 0., 20., 0.01);
        self.scalar(&mut body, "最高温度 K", Temperature, 800., 10000., 50.);
        self.scalar(&mut body, "烟尘发光", SootGlow, 0., 5., 0.05);
        self.scalar(&mut body, "寿命（秒）", Lifespan, 0.01, 5., 0.01);
        self.scalar(&mut body, "产热速率", HeatRate, 0., 20., 0.05);
        self.scalar(&mut body, "产烟速率", SmokeRate, 0., 20., 0.05);
        self.scalar(&mut body, "膨胀率", Expansion, 0., 20., 0.01);
        self.scalar(&mut body, "冷却率", Cooling, 0., 20., 0.01);
        self.check(&mut body, "启用颜色渐变", Control::ColorRamp);
        let mut ramp = inspector_vbox();
        add_pair_row(
            &mut ramp,
            self.numbers,
            "渐变时间",
            (
                "起",
                fspec(NumField::FireRamp(RampField::Start), 0., 7199., 1., true),
            ),
            (
                "止",
                fspec(NumField::FireRamp(RampField::End), 1., 7200., 1., true),
            ),
        );
        add_note_row(&mut ramp, "每秒 120 tick，从火焰颜色渐变至目标色。");
        let [r, g, b] =
            [0, 1, 2].map(|i| fspec(NumField::FireRamp(RampField::Color(i)), 0., 1., 0.01, false));
        add_rgb_row(&mut ramp, self.numbers, "目标色", r, g, b);
        add_num_row(
            &mut ramp,
            self.numbers,
            "末端亮度",
            fspec(
                NumField::FireRamp(RampField::Brightness),
                0.,
                10.,
                0.05,
                false,
            ),
            None,
        );
        self.group(&mut body, Group::ColorRamp, ramp);
        section(&mut panel, "flame", "火焰", body, true);

        let mut body = inspector_vbox();
        self.vector(&mut body, "线性颜色", SmokeColor, 0., 1., 0.005);
        self.scalar(&mut body, "消散率", Dissipation, 0., 20., 0.01);
        self.scalar(&mut body, "密度", Density, 0., 20., 0.05);
        self.scalar(&mut body, "散射", Scattering, -0.9, 0.9, 0.01);
        self.scalar(&mut body, "阴影密度", Shadow, 0., 20., 0.05);
        section(&mut panel, "smoke", "烟雾", body, false);

        let mut body = inspector_vbox();
        self.check(&mut body, "启用燃料", Control::Fuel);
        let mut fuel = inspector_vbox();
        self.scalar(&mut fuel, "点火阈值", Ignition, 0., 100., 0.05);
        self.scalar(&mut fuel, "燃烧速率", BurnRate, 0., 100., 0.05);
        self.group(&mut body, Group::Fuel, fuel);
        section(&mut panel, "fuel", "燃料", body, false);

        let mut body = inspector_vbox();
        self.check(&mut body, "照亮场景", Control::Light);
        self.scalar(&mut body, "照明强度", Intensity, 0., 20., 0.05);
        self.select(&mut body, "光照网格", Control::LightGrid);
        self.select(&mut body, "重建滤波", Control::Filter);
        self.scalar(&mut body, "射线步数", Steps, 8., 1024., 8.);
        self.check(&mut body, "半分辨率", Control::Half);
        section(&mut panel, "rendering", "照明与渲染", body, false);

        let mut body = inspector_vbox();
        self.scalar(&mut body, "体素尺寸", VoxelSize, 0.005, 4., 0.005);
        self.scalar(&mut body, "体素预算", Budget, 4096., 262144., 4096.);
        self.select(&mut body, "砖块边长", Control::Brick);
        self.select(&mut body, "速度网格", Control::VelocityGrid);
        self.select(&mut body, "烟雾网格", Control::SmokeGrid);
        self.check(&mut body, "细节修正", Control::Correction);
        section(&mut panel, "quality", "网格质量", body, false);
        self.group(root, Group::Simulation, panel);
        (preset, add)
    }

    fn emitter(&mut self, root: &mut eui::VBox) -> WidgetId {
        use FireField::*;
        let mut body = inspector_vbox();
        self.select(&mut body, "发射模式", Control::Mode);
        self.select(&mut body, "绑定曲线", Control::EmitterPath);
        let mut motion = fire_motion::fields(self.numbers);
        let progress = text_row(&mut motion, "进度采样");
        add_note_row(&mut motion, "等时采样，如 0, 0.25, 1。留空匀速。");
        self.check(&mut motion, "开场拖尾", Control::InitialTrail);
        let trail = fire_motion::trail_fields(self.numbers);
        self.group(&mut motion, Group::InitialTrail, trail);
        self.group(&mut body, Group::PathMotion, motion);
        let mut timing = inspector_vbox();
        self.check(&mut timing, "定时发射", Control::TimedEmission);
        let mut window = inspector_vbox();
        add_pair_row(
            &mut window,
            self.numbers,
            "发射时间",
            (
                "起",
                fspec(NumField::Fire(EmissionWindow, 0), 0., 7199., 1., true),
            ),
            (
                "止",
                fspec(NumField::Fire(EmissionWindow, 1), 1., 7200., 1., true),
            ),
        );
        add_note_row(&mut window, "每秒 120 tick，仅在指定时间段内发射。");
        self.group(&mut timing, Group::EmissionWindow, window);
        self.group(&mut body, Group::StaticEmitter, timing);
        self.vector(&mut body, "位置", Position, -100., 100., 0.01);
        let mut continuous = inspector_vbox();
        self.vector(&mut continuous, "旋转（度）", Rotation, -360., 360., 1.);
        self.select(&mut continuous, "形状", Control::EmitterShape);
        let mut radius = inspector_vbox();
        self.scalar(&mut radius, "半径", Radius, 0.01, 16., 0.01);
        self.group(&mut continuous, Group::SphereRadius, radius);
        let mut size = inspector_vbox();
        self.vector(&mut size, "尺寸", Size, 0.01, 16., 0.01);
        self.group(&mut continuous, Group::BoxSize, size);
        self.charge(&mut continuous, [Flame, Heat, Smoke, Fuel]);
        self.check(&mut continuous, "初速度", Control::Velocity);
        self.vector(&mut continuous, "方向", Direction, -100., 100., 0.01);
        self.scalar(&mut continuous, "速度", Speed, 0., 50., 0.05);
        self.group(&mut body, Group::Continuous, continuous);

        let mut burst = inspector_vbox();
        self.scalar(&mut burst, "爆发半径", BurstRadius, 0.01, 16., 0.01);
        self.charge(&mut burst, [BurstFlame, BurstHeat, BurstSmoke, BurstFuel]);
        self.scalar(&mut burst, "扩张速度", Outward, 0., 50., 0.05);
        self.scalar(&mut burst, "扰动尺度", Period, 0.01, 32., 0.01);
        self.scalar(&mut burst, "扰动强度", Variation, 0., 1., 0.01);
        self.group(&mut body, Group::Burst, burst);
        let mut panel = inspector_collapse();
        section(&mut panel, "emitter", "烟火发射器", body, true);
        self.group(root, Group::Emitter, panel);
        progress
    }

    fn charge(&mut self, body: &mut eui::VBox, [flame, heat, smoke, fuel]: [FireField; 4]) {
        self.scalar(body, "火焰寿命比", flame, 0., 1., 0.01);
        self.scalar(body, "热量", heat, 0., 100., 0.1);
        self.scalar(body, "烟雾", smoke, 0., 100., 0.1);
        self.scalar(body, "燃料", fuel, 0., 100., 0.1);
    }

    fn force(&mut self, root: &mut eui::VBox) {
        use FireField::*;
        let mut body = inspector_vbox();
        self.select(&mut body, "力场类型", Control::ForceKind);
        let mut private = inspector_vbox();
        self.select(&mut private, "作用范围", Control::Scope);
        self.group(&mut body, Group::PrivateScope, private);
        let mut scope = inspector_vbox();
        self.select(&mut scope, "关联发射器", Control::Target);
        self.group(&mut body, Group::Scoped, scope);

        let mut wind = inspector_vbox();
        self.vector(&mut wind, "风向", WindDirection, -100., 100., 0.01);
        self.scalar(&mut wind, "风力", WindStrength, 0., 50., 0.05);
        self.group(&mut body, Group::Wind, wind);
        let mut turbulence = inspector_vbox();
        self.scalar(
            &mut turbulence,
            "湍流强度",
            TurbulenceStrength,
            0.,
            50.,
            0.05,
        );
        self.scalar(&mut turbulence, "湍流尺度", Scale, 0.01, 32., 0.01);
        self.group(&mut body, Group::Turbulence, turbulence);
        let mut centered = inspector_vbox();
        self.vector(&mut centered, "中心", Center, -100., 100., 0.01);
        self.scalar(&mut centered, "强度", Strength, -50., 50., 0.05);
        self.scalar(&mut centered, "半径", ForceRadius, 0.01, 32., 0.01);
        self.group(&mut body, Group::Centered, centered);
        let mut vortex = inspector_vbox();
        self.vector(&mut vortex, "旋转轴", Axis, -100., 100., 0.01);
        self.scalar(&mut vortex, "升力", Lift, -50., 50., 0.05);
        self.scalar(&mut vortex, "向内吸力", Inward, 0., 50., 0.05);
        self.group(&mut body, Group::Vortex, vortex);
        let mut panel = inspector_collapse();
        section(&mut panel, "force", "力场", body, true);
        self.group(root, Group::Force, panel);
    }

    fn collider(&mut self, root: &mut eui::VBox) -> WidgetId {
        use FireField::*;
        let mut body = inspector_vbox();
        self.select(&mut body, "碰撞形状", Control::ColliderShape);
        let mut size = inspector_vbox();
        self.vector(&mut size, "尺寸", ColliderSize, 0.01, 64., 0.01);
        self.group(&mut body, Group::ColliderBox, size);
        let mut radius = inspector_vbox();
        self.scalar(&mut radius, "半径", ColliderRadius, 0.01, 32., 0.01);
        self.group(&mut body, Group::ColliderSphere, radius);
        let mut radii = inspector_vbox();
        self.vector(&mut radii, "三轴半径", ColliderRadii, 0.01, 32., 0.01);
        self.group(&mut body, Group::ColliderEllipsoid, radii);
        let mut path = inspector_vbox();
        self.select(&mut path, "绑定曲线", Control::ColliderPath);
        add_note_row(&mut path, "仅支持烟火。绑定前请解除普通粒子碰撞。");
        let mut timing = inspector_vbox();
        add_pair_row(
            &mut timing,
            self.numbers,
            "移动时间",
            (
                "起",
                fspec(
                    NumField::FirePath(FirePathField::ColliderStart),
                    0.,
                    7199.,
                    1.,
                    true,
                ),
            ),
            (
                "止",
                fspec(
                    NumField::FirePath(FirePathField::ColliderEnd),
                    1.,
                    7200.,
                    1.,
                    true,
                ),
            ),
        );
        add_note_row(&mut timing, "每秒 120 tick，按曲线相对起点的位移移动。");
        let progress = text_row(&mut timing, "进度采样");
        add_note_row(&mut timing, "等时采样，如 0, 1, 0 往返。留空匀速。");
        self.group(&mut path, Group::ColliderMotion, timing);
        self.group(&mut body, Group::ColliderPath, path);
        let mut panel = inspector_collapse();
        section(&mut panel, "collider", "碰撞体", body, true);
        self.group(root, Group::Collider, panel);
        progress
    }
}

pub(super) fn section(
    panel: &mut eui::Collapse,
    key: &str,
    title: &str,
    body: eui::VBox,
    open: bool,
) {
    panel
        .add_item(eui::CollapseItem::new(key, title, body))
        .expect("unique section");
    let _ = panel.set_expanded(key, open);
}

fn text_row(body: &mut eui::VBox, label: &str) -> WidgetId {
    let mut input = eui::TextInput::new();
    input.set_submit_on_blur(true);
    input.set_theme_style(|_, style| {
        style.font_size = 12.;
        style.min_size = Vec2::new(0., 24.);
    });
    let id = input.id();
    push_inspector_row(body, label, Box::new(input));
    id
}

impl SystemPanel {
    pub(super) fn new(root: &mut eui::VBox, numbers: &mut Vec<(FieldSpec, WidgetId)>) -> Self {
        let mut header = inspector_vbox();
        let name = text_row(&mut header, "名称");
        let enabled = add_checkbox_row(&mut header, "启用");
        let [duplicate, delete] = add_action_row(&mut header, ["复制", "删除"]);
        let common = push_vis(root, Box::new(header), false);
        let mut order_row = inspector_vbox();
        let [up, down] = add_action_row(&mut order_row, ["上移系统", "下移系统"]);
        let order = push_vis(root, Box::new(order_row), false);
        let fluid = FluidPanel::new(root, numbers);
        let mut b = Builder {
            controls: Vec::new(),
            groups: Vec::new(),
            numbers,
        };
        let mut particles = inspector_vbox();
        add_note_row(&mut particles, "在层级中选择发射器以编辑粒子参数。");
        b.group(root, Group::Particles, particles);
        let (preset, add_preset) = b.simulation(root);
        let emitter_progress = b.emitter(root);
        b.force(root);
        let collider_progress = b.collider(root);
        Self {
            common,
            bindings: force_bindings::BindingList::new(
                root,
                force_bindings::BindingKind::Force,
                b.numbers,
            ),
            collider_bindings: force_bindings::BindingList::new(
                root,
                force_bindings::BindingKind::Collider,
                b.numbers,
            ),
            fluid,
            order,
            up,
            down,
            name,
            emitter_progress,
            collider_progress,
            enabled,
            duplicate,
            delete,
            preset,
            add_preset,
            preset_index: 0,
            controls: b.controls,
            groups: b.groups,
        }
    }

    pub(super) fn owns(&self, source: WidgetId) -> bool {
        [
            self.name,
            self.emitter_progress,
            self.collider_progress,
            self.up,
            self.down,
            self.enabled,
            self.duplicate,
            self.delete,
            self.preset,
            self.add_preset,
        ]
        .contains(&source)
            || self.bindings.owns_select(source)
            || self.collider_bindings.owns_response(source)
            || self.collider_bindings.owns_select(source)
            || self.fluid.owns(source)
            || self.controls.iter().any(|&(_, id)| id == source)
    }

    pub(super) fn refresh(
        &self,
        scene: &mut eui::UiScene,
        inspector: &ParticleInspector,
    ) -> String {
        self.fluid.refresh(scene, inspector);
        self.bindings.refresh(scene, inspector);
        self.collider_bindings.refresh(scene, inspector);
        set_vis(
            scene,
            self.order,
            matches!(inspector.selected, ParticleSelection::System(_)),
        );
        if let ParticleSelection::System(i) = inspector.selected {
            set_btn_enabled(scene, self.up, inspector.is_writable() && i > 0);
            set_btn_enabled(
                scene,
                self.down,
                inspector.is_writable()
                    && inspector
                        .draft
                        .as_ref()
                        .is_some_and(|a| i + 1 < a.systems.len()),
            );
        }
        let target = inspector.draft.as_ref().and_then(|asset| {
            if let ParticleSelection::Collider(index) = inspector.selected {
                return Some((asset, None, Some(asset.colliders.get(index)?)));
            }
            if let ParticleSelection::Force(index) = inspector.selected {
                return Some((asset, None, Some(&asset.force_fields.get(index)?.object)));
            }
            let (i, object) = inspector.selected.fire_indices()?;
            let system = asset.systems.get(i)?;
            let item = object.and_then(|j| system.fire()?.objects.get(j));
            Some((asset, Some(system), item))
        });
        let Some((asset, system, item)) = target else {
            set_vis(scene, self.common, false);
            for &(group, id) in &self.groups {
                if group.root() {
                    set_vis(scene, id, false);
                }
            }
            return "特效属性".into();
        };
        let sim = system.and_then(|s| s.fire());
        let kind = item.map(|o| &o.kind);
        let (title, name, enabled, can_duplicate) = if let Some(o) = item {
            let title = match o.kind {
                FireObjectKind::Emitter(_) => "烟火发射器",
                FireObjectKind::Collider(_) => "碰撞体",
                FireObjectKind::Force(_) => "力场",
            };
            (
                title,
                &o.name,
                o.enabled,
                if let Some(sim) = sim {
                    sim.objects.len() < MAX_FIRE_OBJECTS
                } else if matches!(o.kind, FireObjectKind::Collider(_)) {
                    asset.colliders.len() < MAX_EFFECT_COLLIDERS
                } else {
                    asset.force_fields.len() < MAX_EFFECT_FORCES
                },
            )
        } else {
            let Some(system) = system else {
                return "特效属性".into();
            };
            let title = if sim.is_some() {
                "烟火模拟"
            } else if system.fluid().is_some() {
                "流体系统"
            } else {
                "粒子系统"
            };
            let can_duplicate = asset.systems.len() < MAX_EFFECT_SYSTEMS
                && (system.fluid().is_none() || asset.fluid_count() < MAX_FLUID_SYSTEMS)
                && (sim.is_none() || asset.fire_count() < MAX_FIRE_SYSTEMS)
                && system.particles().is_none_or(|p| {
                    p.emitters.len() + asset.emitter_count() <= MAX_EFFECT_EMITTERS
                });
            (title, &system.name, system.enabled, can_duplicate)
        };
        let writable = inspector.is_writable();
        set_vis(scene, self.common, true);
        let mut sync_text = |id, value: &str| {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap();
                let editing = inspector.editing.is_some_and(|(active, ..)| active == id);
                if !editing && input.text() != value {
                    input.set_text_silent(value);
                }
                input.set_enabled(writable);
            });
        };
        sync_text(self.name, name);
        if let Some(motion) = item.and_then(|o| o.motion.as_ref()) {
            let id = if system.is_some() {
                self.emitter_progress
            } else {
                self.collider_progress
            };
            let text = motion
                .progress
                .iter()
                .map(f32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            sync_text(id, &text);
        }
        checkbox(scene, self.enabled, enabled, writable);
        set_btn_enabled(scene, self.duplicate, writable && can_duplicate);
        set_btn_enabled(scene, self.delete, writable);
        for &(group, id) in &self.groups {
            set_vis(
                scene,
                id,
                system.is_none_or(|s| s.fluid().is_none()) && group.visible(sim, item),
            );
        }
        if system.is_none()
            && let Some(kind) = kind
        {
            let generation = inspector.option_generation;
            for &(control, id) in &self.controls {
                if control == Control::ColliderPath
                    && let Some(object) =
                        item.filter(|o| matches!(o.kind, FireObjectKind::Collider(_)))
                {
                    fire_motion::refresh(
                        scene,
                        id,
                        asset,
                        object,
                        generation,
                        writable
                            && (object.motion.is_some()
                                || !fire_motion::has_particle_binding(
                                    &asset.collider_bindings,
                                    object,
                                )),
                    );
                    continue;
                }
                let Some((labels, index)) = control.independent_value(kind) else {
                    continue;
                };
                let options = labels
                    .iter()
                    .enumerate()
                    .map(|(i, label)| eui::SelectOption::new(format!("{generation}:{i}"), *label))
                    .collect();
                set_select(
                    scene,
                    id,
                    options,
                    Some(&format!("{generation}:{index}")),
                    writable,
                );
            }
        }
        if let Some(s) = sim {
            let generation = inspector.option_generation;
            if kind.is_none() {
                let options = FirePreset::ALL
                    .iter()
                    .enumerate()
                    .map(|(i, p)| eui::SelectOption::new(format!("{generation}:{i}"), p.name()))
                    .collect();
                set_select(
                    scene,
                    self.preset,
                    options,
                    Some(&format!("{generation}:{}", self.preset_index)),
                    writable && can_duplicate,
                );
                set_btn_enabled(scene, self.add_preset, writable && can_duplicate);
            }
            for &(control, id) in &self.controls {
                if control == Control::Anchor {
                    let options = asset
                        .anchors
                        .iter()
                        .enumerate()
                        .map(|(i, a)| {
                            eui::SelectOption::new(
                                format!("{generation}:{i}"),
                                a.display_name.as_deref().unwrap_or(a.id.as_str()),
                            )
                        })
                        .collect();
                    let selected = asset
                        .anchors
                        .iter()
                        .position(|a| a.id == s.anchor)
                        .map(|i| format!("{generation}:{i}"));
                    set_select(scene, id, options, selected.as_deref(), writable);
                } else if control == Control::EmitterPath {
                    if let Some(object) =
                        item.filter(|o| matches!(o.kind, FireObjectKind::Emitter(_)))
                    {
                        fire_motion::refresh(scene, id, asset, object, generation, writable);
                    }
                } else if control == Control::InitialTrail {
                    let checked = item
                        .and_then(|o| o.motion.as_ref())
                        .is_some_and(|m| m.initial_trail.is_some());
                    checkbox(scene, id, checked, writable);
                } else if control == Control::Target {
                    if let Some(FireObjectKind::Force(f)) = kind
                        && let Some(ids) = &f.targets
                    {
                        let opts = s
                            .objects
                            .iter()
                            .enumerate()
                            .filter_map(|(index, obj)| {
                                let FireObjectKind::Emitter(e) = &obj.kind else {
                                    return None;
                                };
                                if e.burst_mode {
                                    return None;
                                }
                                let op = if ids.contains(&obj.id) {
                                    "移除"
                                } else {
                                    "添加"
                                };
                                Some(eui::SelectOption::new(
                                    format!("{generation}:{index}"),
                                    format!("{op} · {}", obj.name),
                                ))
                            })
                            .collect::<Vec<_>>();
                        let placeholder = if opts.is_empty() {
                            "无持续发射器".into()
                        } else {
                            format!("已关联 {} 个 · 编辑", ids.len())
                        };
                        let enabled = writable && !opts.is_empty();
                        set_select(scene, id, opts, None, enabled);
                        scene.with_widget_mut_preserving_structure(id, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Select>()
                                .unwrap()
                                .set_placeholder_override(Some(placeholder));
                        });
                    }
                } else if let Some((labels, index)) = control.value(s, kind) {
                    if labels.is_empty() {
                        checkbox(scene, id, index == 1, writable);
                    } else {
                        let options = labels
                            .iter()
                            .enumerate()
                            .map(|(i, label)| {
                                eui::SelectOption::new(format!("{generation}:{i}"), *label)
                            })
                            .collect();
                        set_select(
                            scene,
                            id,
                            options,
                            Some(&format!("{generation}:{index}")),
                            writable,
                        );
                    }
                }
            }
        }
        format!("{title} · {name}")
    }
}

pub(super) fn checkbox(scene: &mut eui::UiScene, id: WidgetId, checked: bool, enabled: bool) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        let cb = w.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
        cb.set_checked(checked);
        cb.set_enabled(enabled);
    });
}

impl Group {
    fn root(self) -> bool {
        matches!(
            self,
            Self::Particles | Self::Simulation | Self::Emitter | Self::Force | Self::Collider
        )
    }

    fn visible(self, sim: Option<&FireSimulationDefinition>, item: Option<&FireObject>) -> bool {
        use FireObjectKind::*;
        let kind = item.map(|o| &o.kind);
        match (self, kind) {
            (Self::Particles, None) => sim.is_none(),
            (Self::Simulation, None) => sim.is_some(),
            (Self::ColorRamp, None) => sim.is_some_and(|s| s.color_ramp.is_some()),
            (Self::Fuel, None) => sim.is_some_and(|s| s.fuel.enabled),
            (Self::Emitter, Some(Emitter(_)))
            | (Self::Force, Some(Force(_)))
            | (Self::Collider, Some(Collider(_))) => true,
            (Self::PathMotion, Some(Emitter(_))) => item.is_some_and(|o| o.motion.is_some()),
            (Self::InitialTrail, Some(Emitter(_))) => {
                item.is_some_and(|o| o.motion.as_ref().is_some_and(|m| m.initial_trail.is_some()))
            }
            (Self::StaticEmitter, Some(Emitter(e))) => {
                !e.burst_mode && item.is_some_and(|o| o.motion.is_none())
            }
            (Self::EmissionWindow, Some(Emitter(e))) => e.emission_window.is_some(),
            (Self::Continuous, Some(Emitter(e))) => !e.burst_mode,
            (Self::Burst, Some(Emitter(e))) => e.burst_mode,
            (Self::BoxSize, Some(Emitter(e))) => e.shape == FireShape::Box,
            (Self::SphereRadius, Some(Emitter(e))) => e.shape != FireShape::Box,
            (Self::PrivateScope, Some(Force(_))) => sim.is_some(),
            (Self::Scoped, Some(Force(f))) => f.targets.is_some(),
            (Self::Wind, Some(Force(f))) => matches!(f.field, FireForceField::Wind { .. }),
            (Self::Turbulence, Some(Force(f))) => {
                matches!(f.field, FireForceField::Turbulence { .. })
            }
            (Self::Centered, Some(Force(f))) => matches!(
                f.field,
                FireForceField::Vortex { .. } | FireForceField::Radial { .. }
            ),
            (Self::Vortex, Some(Force(f))) => matches!(f.field, FireForceField::Vortex { .. }),
            (Self::ColliderPath, Some(Collider(_))) => sim.is_none(),
            (Self::ColliderMotion, Some(Collider(_))) => {
                sim.is_none() && item.is_some_and(|o| o.motion.is_some())
            }
            (Self::ColliderBox, Some(Collider(c))) => {
                matches!(c.shape, FireColliderShape::Box { .. })
            }
            (Self::ColliderEllipsoid, Some(Collider(c))) => {
                matches!(c.shape, FireColliderShape::Ellipsoid { .. })
            }
            (Self::ColliderSphere, Some(Collider(c))) => {
                matches!(c.shape, FireColliderShape::Sphere { .. })
            }
            _ => false,
        }
    }
}

const GRIDS: [FireGridDivisor; 3] = [
    FireGridDivisor::Full,
    FireGridDivisor::Half,
    FireGridDivisor::Quarter,
];
const BRICKS: [FireBrickSize; 3] = [
    FireBrickSize::Eight,
    FireBrickSize::Sixteen,
    FireBrickSize::ThirtyTwo,
];
const FILTERS: [FireReconstructionFilter; 3] = [
    FireReconstructionFilter::Trilinear,
    FireReconstructionFilter::Quadratic,
    FireReconstructionFilter::Cubic,
];
const SHAPES: [FireShape; 4] = [
    FireShape::Sphere,
    FireShape::Box,
    FireShape::Disk,
    FireShape::Torus,
];

impl Control {
    /// 复选框不带选项；下拉框投影的顺序与写入使用相同的枚举表。
    fn value(
        self,
        s: &FireSimulationDefinition,
        kind: Option<&FireObjectKind>,
    ) -> Option<(&'static [&'static str], usize)> {
        use FireObjectKind::*;
        const RATIOS: &[&str] = &["全分辨率", "1/2", "1/4"];
        Some(match (self, kind) {
            (Self::Ground, None) => (&[], usize::from(s.grid.ground)),
            (Self::Correction, None) => (&[], usize::from(s.grid.scalar_correction)),
            (Self::ColorRamp, None) => (&[], usize::from(s.color_ramp.is_some())),
            (Self::Fuel, None) => (&[], usize::from(s.fuel.enabled)),
            (Self::Light, None) => (&[], usize::from(s.lighting.illuminate_scene)),
            (Self::Half, None) => (&[], usize::from(s.rendering.half_resolution)),
            (Self::TimedEmission, Some(Emitter(e))) => {
                (&[], usize::from(e.emission_window.is_some()))
            }
            (Self::Velocity, Some(Emitter(e))) => (&[], usize::from(e.velocity.is_some())),
            (Self::Brick, None) => (
                &["8", "16", "32"],
                BRICKS.iter().position(|&v| v == s.grid.brick_size)?,
            ),
            (Self::VelocityGrid, None) => (
                RATIOS,
                GRIDS.iter().position(|&v| v == s.grid.velocity_divisor)?,
            ),
            (Self::SmokeGrid, None) => (
                RATIOS,
                GRIDS.iter().position(|&v| v == s.grid.smoke_divisor)?,
            ),
            (Self::LightGrid, None) => (
                RATIOS,
                GRIDS
                    .iter()
                    .position(|&v| v == s.rendering.lighting_divisor)?,
            ),
            (Self::Filter, None) => (
                &["三线性", "二次", "三次"],
                FILTERS.iter().position(|&v| v == s.rendering.filter)?,
            ),
            (Self::Mode, Some(Emitter(e))) => (&["持续", "爆发"], usize::from(e.burst_mode)),
            (Self::EmitterShape, Some(Emitter(e))) => (
                &["球体", "盒体", "圆盘", "圆环"],
                SHAPES.iter().position(|&v| v == e.shape)?,
            ),
            (Self::ColliderShape | Self::ForceKind, Some(value)) => {
                return self.independent_value(value);
            }
            (Self::Scope, Some(Force(f))) => {
                (&["全场", "指定发射区"], usize::from(f.targets.is_some()))
            }
            _ => return None,
        })
    }
}

impl Control {
    fn independent_value(self, kind: &FireObjectKind) -> Option<(&'static [&'static str], usize)> {
        match (self, kind) {
            (Self::ColliderShape, FireObjectKind::Collider(c)) => Some((
                &["盒体", "球体", "椭球体"],
                ops::ColliderPrimitive::ALL
                    .iter()
                    .position(|p| *p == ops::ColliderPrimitive::from_shape(c.shape))?,
            )),
            (Self::ForceKind, FireObjectKind::Force(f)) => {
                Some((&FORCE_KINDS, force_index(f.field)))
            }
            _ => None,
        }
    }

    fn edit_independent(self, kind: &mut FireObjectKind, next: usize) -> Result<bool, String> {
        let Some((labels, current)) = self.independent_value(kind) else {
            return Ok(false);
        };
        if next == current || next >= labels.len() {
            return Ok(false);
        }
        match kind {
            FireObjectKind::Collider(c) => {
                use FireColliderShape::*;
                // 只换算局部尺寸。盒体与椭球保留三轴比例，球体取最大半径。
                let radii = match c.shape {
                    Sphere { radius } => [radius; 3],
                    Box { size } => size.map(|v| (v * 0.5).max(0.01)),
                    Ellipsoid { radii } => radii,
                };
                let mut candidate = *c;
                candidate.shape = match ops::ColliderPrimitive::ALL[next] {
                    ops::ColliderPrimitive::Box => Box {
                        size: radii.map(|v| v * 2.),
                    },
                    ops::ColliderPrimitive::Sphere => Sphere {
                        radius: radii.into_iter().fold(0., f32::max),
                    },
                    ops::ColliderPrimitive::Ellipsoid => Ellipsoid { radii },
                };
                candidate.validate().map_err(|e| e.to_string())?;
                *c = candidate;
            }
            FireObjectKind::Force(f) => {
                let Some(field) = force_preset(next) else {
                    return Ok(false);
                };
                f.field = field;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn edit(
        self,
        sim: &mut FireSimulationDefinition,
        object: Option<usize>,
        next: usize,
        duration_ticks: u32,
    ) -> Result<bool, String> {
        use FireObjectKind::*;
        if self == Self::Target {
            let Some(target) = sim.objects.get(next) else {
                return Ok(false);
            };
            if !matches!(&target.kind, Emitter(e) if !e.burst_mode) {
                return Ok(false);
            }
            let id = target.id.clone();
            let Some(Force(force)) = object
                .and_then(|o| sim.objects.get_mut(o))
                .map(|o| &mut o.kind)
            else {
                return Ok(false);
            };
            let Some(ids) = &mut force.targets else {
                return Ok(false);
            };
            if let Some(i) = ids.iter().position(|t| t == &id) {
                ids.remove(i);
            } else {
                ids.push(id);
            }
            return Ok(true);
        }
        let kind = object.and_then(|i| sim.objects.get(i)).map(|o| &o.kind);
        if self == Self::InitialTrail {
            let Some(item) = object.and_then(|i| sim.objects.get_mut(i)) else {
                return Ok(false);
            };
            let (FireObjectKind::Emitter(e), Some(motion)) = (&item.kind, &mut item.motion) else {
                return Ok(false);
            };
            if e.burst_mode {
                return Ok(false);
            }
            let enabled = next == 1;
            if motion.initial_trail.is_some() == enabled {
                return Ok(false);
            }
            motion.initial_trail = enabled.then(cell_3d::effects::FireInitialTrail::default);
            return Ok(true);
        }
        let Some((labels, current)) = self.value(sim, kind) else {
            return Ok(false);
        };
        if next == current || next >= labels.len().max(2) {
            return Ok(false);
        }
        let flag = next == 1;
        if let Some(i) = object {
            let Some(item) = sim.objects.get_mut(i) else {
                return Ok(false);
            };
            match (self, &mut item.kind) {
                (Self::TimedEmission, Emitter(e)) if !e.burst_mode && item.motion.is_none() => {
                    e.emission_window = flag.then_some([0, duration_ticks]);
                }
                (Self::Velocity, Emitter(e)) => e.velocity = flag.then(Default::default),
                (Self::EmitterShape, Emitter(e)) => {
                    e.shape = SHAPES[next];
                    if !matches!(e.shape, FireShape::Sphere | FireShape::Disk) {
                        item.motion = None;
                    }
                }
                (Self::Scope, Force(f)) => f.targets = flag.then(Vec::new),
                (Self::ColliderShape | Self::ForceKind, kind) => {
                    return self.edit_independent(kind, next);
                }
                _ => return Ok(false),
            }
        } else {
            match self {
                Self::Ground => sim.grid.ground = flag,
                Self::Correction => sim.grid.scalar_correction = flag,
                Self::Fuel => sim.fuel.enabled = flag,
                Self::ColorRamp => {
                    sim.color_ramp = flag.then_some(cell_3d::effects::FireColorRamp {
                        window: [0, duration_ticks],
                        color: sim.flame.color,
                        brightness: sim.flame.brightness.min(10.),
                    })
                }
                Self::Light => sim.lighting.illuminate_scene = flag,
                Self::Half => sim.rendering.half_resolution = flag,
                Self::Brick => {
                    if BRICKS[next] == FireBrickSize::ThirtyTwo && sim.grid.max_voxels < 32_768 {
                        return Err("使用 32 边长的砖块需要至少 32768 个体素".into());
                    }
                    sim.grid.brick_size = BRICKS[next];
                }
                Self::VelocityGrid => sim.grid.velocity_divisor = GRIDS[next],
                Self::SmokeGrid => sim.grid.smoke_divisor = GRIDS[next],
                Self::LightGrid => sim.rendering.lighting_divisor = GRIDS[next],
                Self::Filter => sim.rendering.filter = FILTERS[next],
                _ => return Ok(false),
            }
        }
        Ok(true)
    }
}

impl ParticleInspector {
    /// 结构编辑保留原作者基线，确认时与其它字段一起提交。
    pub(super) fn change_structure(
        &mut self,
        ui: &mut DeclarativeUi,
        change: impl FnOnce(&mut EffectAsset, &ParticleSelection) -> Result<ParticleSelection, String>,
    ) -> bool {
        if !self.is_writable() {
            return false;
        }
        self.cancel_active_numeric_edit();
        self.retire_inputs(ui);
        let Some(asset) = self.draft.as_mut() else {
            return false;
        };
        let changed = match change(asset, &self.selected) {
            Ok(selection) => {
                self.path_edit = false;
                self.selected = selection;
                self.mark_dirty();
                true
            }
            Err(message) => {
                self.message = Some(message);
                false
            }
        };
        self.refresh(ui);
        changed
    }

    pub fn add_system(&mut self, ui: &mut DeclarativeUi, template: ops::SystemTemplate) -> bool {
        self.change_structure(ui, |asset, _| {
            ops::add_system(asset, template).map(ParticleSelection::System)
        })
    }

    pub fn create_collider(
        &mut self,
        ui: &mut DeclarativeUi,
        kind: ops::ColliderPrimitive,
    ) -> bool {
        self.change_structure(ui, |asset, _| {
            ops::add_collider(asset, kind).map(ParticleSelection::Collider)
        })
    }

    pub fn create_force(&mut self, ui: &mut DeclarativeUi, index: usize) -> bool {
        self.change_structure(ui, |asset, _| {
            let field = force_preset(index).ok_or("未知力场类型")?;
            if asset.force_fields.len() >= MAX_EFFECT_FORCES {
                return Err("力场数量已达上限".into());
            }
            let label = FORCE_KINDS[index];
            let name = (1..=MAX_EFFECT_FORCES)
                .map(|n| format!("{label}力场 {n}"))
                .find(|name| {
                    !asset
                        .force_fields
                        .iter()
                        .any(|force| force.object.name == *name)
                })
                .ok_or("力场数量已达上限")?;
            let object = FireObject::new(
                ops::new_local_id("force"),
                name,
                FireObjectKind::Force(FireForce {
                    field,
                    targets: None,
                }),
            );
            asset.force_fields.push(EffectForce {
                object,
                emitters: Vec::new(),
            });
            Ok(ParticleSelection::Force(asset.force_fields.len() - 1))
        })
    }

    pub fn add_fire_object(&mut self, ui: &mut DeclarativeUi, kind: FireObjectType) -> bool {
        if kind == FireObjectType::Force {
            return self.create_force(ui, 0);
        }
        self.change_structure(ui, |asset, selected| {
            let i = selected
                .fire_indices()
                .map(|(i, _)| i)
                .filter(|&i| asset.systems.get(i).is_some_and(|s| s.fire().is_some()))
                .ok_or("请先选择烟火模拟")?;
            let sim = fire_mut(asset, i)?;
            let (label, kind) = match kind {
                FireObjectType::Emitter => ("发射器", FireObjectKind::Emitter(Default::default())),
                FireObjectType::Force => unreachable!(),
                FireObjectType::Collider => {
                    ("碰撞体", FireObjectKind::Collider(Default::default()))
                }
            };
            let name = (1..=MAX_FIRE_OBJECTS + 1)
                .map(|n| format!("{label} {n}"))
                .find(|name| !sim.objects.iter().any(|o| &o.name == name))
                .ok_or("烟火对象已达上限")?;
            let object = FireObject::new(ops::new_local_id("fire"), name, kind);
            let next = fire_object_ops::add(sim, object)?;
            Ok(ParticleSelection::FireObject(i, next))
        })
    }

    pub(super) fn system_action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) {
        if self.systems.collider_bindings.owns_response(action.source) {
            self.change_collision_response(ui, action);
            return;
        }
        if self.systems.bindings.owns_select(action.source) {
            self.update_bindings(ui, force_bindings::BindingKind::Force, action);
            return;
        }
        if self.systems.collider_bindings.owns_select(action.source) {
            self.update_bindings(ui, force_bindings::BindingKind::Collider, action);
            return;
        }
        if self.systems.fluid.owns(action.source) {
            self.fluid_action(ui, action);
            return;
        }
        if action.kind == UiActionKind::Activated
            && [self.systems.up, self.systems.down].contains(&action.source)
            && let ParticleSelection::System(i) = self.selected
        {
            let next = if action.source == self.systems.up {
                i.saturating_sub(1)
            } else {
                i + 1
            };
            self.change_structure(ui, |asset, _| {
                ops::move_system(asset, i, next)?;
                Ok(ParticleSelection::System(next))
            });
            return;
        }
        let source = action.source;
        let target = self.selected.fire_indices();
        let independent = if let ParticleSelection::Force(index) = self.selected {
            Some(index)
        } else {
            None
        };
        let collider = if let ParticleSelection::Collider(index) = self.selected {
            Some(index)
        } else {
            None
        };
        if target.is_none() && independent.is_none() && collider.is_none() {
            return;
        }
        if let Some((i, None)) = target
            && self
                .draft
                .as_ref()
                .and_then(|d| d.systems.get(i))
                .is_some_and(|s| s.fire().is_some())
        {
            if source == self.systems.preset
                && let Some(index) = selection_index(action, self.option_generation)
                && index < FirePreset::ALL.len()
            {
                self.systems.preset_index = index;
                self.refresh(ui);
                return;
            }
            if source == self.systems.add_preset && action.kind == UiActionKind::Activated {
                let preset = FirePreset::ALL[self.systems.preset_index];
                self.change_structure(ui, |asset, _| {
                    fire_object_ops::add_preset(asset, preset).map(ParticleSelection::System)
                });
                return;
            }
        }
        if action.kind == UiActionKind::Activated && source == self.systems.delete {
            self.delete_selection(ui);
            return;
        }
        if action.kind == UiActionKind::Activated && source == self.systems.duplicate {
            self.change_structure(ui, |asset, _| {
                if let Some(index) = collider {
                    return ops::duplicate_collider(asset, index).map(ParticleSelection::Collider);
                }
                if let Some(index) = independent {
                    let mut next = asset.force_fields.get(index).ok_or("力场已失效")?.clone();
                    if asset.force_fields.len() >= MAX_EFFECT_FORCES {
                        return Err("力场数量已达上限".into());
                    }
                    next.object.id = ops::new_local_id("force");
                    next.object.name = (1..=MAX_EFFECT_FORCES)
                        .map(|n| format!("力场副本 {n}"))
                        .find(|name| {
                            !asset
                                .force_fields
                                .iter()
                                .any(|force| force.object.name == *name)
                        })
                        .ok_or("力场数量已达上限")?;
                    asset.force_fields.push(next);
                    return Ok(ParticleSelection::Force(asset.force_fields.len() - 1));
                }
                let (i, object) = target.ok_or("系统已失效")?;
                if let Some(j) = object {
                    let next = fire_object_ops::duplicate_in_effect(
                        asset,
                        i,
                        j,
                        ops::new_local_id("fire"),
                    )?;
                    Ok(ParticleSelection::FireObject(i, next))
                } else {
                    ops::duplicate_system(asset, i).map(ParticleSelection::System)
                }
            });
            return;
        }

        let progress =
            source == self.systems.emitter_progress || source == self.systems.collider_progress;
        let text_edit_key = if source == self.systems.name || progress {
            let Some(base) = &self.baseline else { return };
            let key = (source, base.version, base.lease);
            match action.kind {
                UiActionKind::ValueChanged => {
                    self.editing = Some(key);
                    return;
                }
                UiActionKind::Submitted if self.editing == Some(key) => {
                    self.editing = None;
                    Some(key)
                }
                UiActionKind::EditCancelled => {
                    self.editing = None;
                    self.refresh(ui);
                    return;
                }
                _ => return,
            }
        } else {
            None
        };
        let Some(asset) = self.draft.as_mut() else {
            return;
        };
        if progress {
            let UiActionValue::Text(text) = &action.value else {
                return;
            };
            let item = match self.selected {
                ParticleSelection::Collider(i) if source == self.systems.collider_progress => {
                    asset.colliders.get_mut(i)
                }
                ParticleSelection::FireObject(i, j) if source == self.systems.emitter_progress => {
                    asset
                        .systems
                        .get_mut(i)
                        .and_then(|s| s.fire_mut()?.objects.get_mut(j))
                        .filter(|o| matches!(o.kind, FireObjectKind::Emitter(_)))
                }
                _ => None,
            };
            let Some(motion) = item.and_then(|o| o.motion.as_mut()) else {
                return;
            };
            match fire_motion::parse_progress(text, source == self.systems.emitter_progress) {
                Ok(values) if motion.progress != values => {
                    motion.progress = values;
                    self.mark_dirty();
                }
                Ok(_) => self.message = None,
                Err(msg) => {
                    self.editing = text_edit_key;
                    self.message = Some(msg.into());
                }
            }
        } else if source == self.systems.name || source == self.systems.enabled {
            let (name, enabled) = if let Some(index) = collider {
                let Some(item) = asset.colliders.get_mut(index) else {
                    return;
                };
                (&mut item.name, &mut item.enabled)
            } else if let Some(index) = independent {
                let Some(field) = asset.force_fields.get_mut(index) else {
                    return;
                };
                (&mut field.object.name, &mut field.object.enabled)
            } else {
                let Some((i, object)) = target else { return };
                let Some(system) = asset.systems.get_mut(i) else {
                    return;
                };
                if let Some(j) = object {
                    let Some(o) = system.fire_mut().and_then(|s| s.objects.get_mut(j)) else {
                        return;
                    };
                    (&mut o.name, &mut o.enabled)
                } else {
                    (&mut system.name, &mut system.enabled)
                }
            };
            match (&action.kind, &action.value) {
                (UiActionKind::Submitted, UiActionValue::Text(text))
                    if source == self.systems.name =>
                {
                    let text = text.trim();
                    if text.is_empty() || text.len() > 128 || text.chars().any(char::is_control) {
                        self.message = Some("名称不能为空、含控制字符或超过 128 字节".into());
                    } else if name != text {
                        let prev = std::mem::replace(name, text.to_owned());
                        if let Err(err) = asset.validate() {
                            if let Some(target_name) = match (collider, independent, target) {
                                (Some(index), _, _) => {
                                    asset.colliders.get_mut(index).map(|c| &mut c.name)
                                }
                                (_, Some(index), _) => asset
                                    .force_fields
                                    .get_mut(index)
                                    .map(|f| &mut f.object.name),
                                (_, _, Some((i, Some(j)))) => asset
                                    .systems
                                    .get_mut(i)
                                    .and_then(|s| s.fire_mut()?.objects.get_mut(j))
                                    .map(|o| &mut o.name),
                                (_, _, Some((i, None))) => {
                                    asset.systems.get_mut(i).map(|s| &mut s.name)
                                }
                                _ => None,
                            } {
                                *target_name = prev;
                            }
                            self.message = Some(err.to_string());
                        } else {
                            self.mark_dirty();
                        }
                    }
                }
                (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                    if source == self.systems.enabled && enabled != value =>
                {
                    *enabled = *value;
                    self.mark_dirty();
                }
                _ => return,
            }
        } else if let Some(&(control, _)) =
            self.systems.controls.iter().find(|(_, id)| *id == source)
        {
            let next = match (&action.kind, &action.value) {
                (UiActionKind::ValueChanged, UiActionValue::Bool(value)) => usize::from(*value),
                (UiActionKind::SelectionChanged, _) => {
                    let Some(index) = selection_index(action, self.option_generation) else {
                        return;
                    };
                    index
                }
                _ => return,
            };
            let change = if let Some(index) = collider {
                if control == Control::ColliderPath {
                    if self.editing.is_some() || action.kind != UiActionKind::SelectionChanged {
                        return;
                    }
                    fire_motion::bind_collider(asset, index, next)
                } else {
                    let Some(item) = asset.colliders.get_mut(index) else {
                        return;
                    };
                    control.edit_independent(&mut item.kind, next)
                }
            } else if let Some(index) = independent {
                let Some(force) = asset.force_fields.get_mut(index) else {
                    return;
                };
                control.edit_independent(&mut force.object.kind, next)
            } else {
                let Some((i, object)) = target else { return };
                if control == Control::EmitterPath {
                    let Some(j) = object else { return };
                    if self.editing.is_some() || action.kind != UiActionKind::SelectionChanged {
                        return;
                    }
                    Ok(fire_motion::bind(asset, i, j, next))
                } else if control == Control::Mode {
                    let Some(j) = object else { return };
                    if next > 1 {
                        return;
                    }
                    let Some(FireObjectKind::Emitter(emitter)) = asset
                        .systems
                        .get(i)
                        .and_then(|s| s.fire())
                        .and_then(|sim| sim.objects.get(j))
                        .map(|o| &o.kind)
                    else {
                        return;
                    };
                    if emitter.burst_mode == (next == 1) {
                        return;
                    }
                    fire_object_ops::set_burst_mode_in_effect(asset, i, j, next == 1).map(|_| true)
                } else {
                    let Some(sim) = asset.systems.get_mut(i).and_then(|s| s.fire_mut()) else {
                        return;
                    };
                    if control == Control::Anchor {
                        let Some(anchor) = asset.anchors.get(next).filter(|_| object.is_none())
                        else {
                            return;
                        };
                        let changed = sim.anchor != anchor.id;
                        sim.anchor = anchor.id.clone();
                        Ok(changed)
                    } else {
                        control.edit(sim, object, next, asset.duration_ticks)
                    }
                }
            };
            match change {
                Ok(true) => self.mark_dirty(),
                Err(message) => self.message = Some(message),
                Ok(false) => {}
            }
        }
        self.refresh(ui);
    }
}

pub(super) fn selection_index(action: &UiAction, expected: u64) -> Option<usize> {
    let (
        UiActionKind::SelectionChanged,
        UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        },
    ) = (&action.kind, &action.value)
    else {
        return None;
    };
    let (generation, value) = key.split_once(':')?;
    if generation.parse::<u64>().ok()? != expected {
        return None;
    }
    value.parse().ok()
}
