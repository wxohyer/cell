//! 力场类型的菜单顺序、图标和创建参数由层级树与属性面板共享。
use cell_3d::effects::{FireForceField, FireObjectKind};

pub(super) const FORCE_ICONS: [&str; 4] = [
    "cell/resources/force-wind",
    "cell/resources/force-turbulence",
    "cell/resources/force-vortex",
    "cell/resources/force-radial",
];

pub(super) fn force_icon(kind: &FireObjectKind) -> Option<&'static str> {
    match kind {
        FireObjectKind::Force(force) => Some(FORCE_ICONS[force_index(force.field)]),
        _ => None,
    }
}

pub(super) const FORCE_KINDS: [&str; 4] = ["风", "湍流", "涡旋", "径向"];
pub(super) fn force_index(field: FireForceField) -> usize {
    match field {
        FireForceField::Wind { .. } => 0,
        FireForceField::Turbulence { .. } => 1,
        FireForceField::Vortex { .. } => 2,
        FireForceField::Radial { .. } => 3,
    }
}

pub(super) fn force_preset(index: usize) -> Option<FireForceField> {
    Some(match index {
        0 => FireForceField::Wind {
            direction: [1., 0., 0.],
            strength: 1.,
        },
        1 => FireForceField::Turbulence {
            strength: 2.,
            scale: 1.,
        },
        2 => FireForceField::Vortex {
            center: [0., 1., 0.],
            axis: [0., 1., 0.],
            strength: 3.,
            radius: 1.,
            lift: 1.,
            inward: 0.2,
        },
        3 => FireForceField::Radial {
            center: [0., 1., 0.],
            strength: 2.,
            radius: 1.,
        },
        _ => return None,
    })
}
