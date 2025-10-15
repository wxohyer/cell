use math::core::{Point3, Vec2, Vec3};

use super::{
    super::camera::{CameraKind, PerspectiveCamera},
    CameraController,
};

/// Third person controller following a focus point with configurable orbit distance.
pub struct ThirdPersonController {
    pub move_speed: f32,
    pub look_sensitivity: f32,
    pub follow_distance: f32,
    pub min_follow_distance: f32,
    yaw: f32,
    pitch: f32,
    focus: Option<Point3>,
    last_cursor: Option<Vec2>,
}

impl ThirdPersonController {
    pub fn new(move_speed: f32, look_sensitivity: f32, follow_distance: f32) -> Self {
        Self {
            move_speed,
            look_sensitivity,
            follow_distance: follow_distance.max(0.1),
            min_follow_distance: 0.5,
            yaw: 0.0,
            pitch: 0.3,
            focus: None,
            last_cursor: None,
        }
    }

    fn initialise_state(&mut self, camera: &PerspectiveCamera) {
        if self.focus.is_none() {
            self.focus = Some(camera.target);
        }
        if self.last_cursor.is_none() {
            let dir = (camera.target - camera.position).normalize_or_zero();
            self.yaw = dir.z.atan2(dir.x);
            self.pitch = dir.y.asin();
            self.follow_distance = camera
                .position
                .distance(camera.target)
                .max(self.min_follow_distance);
        }
    }

    fn update_perspective(
        &mut self,
        camera: &mut PerspectiveCamera,
        input: &crate::input::InputFrame,
        dt: f32,
    ) {
        self.initialise_state(camera);
        let mut focus = self.focus.unwrap_or(camera.target);

        let speed = self.move_speed * dt;
        let zoom_speed = self.move_speed * 0.75 * dt;

        let forward_dir = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin()).normalize_or_zero();
        let right_dir = forward_dir.cross(Vec3::Y).normalize_or_zero();

        if input.bool("move.forward") {
            focus += forward_dir * speed;
        }
        if input.bool("move.backward") {
            focus -= forward_dir * speed;
        }
        if input.bool("move.left") {
            focus -= right_dir * speed;
        }
        if input.bool("move.right") {
            focus += right_dir * speed;
        }
        if input.bool("move.up") {
            self.follow_distance =
                (self.follow_distance - zoom_speed).max(self.min_follow_distance);
        }
        if input.bool("move.down") {
            self.follow_distance += zoom_speed;
        }

        let look_delta = input.axis2d("camera.look_delta");
        if input.bool("camera.look_active") && look_delta != Vec2::ZERO {
            self.yaw += look_delta.x * self.look_sensitivity * dt;
            self.pitch = (self.pitch - look_delta.y * self.look_sensitivity * dt).clamp(-1.2, 1.2);
        }

        self.focus = Some(focus);
        let pitch_cos = self.pitch.cos();
        let direction_to_camera = Vec3::new(
            self.yaw.cos() * pitch_cos,
            self.pitch.sin(),
            self.yaw.sin() * pitch_cos,
        )
        .normalize_or_zero();

        camera.position = focus - direction_to_camera * self.follow_distance;
        camera.target = focus;
        camera.up = Vec3::Y;
        self.last_cursor = input.pointer_position();
    }
}

impl CameraController for ThirdPersonController {
    fn update(&mut self, camera: &mut CameraKind, input: &crate::input::InputFrame, dt: f32) {
        match camera {
            CameraKind::Perspective(cam) => self.update_perspective(cam, input, dt),
            CameraKind::Orthographic(_) | CameraKind::Ui(_) => {}
        }
    }
}
