use math::core::{Point3, Vec2, Vec3};

use super::{
    super::camera::{CameraKind, PerspectiveCamera},
    CameraController,
};

/// Orbit camera controller rotating around a pivot point.
pub struct OrbitController {
    pub look_sensitivity: f32,
    pub zoom_speed: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    yaw: f32,
    pitch: f32,
    distance: f32,
    pivot: Option<Point3>,
    last_cursor: Option<Vec2>,
}

impl OrbitController {
    pub fn new(look_sensitivity: f32, zoom_speed: f32, distance: f32) -> Self {
        Self {
            look_sensitivity,
            zoom_speed,
            min_distance: 0.25,
            max_distance: 100.0,
            yaw: 0.0,
            pitch: 0.3,
            distance: distance.clamp(0.25, 100.0),
            pivot: None,
            last_cursor: None,
        }
    }

    pub fn focus(&mut self, pivot: Point3, distance: f32) {
        self.pivot = Some(pivot);
        self.distance = distance.clamp(self.min_distance, self.max_distance);
        self.last_cursor = None;
    }

    pub fn sync_from_camera(&mut self, camera: &PerspectiveCamera) {
        let pivot = self.pivot.unwrap_or(camera.target);
        self.pivot = Some(pivot);
        let offset = camera.position - pivot;
        let distance = offset.length();
        self.distance = distance.clamp(self.min_distance, self.max_distance);

        let dir = (camera.target - camera.position).normalize_or_zero();
        self.yaw = dir.z.atan2(dir.x);
        self.pitch = dir.y.asin();
        self.last_cursor = None;
    }

    fn initialise_state(&mut self, camera: &PerspectiveCamera) {
        if self.pivot.is_none() {
            self.pivot = Some(camera.target);
        }
        if self.last_cursor.is_none() {
            let pivot = self.pivot.unwrap_or(camera.target);
            let offset = camera.position - pivot;
            self.distance = offset.length().clamp(self.min_distance, self.max_distance);

            let dir = (camera.target - camera.position).normalize_or_zero();
            self.yaw = dir.z.atan2(dir.x);
            self.pitch = dir.y.asin();
        }
    }

    fn update_perspective(
        &mut self,
        camera: &mut PerspectiveCamera,
        input: &crate::input::InputFrame,
        dt: f32,
    ) {
        self.initialise_state(camera);
        let pivot = self.pivot.unwrap_or(camera.target);

        let look_delta = input.axis2d("camera.look_delta");
        if input.bool("camera.look_active") && look_delta != Vec2::ZERO {
            self.yaw += look_delta.x * self.look_sensitivity * dt;
            self.pitch = (self.pitch - look_delta.y * self.look_sensitivity * dt).clamp(-1.3, 1.3);
        }

        if input.bool("move.forward") {
            self.distance =
                (self.distance - self.zoom_speed * dt).clamp(self.min_distance, self.max_distance);
        }
        if input.bool("move.backward") {
            self.distance =
                (self.distance + self.zoom_speed * dt).clamp(self.min_distance, self.max_distance);
        }
        if input.bool("move.up") {
            self.pivot = Some(pivot + Vec3::Y * self.zoom_speed * dt);
        }
        if input.bool("move.down") {
            self.pivot = Some(pivot - Vec3::Y * self.zoom_speed * dt);
        }

        let pivot = self.pivot.unwrap_or(camera.target);
        let pitch_cos = self.pitch.cos();
        let direction = Vec3::new(
            self.yaw.cos() * pitch_cos,
            self.pitch.sin(),
            self.yaw.sin() * pitch_cos,
        )
        .normalize_or_zero();

        camera.position = pivot - direction * self.distance;
        camera.target = pivot;
        camera.up = Vec3::Y;
        self.last_cursor = input.pointer_position();
    }
}

impl CameraController for OrbitController {
    fn update(&mut self, camera: &mut CameraKind, input: &crate::input::InputFrame, dt: f32) {
        match camera {
            CameraKind::Perspective(cam) => self.update_perspective(cam, input, dt),
            CameraKind::Orthographic(_) | CameraKind::Ui(_) => {}
        }
    }
}
