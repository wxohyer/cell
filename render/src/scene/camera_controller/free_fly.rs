use math::core::{Vec2, Vec3};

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
    last_cursor: Option<Vec2>,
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
        input: &crate::input::InputFrame,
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

        if input.bool("move.forward") {
            camera.position += forward * speed;
            camera.target += forward * speed;
        }
        if input.bool("move.backward") {
            camera.position -= forward * speed;
            camera.target -= forward * speed;
        }
        if input.bool("move.left") {
            camera.position -= right * speed;
            camera.target -= right * speed;
        }
        if input.bool("move.right") {
            camera.position += right * speed;
            camera.target += right * speed;
        }
        if input.bool("move.up") {
            camera.position += up * speed;
            camera.target += up * speed;
        }
        if input.bool("move.down") {
            camera.position -= up * speed;
            camera.target -= up * speed;
        }

        let look_delta = input.axis2d("camera.look_delta");
        if input.bool("camera.look_active") && look_delta != Vec2::ZERO {
            self.yaw += look_delta.x * self.look_sensitivity * dt;
            self.pitch = (self.pitch - look_delta.y * self.look_sensitivity * dt).clamp(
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

        self.last_cursor = input.pointer_position();
    }
}

impl CameraController for FreeFlyController {
    fn update(&mut self, camera: &mut CameraKind, input: &crate::input::InputFrame, dt: f32) {
        match camera {
            CameraKind::Perspective(cam) => self.update_perspective(cam, input, dt),
            CameraKind::Orthographic(_) | CameraKind::Ui(_) => {}
        }
    }
}
