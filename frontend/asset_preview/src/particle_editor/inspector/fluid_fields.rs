//! 浅水系统与挡板的属性。临时输入、确认和撤销复用共享特效草稿。
use super::system_panel::{checkbox, section, selection_index};
use super::*;
use cell_3d::effects::{FluidDraw, FluidPreset, MAX_FLUID_TRACERS};

const GRIDS: [u32; 3] = [64, 128, 256];

pub(super) fn selection(selected: &ParticleSelection) -> Option<usize> {
    match *selected {
        ParticleSelection::System(i) | ParticleSelection::FluidBaffle(i) => Some(i),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FluidField {
    Depth,
    Inflow,
    Outflow,
    Force(usize),
    Damping,
    Center(usize),
    Size(usize),
    Interval,
    Prewarm,
    Color(usize),
    Absorption(usize),
    Roughness,
    Opacity,
    Refraction,
    TracerCount,
}

impl FluidField {
    pub(super) fn read(self, asset: &EffectAsset, selected: &ParticleSelection) -> Option<f64> {
        let f = asset.systems.get(selection(selected)?)?.fluid()?;
        if !matches!(self, Self::Center(_) | Self::Size(_))
            && matches!(selected, ParticleSelection::FluidBaffle(_))
        {
            return None;
        }
        Some(f64::from(match self {
            Self::Depth => f.initial_depth,
            Self::Inflow => f.inflow,
            Self::Outflow => f.outflow,
            Self::Force(i) => f.force[i],
            Self::Damping => f.damping,
            Self::Center(i) => f.baffle_center[i],
            Self::Size(i) => f.baffle_size[i],
            Self::Interval => f.pulse_interval_ticks as f32,
            Self::Prewarm => f.prewarm_steps as f32,
            Self::Color(i) => f.surface.color[i],
            Self::Absorption(i) => f.surface.absorption[i],
            Self::Roughness => f.surface.roughness,
            Self::Opacity => f.surface.opacity,
            Self::Refraction => f.surface.refraction,
            Self::TracerCount => f.tracer_count as f32,
        }))
    }

    pub(super) fn write(
        self,
        asset: &mut EffectAsset,
        selected: &ParticleSelection,
        value: f64,
    ) -> Result<bool, String> {
        let Some(f) = selection(selected).and_then(|i| asset.systems.get_mut(i)?.fluid_mut())
        else {
            return Ok(false);
        };
        let mut next = f.clone();
        let value = value as f32;
        match self {
            Self::Depth => next.initial_depth = value,
            Self::Inflow => next.inflow = value,
            Self::Outflow => next.outflow = value,
            Self::Force(i) => next.force[i] = value,
            Self::Damping => next.damping = value,
            Self::Center(i) => next.baffle_center[i] = value,
            Self::Size(i) => next.baffle_size[i] = value,
            Self::Interval => next.pulse_interval_ticks = value as u32,
            Self::Prewarm => next.prewarm_steps = value as u32,
            Self::Color(i) => next.surface.color[i] = value,
            Self::Absorption(i) => next.surface.absorption[i] = value,
            Self::Roughness => next.surface.roughness = value,
            Self::Opacity => next.surface.opacity = value,
            Self::Refraction => next.surface.refraction = value,
            Self::TracerCount => next.tracer_count = value as u32,
        }
        next.validate().map_err(|_| {
            match self {
                Self::Center(_) | Self::Size(_) => "挡板应完全位于水池内，中心加半宽不可超出 ±4 m",
                Self::Interval => "扰动间隔应为 12 到 7200 tick，设为 0 可关闭",
                _ => "数值超出流体模拟范围",
            }
            .to_owned()
        })?;
        if *f == next {
            return Ok(false);
        }
        *f = next;
        Ok(true)
    }
}

pub(super) struct FluidPanel {
    main: WidgetId,
    baffle: WidgetId,
    pub(super) preset: WidgetId,
    pub(super) grid: WidgetId,
    anchor: WidgetId,
    pub(super) enabled: WidgetId,
    pub(super) feedback: WidgetId,
}

impl FluidPanel {
    pub(super) fn new(root: &mut eui::VBox, numbers: &mut Vec<(FieldSpec, WidgetId)>) -> Self {
        use FluidField::*;
        let mut panel = inspector_collapse();
        let mut body = inspector_vbox();
        let preset = add_select_row(&mut body, "预设");
        add_note_row(&mut body, "切换预设会重置水流、挡板、扰动和示踪。");
        let anchor = add_select_row(&mut body, "锚点");
        let grid = add_select_row(&mut body, "分辨率");
        add_num_row(
            &mut body,
            numbers,
            "基础水深",
            fspec(NumField::Fluid(Depth), 0., 2., 0.01, false),
            Some("m"),
        );
        add_num_row(
            &mut body,
            numbers,
            "预热步数",
            fspec(NumField::Fluid(Prewarm), 0., 600., 1., true),
            Some("步"),
        );
        section(&mut panel, "tank", "浅水池 · 8 × 8 m", body, true);

        let mut body = inspector_vbox();
        for (label, field) in [("注水流量", Inflow), ("排水上限", Outflow)] {
            add_num_row(
                &mut body,
                numbers,
                label,
                fspec(NumField::Fluid(field), 0., 4., 0.05, false),
                Some("m³/s"),
            );
        }
        let [x, z] = [0, 1].map(|i| fspec(NumField::Fluid(Force(i)), -8., 8., 0.05, false));
        add_pair_row(&mut body, numbers, "加速度", ("X", x), ("Z", z));
        add_num_row(
            &mut body,
            numbers,
            "速度阻尼",
            fspec(NumField::Fluid(Damping), 0., 10., 0.01, false),
            None,
        );
        add_num_row(
            &mut body,
            numbers,
            "扰动间隔",
            fspec(NumField::Fluid(Interval), 0., 7200., 12., true),
            Some("tick"),
        );
        add_note_row(&mut body, "每秒 120 tick，设为 0 关闭周期扰动。");
        section(&mut panel, "flow", "水流与扰动", body, true);

        let mut body = inspector_vbox();
        for (label, channel, max) in [
            ("水色", Color as fn(usize) -> FluidField, 1.),
            ("吸收 (1/m)", Absorption, 10.),
        ] {
            let [r, g, b] =
                [0, 1, 2].map(|i| fspec(NumField::Fluid(channel(i)), 0., max, 0.01, false));
            add_rgb_row(&mut body, numbers, label, r, g, b);
        }
        add_note_row(&mut body, "各通道吸收越强，深水中该颜色越暗。");
        for (label, field) in [
            ("粗糙度", Roughness),
            ("不透明度", Opacity),
            ("折射强度", Refraction),
        ] {
            add_num_row(
                &mut body,
                numbers,
                label,
                fspec(NumField::Fluid(field), 0., 1., 0.01, false),
                None,
            );
        }
        section(&mut panel, "surface", "水面材质", body, false);

        let mut body = inspector_vbox();
        add_num_row(
            &mut body,
            numbers,
            "示踪数量",
            fspec(
                NumField::Fluid(TracerCount),
                0.,
                f64::from(MAX_FLUID_TRACERS),
                1.,
                true,
            ),
            Some("个"),
        );
        let feedback = add_checkbox_row(&mut body, "反馈到水流");
        add_note_row(&mut body, "数量设为 0 时关闭示踪及反馈。");
        section(&mut panel, "tracers", "示踪粒子", body, true);
        let main = push_vis(root, Box::new(panel), false);

        let mut panel = inspector_collapse();
        let mut body = inspector_vbox();
        let enabled = add_checkbox_row(&mut body, "启用挡板");
        let [x, z] = [0, 1].map(|i| fspec(NumField::Fluid(Center(i)), -4., 4., 0.05, false));
        add_pair_row(&mut body, numbers, "中心 (m)", ("X", x), ("Z", z));
        let [x, z] = [0, 1].map(|i| fspec(NumField::Fluid(Size(i)), 0.125, 7.75, 0.05, false));
        add_pair_row(&mut body, numbers, "尺寸 (m)", ("X", x), ("Z", z));
        add_note_row(&mut body, "在层级选中已启用的挡板可移动和缩放。");
        section(&mut panel, "baffle", "矩形挡板", body, true);
        let baffle = push_vis(root, Box::new(panel), false);
        Self {
            main,
            baffle,
            preset,
            grid,
            anchor,
            enabled,
            feedback,
        }
    }

    pub(super) fn owns(&self, id: WidgetId) -> bool {
        [
            self.preset,
            self.grid,
            self.anchor,
            self.enabled,
            self.feedback,
        ]
        .contains(&id)
    }

    pub(super) fn refresh(&self, scene: &mut eui::UiScene, inspector: &ParticleInspector) {
        let target = selection(&inspector.selected).and_then(|i| {
            let asset = inspector.draft.as_ref()?;
            Some((asset, asset.systems.get(i)?.fluid()?))
        });
        let main = matches!(inspector.selected, ParticleSelection::System(_)) && target.is_some();
        set_vis(scene, self.main, main);
        set_vis(scene, self.baffle, target.is_some());
        let Some((asset, f)) = target else { return };
        let writable = inspector.is_writable();
        checkbox(scene, self.enabled, f.baffle_enabled, writable);
        if !main {
            return;
        }
        checkbox(
            scene,
            self.feedback,
            f.feedback,
            writable && f.tracer_count > 0,
        );
        let generation = inspector.option_generation;
        let mut options = |id, labels: Vec<String>, selected: Option<usize>| {
            let opts = labels
                .into_iter()
                .enumerate()
                .map(|(i, label)| eui::SelectOption::new(format!("{generation}:{i}"), label))
                .collect();
            set_select(
                scene,
                id,
                opts,
                selected.map(|i| format!("{generation}:{i}")).as_deref(),
                writable,
            );
        };
        options(
            self.preset,
            FluidPreset::ALL.iter().map(|p| p.name().into()).collect(),
            FluidPreset::ALL.iter().position(|p| *p == f.preset),
        );
        options(
            self.grid,
            GRIDS.iter().map(|n| format!("{n} × {n}")).collect(),
            GRIDS.iter().position(|n| *n == f.resolution),
        );
        options(
            self.anchor,
            asset
                .anchors
                .iter()
                .map(|a| a.display_name.as_deref().unwrap_or(a.id.as_str()).into())
                .collect(),
            asset.anchors.iter().position(|a| a.id == f.anchor),
        );
    }
}

impl ParticleInspector {
    pub(super) fn fluid_action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) {
        let panel = &self.systems.fluid;
        let Some(asset) = self.draft.as_mut() else {
            return;
        };
        let Some(f) = selection(&self.selected).and_then(|i| asset.systems.get_mut(i)?.fluid_mut())
        else {
            return;
        };
        let mut next = f.clone();
        if action.source == panel.enabled || action.source == panel.feedback {
            let (UiActionKind::ValueChanged, UiActionValue::Bool(checked)) =
                (&action.kind, &action.value)
            else {
                return;
            };
            if action.source == panel.enabled {
                next.baffle_enabled = *checked;
            } else if matches!(self.selected, ParticleSelection::System(_)) && f.tracer_count > 0 {
                next.feedback = *checked;
            }
        } else if matches!(self.selected, ParticleSelection::System(_))
            && let Some(index) = selection_index(action, self.option_generation)
        {
            if action.source == panel.preset
                && let Some(&preset) = FluidPreset::ALL.get(index)
                && preset != f.preset
            {
                next = preset.build();
                next.anchor = f.anchor.clone();
                next.resolution = f.resolution;
                next.prewarm_steps = f.prewarm_steps;
                next.surface = f.surface;
            } else if action.source == panel.grid
                && let Some(&grid) = GRIDS.get(index)
            {
                next.resolution = grid;
            } else if action.source == panel.anchor
                && let Some(anchor) = asset.anchors.get(index)
            {
                if FluidDraw::validate_anchor(anchor.preview_transform.matrix()).is_err() {
                    self.message = Some("浅水锚点只允许平移、绕 Y 轴旋转和正等比缩放".into());
                    self.refresh(ui);
                    return;
                }
                next.anchor = anchor.id.clone();
            }
        }
        if *f != next {
            *f = next;
            self.mark_dirty();
            self.refresh(ui);
        }
    }
}
