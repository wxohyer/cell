use math::core::{Point3, Vec2, Vec3};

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

    pub fn sync_from_camera(&mut self, camera: &PerspectiveCamera) {
        let dir = (camera.target - camera.position).normalize_or_zero();
        self.yaw = dir.z.atan2(dir.x);
        self.pitch = dir.y.asin();
        self.last_cursor = None;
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

        let look_delta = input.axis2d("camera.look_delta");
        if input.bool("camera.look_active") && look_delta != Vec2::ZERO {
            self.yaw += look_delta.x * self.look_sensitivity * dt;
            self.pitch = (self.pitch - look_delta.y * self.look_sensitivity * dt).clamp(
                -std::f32::consts::FRAC_PI_2 + 0.01,
                std::f32::consts::FRAC_PI_2 - 0.01,
            );
        }

        let pitch_cos = self.pitch.cos();
        let forward = Vec3::new(
            self.yaw.cos() * pitch_cos,
            self.pitch.sin(),
            self.yaw.sin() * pitch_cos,
        )
        .normalize_or_zero();

        let mut right = Vec3::new(-self.yaw.sin(), 0.0, self.yaw.cos());
        if right.length_squared() < 1.0e-6 {
            right = Vec3::X;
        } else {
            right = right.normalize_or_zero();
        }

        let mut up = right.cross(forward).normalize_or_zero();
        if up.length_squared() < 1.0e-6 {
            up = Vec3::Y;
        }
        let speed = self.move_speed * dt;

        let mut position = Vec3::new(camera.position.x, camera.position.y, camera.position.z);

        if input.bool("move.forward") {
            position += forward * speed;
        }
        if input.bool("move.backward") {
            position -= forward * speed;
        }
        if input.bool("move.left") {
            position -= right * speed;
        }
        if input.bool("move.right") {
            position += right * speed;
        }
        if input.bool("move.up") {
            position += up * speed;
        }
        if input.bool("move.down") {
            position -= up * speed;
        }

        camera.position = Point3::new(position.x, position.y, position.z);
        camera.target = Point3::new(
            camera.position.x + forward.x,
            camera.position.y + forward.y,
            camera.position.z + forward.z,
        );
        camera.up = up;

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
