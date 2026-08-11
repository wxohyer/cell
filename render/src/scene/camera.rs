use math::core::{Mat4, Point3, Vec3, Vec4};

#[derive(Debug, Clone)]
pub struct PerspectiveCamera {
    pub position: Point3,
    pub target: Point3,
    pub up: Vec3,
    pub vertical_fov: f32,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
}

#[derive(Debug, Clone)]
pub struct OrthographicCamera {
    pub position: Point3,
    pub target: Point3,
    pub up: Vec3,
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
    pub top: f32,
    pub near: f32,
    pub far: f32,
}

#[derive(Debug, Clone)]
pub struct UiCamera {
    pub viewport_size: Vec3,
}

#[derive(Debug, Clone)]
pub enum CameraKind {
    Perspective(PerspectiveCamera),
    Orthographic(OrthographicCamera),
    Ui(UiCamera),
}

impl PerspectiveCamera {
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.position, self.target, self.up)
    }

    pub fn projection_matrix(&self) -> Mat4 {
        Mat4::perspective_rh(self.vertical_fov, self.aspect, self.near, self.far)
    }

    pub fn view_projection(&self) -> Mat4 {
        self.projection_matrix().mul_mat4(&self.view_matrix())
    }
}

impl Default for PerspectiveCamera {
    fn default() -> Self {
        Self {
            position: Point3::new(0.0, 0.0, 5.0),
            target: Point3::new(0.0, 0.0, 0.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            vertical_fov: 45f32.to_radians(),
            aspect: 16.0 / 9.0,
            near: 0.1,
            far: 1000.0,
        }
    }
}

impl OrthographicCamera {
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.position, self.target, self.up)
    }

    pub fn projection_matrix(&self) -> Mat4 {
        orthographic_rh(
            self.left,
            self.right,
            self.bottom,
            self.top,
            self.near,
            self.far,
        )
    }

    pub fn view_projection(&self) -> Mat4 {
        self.projection_matrix().mul_mat4(&self.view_matrix())
    }
}

impl Default for OrthographicCamera {
    fn default() -> Self {
        Self {
            position: Point3::new(0.0, 0.0, 10.0),
            target: Point3::new(0.0, 0.0, 0.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            left: -10.0,
            right: 10.0,
            bottom: -10.0,
            top: 10.0,
            near: -10.0,
            far: 10.0,
        }
    }
}

impl UiCamera {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            viewport_size: Vec3::new(width, height, 0.0),
        }
    }

    pub fn view_projection(&self) -> Mat4 {
        orthographic_rh(
            0.0,
            self.viewport_size.x,
            self.viewport_size.y,
            0.0,
            -1.0,
            1.0,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CameraUniform {
    pub view: [[f32; 4]; 4],
    pub projection: [[f32; 4]; 4],
    pub view_proj: [[f32; 4]; 4],
    pub view_inverse: [[f32; 4]; 4],
    pub view_proj_inverse: [[f32; 4]; 4],
}

impl CameraUniform {
    pub fn from_camera(camera: &CameraKind) -> Self {
        let (view, proj) = match camera {
            CameraKind::Perspective(cam) => (cam.view_matrix(), cam.projection_matrix()),
            CameraKind::Orthographic(cam) => (cam.view_matrix(), cam.projection_matrix()),
            CameraKind::Ui(cam) => (Mat4::IDENTITY, cam.view_projection()),
        };
        let view_proj = proj.mul_mat4(&view);
        let view_inverse = view.try_inverse().unwrap_or(Mat4::IDENTITY);
        let view_proj_inverse = view_proj.try_inverse().unwrap_or(Mat4::IDENTITY);
        Self {
            view: view.to_cols_array_2d(),
            projection: proj.to_cols_array_2d(),
            view_proj: view_proj.to_cols_array_2d(),
            view_inverse: view_inverse.to_cols_array_2d(),
            view_proj_inverse: view_proj_inverse.to_cols_array_2d(),
        }
    }
}

fn orthographic_rh(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Mat4 {
    let rml = right - left;
    let tmb = top - bottom;
    let fmn = far - near;

    let sx = 2.0 / rml;
    let sy = 2.0 / tmb;
    let sz = -2.0 / fmn;
    let tx = -(right + left) / rml;
    let ty = -(top + bottom) / tmb;
    let tz = -(far + near) / fmn;

    Mat4::from_cols(
        Vec4::new(sx, 0.0, 0.0, 0.0),
        Vec4::new(0.0, sy, 0.0, 0.0),
        Vec4::new(0.0, 0.0, sz, 0.0),
        Vec4::new(tx, ty, tz, 1.0),
    )
}
