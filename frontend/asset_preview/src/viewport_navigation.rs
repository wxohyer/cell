//! 在资源视口中执行设备无关的观察意图。

use eui_components::{ViewportDirection, ViewportIntent, ViewportNavigationAction};
use math::Vec2;
use render::three_d::{OrbitCamera, StandardView, StaticRenderError};

const ORBIT_RADIANS_PER_PIXEL: f32 = 0.008;

pub(crate) fn move_camera(
    orbit: &mut OrbitCamera,
    size: Vec2,
    intent: ViewportIntent,
) -> Result<bool, StaticRenderError> {
    match intent {
        ViewportIntent::Orbit(delta) if delta != Vec2::ZERO => orbit.rotate(delta)?,
        ViewportIntent::Pan(delta) if delta != Vec2::ZERO => orbit.pan(delta, size)?,
        ViewportIntent::Zoom(delta) if delta.y != 0. => orbit.zoom(-delta.y)?,
        _ => return Ok(false),
    }
    Ok(true)
}

/// 取景和作品相机由文档处理，此处仅修改轨道相机。
pub fn apply_navigation(
    orbit: &mut OrbitCamera,
    size: Vec2,
    action: ViewportNavigationAction,
) -> Result<(), StaticRenderError> {
    use ViewportNavigationAction::*;
    match action {
        LookFrom(direction) => orbit.set_standard_view(match direction {
            ViewportDirection::Front => StandardView::Front,
            ViewportDirection::Back => StandardView::Back,
            ViewportDirection::Right => StandardView::Right,
            ViewportDirection::Left => StandardView::Left,
            ViewportDirection::Top => StandardView::Top,
            ViewportDirection::Bottom => StandardView::Bottom,
        }),
        ToggleProjection => orbit.toggle_projection(),
        Opposite => {
            let projection = orbit.projection();
            if let Some(standard) = orbit.standard_view() {
                orbit.set_standard_view(standard.opposite());
            } else {
                // 保留观察中心和投影，反转方位角与仰角。
                let pitch = orbit.basis().back[1].clamp(-1., 1.).asin() as f32;
                orbit.rotate(
                    Vec2::new(std::f32::consts::PI, -2. * pitch) / ORBIT_RADIANS_PER_PIXEL,
                )?;
            }
            if orbit.projection() != projection {
                orbit.toggle_projection();
            }
        }
        StepOrbit(direction) => {
            orbit.rotate(direction * (15_f32.to_radians() / ORBIT_RADIANS_PER_PIXEL))?
        }
        StepPan(direction) => orbit.pan(direction * size.y * 0.1, size)?,
        StepZoom(step) => orbit.zoom(-step * 120.)?,
        FrameSelection | FrameAll | ViewMenu | ToggleCamera => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::three_d::CameraProjection;

    #[test]
    fn standard_views_share_zoom_direction_and_preserve_projection_when_flipped() {
        let size = Vec2::new(800., 600.);
        let mut orbit = OrbitCamera::default();
        apply_navigation(
            &mut orbit,
            size,
            ViewportNavigationAction::LookFrom(ViewportDirection::Top),
        )
        .unwrap();
        assert_eq!(orbit.standard_view(), Some(StandardView::Top));
        assert_eq!(orbit.projection(), CameraProjection::Orthographic);
        let distance = orbit.distance();
        move_camera(&mut orbit, size, ViewportIntent::Zoom(Vec2::new(0., -120.))).unwrap();
        assert!(orbit.distance() < distance);
        apply_navigation(&mut orbit, size, ViewportNavigationAction::StepZoom(1.)).unwrap();
        assert!((orbit.distance() - distance).abs() < 1e-6);
        apply_navigation(&mut orbit, size, ViewportNavigationAction::ToggleProjection).unwrap();
        apply_navigation(&mut orbit, size, ViewportNavigationAction::Opposite).unwrap();
        assert_eq!(orbit.standard_view(), Some(StandardView::Bottom));
        assert_eq!(orbit.projection(), CameraProjection::Perspective);
    }
}
