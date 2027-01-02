//! 3D 视口轨道相机与投影矩阵计算。

use bytemuck::{Pod, Zeroable};
use eui_components::ViewportIntent;

#[derive(Clone, Copy, Debug)]
pub struct OrbitCamera {
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y_rad: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self::look_at([2.2, 1.7, 2.6], [0.0, 0.35, 0.0])
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub view: [[f32; 4]; 4],
    pub proj: [[f32; 4]; 4],
    pub eye: [f32; 4],
    pub right: [f32; 4],
    pub up: [f32; 4],
    pub forward: [f32; 4],
    pub viewport: [f32; 4], // width, height, near, far
}

impl OrbitCamera {
    pub fn look_at(eye: [f32; 3], target: [f32; 3]) -> Self {
        let dx = eye[0] - target[0];
        let dy = eye[1] - target[1];
        let dz = eye[2] - target[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.05);
        let nx = dx / dist;
        let ny = (dy / dist).clamp(-0.999, 0.999);
        let nz = dz / dist;
        Self {
            target,
            yaw: nx.atan2(nz),
            pitch: ny.asin().clamp(-1.48, 1.48),
            distance: dist,
            fov_y_rad: 45.0_f32.to_radians(),
            near: 0.05,
            far: 80.0,
        }
    }

    pub fn navigate(&mut self, intent: ViewportIntent) -> bool {
        match intent {
            ViewportIntent::Orbit(delta) => {
                self.yaw = (self.yaw - delta.x * 0.0075).rem_euclid(std::f32::consts::TAU);
                self.pitch = (self.pitch + delta.y * 0.0075).clamp(-1.48, 1.48);
                true
            }
            ViewportIntent::Pan(delta) => {
                let (_, right, up, _) = self.basis();
                let scale = self.distance * 0.0016;
                for i in 0..3 {
                    self.target[i] += (-right[i] * delta.x + up[i] * delta.y) * scale;
                }
                true
            }
            ViewportIntent::Zoom(delta) => {
                let factor = (delta.y * 0.0022).clamp(-0.8, 0.8).exp();
                self.distance = (self.distance * factor).clamp(0.25, 30.0);
                true
            }
            _ => false,
        }
    }

    pub fn basis(&self) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let outward = [sy * cp, sp, cy * cp];
        let eye = [
            self.target[0] + outward[0] * self.distance,
            self.target[1] + outward[1] * self.distance,
            self.target[2] + outward[2] * self.distance,
        ];
        let forward = normalize([-outward[0], -outward[1], -outward[2]]);
        let right = normalize(cross(forward, [0.0, 1.0, 0.0]));
        let up = normalize(cross(right, forward));
        (eye, right, up, forward)
    }

    pub fn uniform(&self, width: f32, height: f32) -> CameraUniform {
        let aspect = (width / height.max(1.0)).max(0.01);
        let (eye, right, up, forward) = self.basis();
        let view = mat4_look_at(eye, right, up, forward);
        let proj = mat4_perspective_rh_zo(self.fov_y_rad, aspect, self.near, self.far);
        let view_proj = mat4_mul(proj, view);
        let inv_view_proj = mat4_inverse(view_proj).unwrap_or(MAT4_IDENTITY);
        CameraUniform {
            view_proj,
            inv_view_proj,
            view,
            proj,
            eye: [eye[0], eye[1], eye[2], 1.0],
            right: [right[0], right[1], right[2], 0.0],
            up: [up[0], up[1], up[2], 0.0],
            forward: [forward[0], forward[1], forward[2], 0.0],
            viewport: [width, height, self.near, self.far],
        }
    }

    /// 由视口局部像素坐标计算世界空间射线 `(origin, dir)`。
    pub fn ray_from_viewport(&self, local_x: f32, local_y: f32, width: f32, height: f32) -> ([f32; 3], [f32; 3]) {
        let ndc_x = (local_x / width.max(1.0)) * 2.0 - 1.0;
        let ndc_y = 1.0 - (local_y / height.max(1.0)) * 2.0;
        let u = self.uniform(width, height);
        let near_w = mat4_project_point(u.inv_view_proj, [ndc_x, ndc_y, 0.0]);
        let far_w = mat4_project_point(u.inv_view_proj, [ndc_x, ndc_y, 1.0]);
        let dir = normalize([
            far_w[0] - near_w[0],
            far_w[1] - near_w[1],
            far_w[2] - near_w[2],
        ]);
        ([u.eye[0], u.eye[1], u.eye[2]], dir)
    }
}

pub const MAT4_IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = dot(v, v).sqrt();
    if len > 1e-8 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, -1.0]
    }
}

fn mat4_look_at(eye: [f32; 3], right: [f32; 3], up: [f32; 3], forward: [f32; 3]) -> [[f32; 4]; 4] {
    let back = [-forward[0], -forward[1], -forward[2]];
    [
        [right[0], up[0], back[0], 0.0],
        [right[1], up[1], back[1], 0.0],
        [right[2], up[2], back[2], 0.0],
        [-dot(right, eye), -dot(up, eye), -dot(back, eye), 1.0],
    ]
}

fn mat4_perspective_rh_zo(fov_y: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_y * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

pub fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = a[0][r] * b[c][0]
                + a[1][r] * b[c][1]
                + a[2][r] * b[c][2]
                + a[3][r] * b[c][3];
        }
    }
    out
}

fn mat4_project_point(m: [[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    let x = m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0];
    let y = m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1];
    let z = m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2];
    let w = m[0][3] * p[0] + m[1][3] * p[1] + m[2][3] * p[2] + m[3][3];
    let inv_w = if w.abs() > 1e-8 { 1.0 / w } else { 1.0 };
    [x * inv_w, y * inv_w, z * inv_w]
}

fn mat4_inverse(m: [[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    // 4x4 Gauss-Jordan 求逆（列主序）。
    let mut a = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = f64::from(m[c][r]);
        }
        a[r][4 + r] = 1.0;
    }
    for i in 0..4 {
        let mut pivot = i;
        for r in (i + 1)..4 {
            if a[r][i].abs() > a[pivot][i].abs() {
                pivot = r;
            }
        }
        if a[pivot][i].abs() < 1e-12 {
            return None;
        }
        a.swap(i, pivot);
        let div = a[i][i];
        for c in 0..8 {
            a[i][c] /= div;
        }
        for r in 0..4 {
            if r != i {
                let f = a[r][i];
                for c in 0..8 {
                    a[r][c] -= f * a[i][c];
                }
            }
        }
    }
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[c][r] = a[r][4 + c] as f32;
        }
    }
    Some(out)
}
