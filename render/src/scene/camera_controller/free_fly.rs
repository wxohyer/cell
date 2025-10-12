use math::core::Vec3;

use super::{
    super::camera::{CameraKind, PerspectiveCamera},
    CameraController,
};

/// Simple free-flying camera controller using WASD + QE style movement.
pub struct FreeFlyController {
    pub move_speed: f32,
    pub look_sensitivity: f32,
    yaw: f32,
    pitch: f32,
    last_cursor: Option<(f32, f32)>,
}

impl FreeFlyController {
    pub fn new(move_speed: f32, look_sensitivity: f32) -> Self {
        Self {
            move_speed,
            look_sensitivity,
            yaw: 0.0,
            pitch: 0.0,
            last_cursor: None,
        }
    }

    fn update_perspective(
        &mut self,
        camera: &mut PerspectiveCamera,
        input: &crate::input::InputState,
        dt: f32,
    ) {
        if self.last_cursor.is_none() {
            let dir = (camera.target - camera.position).normalize_or_zero();
            self.yaw = dir.z.atan2(dir.x);
            self.pitch = dir.y.asin();
        }

        let forward = (camera.target - camera.position).normalize_or_zero();
        let right = forward.cross(camera.up).normalize_or_zero();
        let up = camera.up.normalize_or_zero();
        let speed = self.move_speed * dt;

        if input.is_forward_pressed {
            camera.position += forward * speed;
            camera.target += forward * speed;
        }
        if input.is_backward_pressed {
            camera.position -= forward * speed;
            camera.target -= forward * speed;
        }
        if input.is_left_pressed {
            camera.position -= right * speed;
            camera.target -= right * speed;
        }
        if input.is_right_pressed {
            camera.position += right * speed;
            camera.target += right * speed;
        }
        if input.is_raise_pressed {
            camera.position += up * speed;
            camera.target += up * speed;
        }
        if input.is_lower_pressed {
            camera.position -= up * speed;
            camera.target -= up * speed;
        }

        if let Some(cursor) = input.cursor_position {
            if input.mouse_dragging && input.drag_delta != (0.0, 0.0) {
                let delta = input.drag_delta;
                self.yaw += delta.0 * self.look_sensitivity * dt;
                self.pitch = (self.pitch - delta.1 * self.look_sensitivity * dt).clamp(
                    -std::f32::consts::FRAC_PI_2 + 0.01,
                    std::f32::consts::FRAC_PI_2 - 0.01,
                );

                let direction = Vec3::new(
                    self.yaw.cos() * self.pitch.cos(),
                    self.pitch.sin(),
                    self.yaw.sin() * self.pitch.cos(),
                );
                camera.target = camera.position + direction.normalize_or_zero();
            }
            self.last_cursor = Some(cursor);
        }
    }
}

impl CameraController for FreeFlyController {
    fn update(&mut self, camera: &mut CameraKind, input: &crate::input::InputState, dt: f32) {
        match camera {
            CameraKind::Perspective(cam) => self.update_perspective(cam, input, dt),
            CameraKind::Orthographic(_) | CameraKind::Ui(_) => {}
        }
    }
}
