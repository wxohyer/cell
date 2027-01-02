//! 烟火球源、圆盘或独立碰撞体沿曲线移动。绑定与数值编辑均只操作当前属性草稿。
use super::*;
use cell_3d::effects::{FireInitialTrail, FireObject, FireObjectKind, FirePathMotion, FireShape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FirePathField {
    Start,
    End,
    EndScale,
    TrailDuration,
    TrailSpread,
    TrailTurbulence,
    TrailRelax,
    ColliderStart,
    ColliderEnd,
}

pub(super) fn fields(numbers: &mut Vec<(FieldSpec, WidgetId)>) -> eui::VBox {
    use FirePathField::*;
    let mut body = inspector_vbox();
    add_pair_row(
        &mut body,
        numbers,
        "移动时间",
        ("起", fspec(NumField::FirePath(Start), 0., 7199., 1., true)),
        ("止", fspec(NumField::FirePath(End), 1., 7200., 1., true)),
    );
    add_num_row(
        &mut body,
        numbers,
        "末端扩散",
        fspec(NumField::FirePath(EndScale), 0.1, 2., 0.01, false),
        Some("×"),
    );
    add_note_row(&mut body, "每秒 120 tick，起始半径取下方的「半径」。");
    add_note_row(&mut body, "终点半径 = 半径 × 末端扩散，范围 0.01 到 16。");
    body
}

pub(super) fn trail_fields(numbers: &mut Vec<(FieldSpec, WidgetId)>) -> eui::VBox {
    use FirePathField::*;
    let mut body = inspector_vbox();
    add_num_row(
        &mut body,
        numbers,
        "拖尾时长",
        fspec(NumField::FirePath(TrailDuration), 0.05, 10., 0.05, false),
        Some("s"),
    );
    add_num_row(
        &mut body,
        numbers,
        "拖尾扩散",
        fspec(NumField::FirePath(TrailSpread), 0., 5., 0.05, false),
        Some("m/s"),
    );
    add_num_row(
        &mut body,
        numbers,
        "卷曲扰动",
        fspec(NumField::FirePath(TrailTurbulence), 0., 2., 0.05, false),
        None,
    );
    add_num_row(
        &mut body,
        numbers,
        "松弛步数",
        fspec(NumField::FirePath(TrailRelax), 0., 6., 1., true),
        Some("步"),
    );
    add_note_row(&mut body, "首帧直接注入历史轨迹并短松弛，无需逐帧等待。");
    body
}

pub(super) fn refresh(
    scene: &mut eui::UiScene,
    id: WidgetId,
    asset: &EffectAsset,
    object: &FireObject,
    generation: u64,
    writable: bool,
) {
    let mut options = vec![eui::SelectOption::new(format!("{generation}:0"), "无")];
    options.extend(asset.paths.iter().enumerate().map(|(i, p)| {
        eui::SelectOption::new(
            format!("{generation}:{}", i + 1),
            p.display_name.as_deref().unwrap_or(p.id.as_str()),
        )
    }));
    let selected = match &object.motion {
        None => Some(0),
        Some(motion) => asset
            .paths
            .iter()
            .position(|p| p.id == motion.path)
            .map(|i| i + 1),
    }
    .map(|i| format!("{generation}:{i}"));
    set_select(scene, id, options, selected.as_deref(), writable);
}

pub(super) fn bind(asset: &mut EffectAsset, i: usize, j: usize, next: usize) -> bool {
    let Some(item) = asset
        .systems
        .get_mut(i)
        .and_then(|s| s.fire_mut()?.objects.get_mut(j))
    else {
        return false;
    };
    let FireObjectKind::Emitter(emitter) = &mut item.kind else {
        return false;
    };
    if next == 0 {
        return item.motion.take().is_some();
    }
    let Some(path) = asset.paths.get(next - 1) else {
        return false;
    };
    if let Some(motion) = &mut item.motion {
        if motion.path == path.id {
            return false;
        }
        motion.path = path.id.clone();
    } else {
        // 小球按终点半径下限提高系数，向上取整到控件步长，保留原半径。
        let min_scale = ((0.01 / emitter.radius) * 100.).ceil() / 100.;
        item.motion = Some(FirePathMotion {
            path: path.id.clone(),
            window: [0, asset.duration_ticks],
            progress: Vec::new(),
            end_scale: if emitter.shape == FireShape::Disk {
                1.
            } else {
                0.4_f32.max(min_scale)
            },
            initial_trail: None,
        });
    }
    emitter.burst_mode = false;
    emitter.emission_window = None;
    if emitter.shape != FireShape::Disk {
        emitter.shape = FireShape::Sphere;
    }
    true
}

pub(super) fn bind_collider(
    asset: &mut EffectAsset,
    index: usize,
    next: usize,
) -> Result<bool, String> {
    let Some(item) = asset.colliders.get_mut(index) else {
        return Ok(false);
    };
    if next == 0 {
        return Ok(item.motion.take().is_some());
    }
    let Some(path) = asset.paths.get(next - 1) else {
        return Ok(false);
    };
    if has_particle_binding(&asset.collider_bindings, item) {
        return Err("请先解除普通粒子发射器的碰撞绑定。".into());
    }
    if let Some(motion) = &mut item.motion {
        if motion.path == path.id {
            return Ok(false);
        }
        motion.path = path.id.clone();
    } else {
        item.motion = Some(FirePathMotion {
            path: path.id.clone(),
            window: [0, asset.duration_ticks],
            progress: Vec::new(),
            end_scale: 1.,
            initial_trail: None,
        });
    }
    Ok(true)
}

pub(super) fn has_particle_binding(
    bindings: &[cell_3d::effects::ColliderBinding],
    item: &FireObject,
) -> bool {
    bindings.iter().any(|row| {
        row.collider == item.id
            && row
                .emitters
                .iter()
                .any(|e| matches!(e, cell_3d::effects::ForceEmitter::Particle(_)))
    })
}

impl FirePathField {
    fn collider(self) -> bool {
        matches!(self, Self::ColliderStart | Self::ColliderEnd)
    }
    pub(super) fn read(self, asset: &EffectAsset, selected: &ParticleSelection) -> Option<f64> {
        let motion = match *selected {
            ParticleSelection::FireObject(i, j) if !self.collider() => {
                asset.systems.get(i)?.fire()?.objects.get(j)?
            }
            ParticleSelection::Collider(i) if self.collider() => asset.colliders.get(i)?,
            _ => return None,
        }
        .motion
        .as_ref()?;
        Some(match self {
            Self::Start | Self::ColliderStart => motion.window[0].into(),
            Self::End | Self::ColliderEnd => motion.window[1].into(),
            Self::EndScale => motion.end_scale.into(),
            Self::TrailDuration => motion.initial_trail?.duration_seconds.into(),
            Self::TrailSpread => motion.initial_trail?.spread_rate.into(),
            Self::TrailTurbulence => motion.initial_trail?.turbulence.into(),
            Self::TrailRelax => motion.initial_trail?.relax_steps.into(),
        })
    }

    pub(super) fn write(
        self,
        asset: &mut EffectAsset,
        selected: &ParticleSelection,
        value: f64,
    ) -> Result<bool, String> {
        let item = match *selected {
            ParticleSelection::FireObject(i, j) if !self.collider() => asset
                .systems
                .get_mut(i)
                .and_then(|s| s.fire_mut()?.objects.get_mut(j)),
            ParticleSelection::Collider(i) if self.collider() => asset.colliders.get_mut(i),
            _ => None,
        };
        let Some(item) = item else {
            return Ok(false);
        };
        let emitter_radius = match &item.kind {
            FireObjectKind::Emitter(emitter) => Some(emitter.radius),
            _ => None,
        };
        let Some(motion) = item.motion.as_mut() else {
            return Ok(false);
        };
        match self {
            Self::Start | Self::End | Self::ColliderStart | Self::ColliderEnd => {
                let index = usize::from(matches!(self, Self::End | Self::ColliderEnd));
                let tick = value as u32;
                if tick > asset.duration_ticks
                    || (index == 0 && tick >= motion.window[1].min(asset.duration_ticks))
                    || (index == 1 && tick <= motion.window[0])
                {
                    return Err(format!(
                        "起点须早于终点，移动时间不能超出 {} tick。",
                        asset.duration_ticks
                    ));
                }
                if motion.window[index] == tick {
                    return Ok(false);
                }
                motion.window[index] = tick;
            }
            Self::EndScale => {
                let scale = value as f32;
                if let Some(radius) = emitter_radius {
                    let end_radius = radius * scale;
                    if !(0.01..=16.0).contains(&end_radius) {
                        return Err("末端半径（半径 × 末端扩散）须在 0.01 至 16 之间。".into());
                    }
                }
                if motion.end_scale == scale {
                    return Ok(false);
                }
                motion.end_scale = scale;
            }
            Self::TrailDuration | Self::TrailSpread | Self::TrailTurbulence | Self::TrailRelax => {
                let trail = motion
                    .initial_trail
                    .get_or_insert_with(FireInitialTrail::default);
                match self {
                    Self::TrailDuration => {
                        let next = (value as f32).clamp(0.05, 10.0);
                        if trail.duration_seconds == next {
                            return Ok(false);
                        }
                        trail.duration_seconds = next;
                    }
                    Self::TrailSpread => {
                        let next = (value as f32).clamp(0.0, 5.0);
                        if trail.spread_rate == next {
                            return Ok(false);
                        }
                        trail.spread_rate = next;
                    }
                    Self::TrailTurbulence => {
                        let next = (value as f32).clamp(0.0, 2.0);
                        if trail.turbulence == next {
                            return Ok(false);
                        }
                        trail.turbulence = next;
                    }
                    Self::TrailRelax => {
                        let next = (value.round() as u32).min(6);
                        if trail.relax_steps == next {
                            return Ok(false);
                        }
                        trail.relax_steps = next;
                    }
                    _ => unreachable!(),
                }
            }
        }
        Ok(true)
    }
}

pub(super) fn parse_progress(text: &str, emitter: bool) -> Result<Vec<f32>, &'static str> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut values = Vec::new();
    for token in text.split([',', '，']) {
        if values.len() == 1024 {
            return Err("进度采样最多 1024 项。");
        }
        let value = token
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|n| (0.0..=1.0).contains(n))
            .ok_or("请用逗号分隔 0 到 1 之间的数值。")?;
        values.push(value);
    }
    if values.len() < 2 || values[0] != 0. {
        return Err("进度采样须从 0 开始，至少两项。");
    }
    if emitter && (values.last() != Some(&1.) || values.windows(2).any(|w| w[0] > w[1])) {
        return Err("发射器进度不能倒退，末项须为 1。");
    }
    Ok(values)
}
