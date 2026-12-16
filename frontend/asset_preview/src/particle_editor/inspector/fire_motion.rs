//! 烟火球源或圆盘沿曲线移动，保留原发射参数。绑定与数值编辑均只操作当前属性草稿。
use super::*;
use cell_3d::effects::{FireObject, FireObjectKind, FirePathMotion, FireShape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FirePathField {
    Start,
    End,
    EndScale,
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
        });
    }
    emitter.burst_mode = false;
    if emitter.shape != FireShape::Disk {
        emitter.shape = FireShape::Sphere;
    }
    true
}

impl FirePathField {
    pub(super) fn read(self, asset: &EffectAsset, selected: &ParticleSelection) -> Option<f64> {
        let ParticleSelection::FireObject(i, j) = *selected else {
            return None;
        };
        let motion = asset
            .systems
            .get(i)?
            .fire()?
            .objects
            .get(j)?
            .motion
            .as_ref()?;
        Some(match self {
            Self::Start => motion.window[0].into(),
            Self::End => motion.window[1].into(),
            Self::EndScale => motion.end_scale.into(),
        })
    }

    pub(super) fn write(
        self,
        asset: &mut EffectAsset,
        selected: &ParticleSelection,
        value: f64,
    ) -> Result<bool, String> {
        let ParticleSelection::FireObject(i, j) = *selected else {
            return Ok(false);
        };
        let Some(motion) = asset
            .systems
            .get_mut(i)
            .and_then(|s| s.fire_mut()?.objects.get_mut(j)?.motion.as_mut())
        else {
            return Ok(false);
        };
        match self {
            Self::Start | Self::End => {
                let index = usize::from(self == Self::End);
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
                if motion.end_scale == value as f32 {
                    return Ok(false);
                }
                motion.end_scale = value as f32;
            }
        }
        Ok(true)
    }
}
