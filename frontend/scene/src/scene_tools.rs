//! 场景标准视角和投影切换。

/// 将相机权威基底映射为不依赖渲染器的 UI 展示。
pub fn navigation_model(
    orbit: &render::three_d::OrbitCamera,
) -> eui_components::ViewNavigationModel {
    use eui_components::NavigationAxis as A;
    use render::three_d::{CameraProjection, StandardView as V};
    let basis = orbit.basis();
    eui_components::ViewNavigationModel {
        right: basis.right.map(|v| v as f32),
        up: basis.up.map(|v| v as f32),
        back: basis.back.map(|v| v as f32),
        orthographic: orbit.projection() == CameraProjection::Orthographic,
        selected: orbit.standard_view().map(|view| match view {
            V::Right => A::PositiveX,
            V::Left => A::NegativeX,
            V::Top => A::PositiveY,
            V::Bottom => A::NegativeY,
            V::Front => A::PositiveZ,
            V::Back => A::NegativeZ,
        }),
    }
}
pub fn navigate(
    orbit: &mut render::three_d::OrbitCamera,
    action: eui_components::ViewNavigationAction,
) {
    use eui_components::{NavigationAxis as A, ViewNavigationAction as Action};
    use render::three_d::StandardView as V;
    match action {
        Action::ToggleProjection => orbit.toggle_projection(),
        Action::SelectAxis(axis) => {
            let view = match axis {
                A::PositiveX => V::Right,
                A::NegativeX => V::Left,
                A::PositiveY => V::Top,
                A::NegativeY => V::Bottom,
                A::PositiveZ => V::Front,
                A::NegativeZ => V::Back,
            };
            orbit.set_standard_view(if orbit.standard_view() == Some(view) {
                view.opposite()
            } else {
                view
            });
        }
    }
}
