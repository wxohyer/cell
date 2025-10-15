use math::core::Vec3;

use super::{
    super::camera::{CameraKind, PerspectiveCamera},
    CameraController,
};

/// First person camera controller that constrains movement to the ground plane while allowing vertical adjustments.
pub struct FirstPersonController {
    pub move_speed: f32,
    pub look_sensitivity: f32,
    yaw: f32,
    pitch: f32,
    last_cursor: Option<(f32, f32)>,
}

impl FirstPersonController {
    pub fn new(move_speed: f32, look_sensitivity: f32) -> Self {
        Self {
            move_speed,
            look_sensitivity,
            yaw: 0.0,
            pitch: 0.0,
            last_cursor: None,
        }
    }

    fn initialise_orientation(&mut self, camera: &PerspectiveCamera) {
        if self.last_cursor.is_none() {
            let dir = (camera.target - camera.position).normalize_or_zero();
            self.yaw = dir.z.atan2(dir.x);
            self.pitch = dir.y.asin();
        }
    }

    fn update_perspective(
        &mut self,
        camera: &mut PerspectiveCamera,
        input: &crate::input::InputState,
        dt: f32,
    ) {
        self.initialise_orientation(camera);

        let yaw_sin = self.yaw.sin();
        let yaw_cos = self.yaw.cos();
        let pitch_sin = self.pitch.sin();
        let pitch_cos = self.pitch.cos();

        let forward =
            Vec3::new(yaw_cos * pitch_cos, pitch_sin, yaw_sin * pitch_cos).normalize_or_zero();
        let forward_flat = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
        let up = Vec3::Y;
        let right_flat = forward_flat.cross(up).normalize_or_zero();

        let speed = self.move_speed * dt;

        if input.is_forward_pressed {
            camera.position += forward_flat * speed;
        }
        if input.is_backward_pressed {
            camera.position -= forward_flat * speed;
        }
        if input.is_left_pressed {
            camera.position -= right_flat * speed;
        }
        if input.is_right_pressed {
            camera.position += right_flat * speed;
        }
        if input.is_raise_pressed {
            camera.position += up * speed;
        }
        if input.is_lower_pressed {
            camera.position -= up * speed;
        }

        if input.mouse_dragging && input.drag_delta != (0.0, 0.0) {
            let delta = input.drag_delta;
            self.yaw += delta.0 * self.look_sensitivity * dt;
            self.pitch = (self.pitch - delta.1 * self.look_sensitivity * dt).clamp(
                -std::f32::consts::FRAC_PI_2 + 0.01,
                std::f32::consts::FRAC_PI_2 - 0.01,
            );
        }

        camera.up = Vec3::Y;
        camera.target = camera.position
            + Vec3::new(
                self.yaw.cos() * self.pitch.cos(),
                self.pitch.sin(),
                self.yaw.sin() * self.pitch.cos(),
            );
        self.last_cursor = input.cursor_position;
    }
}

impl CameraController for FirstPersonController {
    fn update(&mut self, camera: &mut CameraKind, input: &crate::input::InputState, dt: f32) {
        match camera {
            CameraKind::Perspective(cam) => self.update_perspective(cam, input, dt),
            CameraKind::Orthographic(_) | CameraKind::Ui(_) => {}
        }
    }
}
