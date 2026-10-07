use super::*;
use crate::asset::{Bounds, DecodedPrimitive};
use db::BlobId;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;
#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedMesh {
    decoded: Arc<DecodedPrimitive>,
    bounds: Bounds,
    fingerprint: BlobId,
}
impl GeneratedMesh {
    /// Internal rehydration by the canonical asset verifier after checking generated origin.
    /// This is not a public arbitrary-array constructor and must retain that verifier's Arc.
    pub(crate) fn from_verified_parts(
        decoded: Arc<DecodedPrimitive>,
        bounds: Bounds,
        fingerprint: BlobId,
    ) -> Self {
        Self {
            decoded,
            bounds,
            fingerprint,
        }
    }
    pub fn decoded_ref_count(&self) -> usize {
        Arc::strong_count(&self.decoded)
    }
    pub fn decoded(&self) -> &DecodedPrimitive {
        &self.decoded
    }
    pub fn bounds(&self) -> Bounds {
        self.bounds
    }
    pub fn fingerprint(&self) -> BlobId {
        self.fingerprint
    }
    pub fn decoded_arc(&self) -> Arc<DecodedPrimitive> {
        self.decoded.clone()
    }
    pub fn resident_bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + std::mem::size_of::<DecodedPrimitive>() as u64
            + self.decoded.positions.capacity() as u64 * 12
            + self.decoded.indices.capacity() as u64 * 4
            + self
                .decoded
                .normals
                .as_ref()
                .map_or(0, |v| v.capacity() as u64 * 12)
            + self
                .decoded
                .tangents
                .as_ref()
                .map_or(0, |v| v.capacity() as u64 * 16)
            + self.decoded.texcoords.capacity() as u64 * std::mem::size_of::<Vec<[f32; 2]>>() as u64
            + self
                .decoded
                .texcoords
                .iter()
                .map(|v| v.capacity() as u64 * 8)
                .sum::<u64>()
    }
    pub fn positions(&self) -> &[[f32; 3]] {
        &self.decoded.positions
    }
    pub fn normals(&self) -> &[[f32; 3]] {
        self.decoded.normals.as_deref().unwrap()
    }
    pub fn tangents(&self) -> &[[f32; 4]] {
        self.decoded.tangents.as_deref().unwrap()
    }
    pub fn tex_coords(&self) -> &[[f32; 2]] {
        &self.decoded.texcoords[0]
    }
    pub fn indices(&self) -> &[u32] {
        &self.decoded.indices
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedLine {
    points: Vec<[f64; 3]>,
    closed: bool,
    width_pixels: f64,
    color_linear: [f64; 3],
    bounds: Bounds,
    fingerprint: BlobId,
}
impl GeneratedLine {
    pub fn points(&self) -> &[[f64; 3]] {
        &self.points
    }
    pub fn closed(&self) -> bool {
        self.closed
    }
    pub fn width_pixels(&self) -> f64 {
        self.width_pixels
    }
    pub fn color_linear(&self) -> [f64; 3] {
        self.color_linear
    }
    pub fn bounds(&self) -> Bounds {
        self.bounds
    }
    pub fn fingerprint(&self) -> BlobId {
        self.fingerprint
    }
    pub fn resident_bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64 + self.points.capacity() as u64 * 24
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum GeneratedCurve {
    Line(GeneratedLine),
    Tube(GeneratedMesh),
}
pub type GeneratedGeometry = GeneratedCurve;
impl GeneratedCurve {
    pub fn fingerprint(&self) -> BlobId {
        match self {
            Self::Line(v) => v.fingerprint(),
            Self::Tube(v) => v.fingerprint(),
        }
    }
    pub fn resident_bytes(&self) -> u64 {
        match self {
            Self::Line(v) => v.resident_bytes(),
            Self::Tube(v) => v.resident_bytes(),
        }
    }
    pub fn bounds(&self) -> Bounds {
        match self {
            Self::Line(v) => v.bounds(),
            Self::Tube(v) => v.bounds(),
        }
    }
}
fn fingerprint_mesh(mesh: &ParametricMesh) -> Result<BlobId, ParametricError> {
    let mut v =
        serde_json::to_value(mesh).map_err(|_| ParametricError::Invalid("parameter encoding"))?;
    v["parameters"].as_object_mut().unwrap().remove("surface");
    canonicalize_zero(&mut v);
    Ok(BlobId::for_bytes(
        &serde_json::to_vec(&("cell-generated-v1", v)).unwrap(),
    ))
}
fn fingerprint_curve(curve: &ParametricCurve) -> Result<BlobId, ParametricError> {
    let mut v =
        serde_json::to_value(curve).map_err(|_| ParametricError::Invalid("parameter encoding"))?;
    let p = v["parameters"].as_object_mut().unwrap();
    p.remove("surface");
    let shape = p.get_mut("shape").unwrap();
    if let Some(points) = shape.get_mut("points").and_then(|p| p.as_array_mut()) {
        let mut ids = std::collections::BTreeMap::new();
        for (i, p) in points.iter_mut().enumerate() {
            ids.insert(p["id"].as_str().unwrap().to_string(), i);
            p.as_object_mut().unwrap().remove("id");
        }
        if let Some(sequence) = shape
            .get_mut("control_sequence")
            .and_then(|p| p.as_array_mut())
        {
            for p in sequence {
                let index = ids
                    .get(p.as_str().ok_or(ParametricError::PointIdentity)?)
                    .ok_or(ParametricError::PointIdentity)?;
                *p = serde_json::json!(index)
            }
        }
    }
    canonicalize_zero(&mut v);
    Ok(BlobId::for_bytes(
        &serde_json::to_vec(&("cell-generated-v1", v)).unwrap(),
    ))
}
pub fn component_fingerprint(
    kind: &crate::document::SceneComponentKind,
) -> Result<Option<BlobId>, ParametricError> {
    if let Some(mesh) = ParametricMesh::from_component(kind) {
        mesh.validate_parameters()?;
        return fingerprint_mesh(&mesh).map(Some);
    }
    if let Some(curve) = ParametricCurve::from_component(kind) {
        curve.validate_parameters()?;
        return fingerprint_curve(&curve).map(Some);
    }
    Ok(None)
}
pub fn generate_component(
    kind: &crate::document::SceneComponentKind,
) -> Result<Option<GeneratedGeometry>, ParametricError> {
    if let Some(mesh) = ParametricMesh::from_component(kind) {
        return generate_mesh(&mesh).map(|v| Some(GeneratedCurve::Tube(v)));
    }
    if let Some(curve) = ParametricCurve::from_component(kind) {
        return generate_curve(&curve).map(Some);
    }
    Ok(None)
}
/// Host-owned cancellation is observed during vertex rows, curve samples and verification.
pub fn generate_component_with_cancel(
    kind: &crate::document::SceneComponentKind,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<GeneratedGeometry>, ParametricError> {
    check_cancel(cancelled)?;
    if let Some(mesh) = ParametricMesh::from_component(kind) {
        return generate_mesh_with_cancel(&mesh, cancelled).map(|v| Some(GeneratedCurve::Tube(v)));
    }
    if let Some(curve) = ParametricCurve::from_component(kind) {
        return generate_curve_with_cancel(&curve, cancelled).map(Some);
    }
    Ok(None)
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|x| x * s)
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: [f64; 3]) -> Result<[f64; 3], ParametricError> {
    let s = dot(a, a).sqrt();
    if !s.is_finite() || s <= 1e-20 {
        return Err(ParametricError::Degenerate("zero direction"));
    }
    Ok(scale(a, 1. / s))
}
struct Builder<'a> {
    cancelled: &'a dyn Fn() -> bool,
    p: Vec<[f32; 3]>,
    n: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    i: Vec<u32>,
    uv_scale: [f64; 2],
}
impl<'a> Builder<'a> {
    fn new(
        vertices: usize,
        triangles: usize,
        uv_scale: [f64; 2],
        cancelled: &'a dyn Fn() -> bool,
    ) -> Result<Self, ParametricError> {
        check_cancel(cancelled)?;
        budget(vertices, triangles)?;
        Ok(Self {
            cancelled,
            p: Vec::with_capacity(vertices),
            n: Vec::with_capacity(vertices),
            uv: Vec::with_capacity(vertices),
            i: Vec::with_capacity(triangles * 3),
            uv_scale,
        })
    }
    fn vertex(&mut self, p: [f64; 3], n: [f64; 3], uv: [f64; 2]) -> u32 {
        let i = self.p.len() as u32;
        self.p.push(p.map(|v| v as f32));
        self.n.push(n.map(|v| v as f32));
        self.uv
            .push(std::array::from_fn(|i| (uv[i] * self.uv_scale[i]) as f32));
        i
    }
    fn triangle(&mut self, a: u32, mut b: u32, mut c: u32) {
        let p = |i: u32| self.p[i as usize].map(f64::from);
        let face = cross(sub(p(b), p(a)), sub(p(c), p(a)));
        let average = add(
            add(
                self.n[a as usize].map(f64::from),
                self.n[b as usize].map(f64::from),
            ),
            self.n[c as usize].map(f64::from),
        );
        if dot(face, average) < 0. {
            std::mem::swap(&mut b, &mut c)
        }
        self.i.extend([a, b, c])
    }
    fn finish(mut self, flat: bool, fingerprint: BlobId) -> Result<GeneratedMesh, ParametricError> {
        if flat {
            let mut next = Builder::new(self.i.len(), self.i.len() / 3, [1., 1.], self.cancelled)?;
            for tri in self.i.as_chunks::<3>().0 {
                check_cancel(self.cancelled)?;
                let p: [[f64; 3]; 3] =
                    std::array::from_fn(|j| self.p[tri[j] as usize].map(f64::from));
                let n = norm(cross(sub(p[1], p[0]), sub(p[2], p[0])))?;
                let mut ix = [0; 3];
                for j in 0..3 {
                    ix[j] = next.vertex(p[j], n, self.uv[tri[j] as usize].map(f64::from))
                }
                next.i.extend(ix)
            }
            self = next;
        }
        budget(self.p.len(), self.i.len() / 3)?;
        if self
            .p
            .iter()
            .flatten()
            .chain(self.n.iter().flatten())
            .chain(self.uv.iter().flatten())
            .any(|v| !v.is_finite())
        {
            return Err(ParametricError::Degenerate("nonfinite f32 streams"));
        }
        let mut tangents = vec![[0.; 3]; self.p.len()];
        let mut bitangents = vec![[0.; 3]; self.p.len()];
        for tri in self.i.as_chunks::<3>().0 {
            check_cancel(self.cancelled)?;
            let p: [[f64; 3]; 3] = std::array::from_fn(|j| self.p[tri[j] as usize].map(f64::from));
            let e1 = sub(p[1], p[0]);
            let e2 = sub(p[2], p[0]);
            let area = dot(cross(e1, e2), cross(e1, e2));
            let l1 = dot(e1, e1);
            let l2 = dot(e2, e2);
            if !area.is_finite() || area <= 0.0 || l1 == 0. || l2 == 0. {
                return Err(ParametricError::Degenerate("f32 triangle"));
            }
            let uv: [[f64; 2]; 3] =
                std::array::from_fn(|j| self.uv[tri[j] as usize].map(f64::from));
            let a = [uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]];
            let b = [uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]];
            let den = a[0] * b[1] - b[0] * a[1];
            if den.abs() > 1e-20 {
                let tangent = scale(sub(scale(e1, b[1]), scale(e2, a[1])), 1. / den);
                let bitangent = scale(sub(scale(e2, a[0]), scale(e1, b[0])), 1. / den);
                for i in tri {
                    tangents[*i as usize] = add(tangents[*i as usize], tangent);
                    bitangents[*i as usize] = add(bitangents[*i as usize], bitangent)
                }
            }
        }
        let mut final_tangents = Vec::with_capacity(self.n.len());
        for (i, normal) in self.n.iter().enumerate() {
            check_cancel(self.cancelled)?;
            let n = norm(normal.map(f64::from))?;
            let mut t = sub(tangents[i], scale(n, dot(n, tangents[i])));
            if dot(t, t) < 1e-20 {
                let axis = if n[1].abs() < 0.9 {
                    [0., 1., 0.]
                } else {
                    [1., 0., 0.]
                };
                t = cross(axis, n);
            }
            let t = norm(t)?;
            final_tangents.push([
                t[0] as f32,
                t[1] as f32,
                t[2] as f32,
                if dot(cross(n, t), bitangents[i]) < 0. {
                    -1.
                } else {
                    1.
                },
            ]);
        }
        let tangents = final_tangents;
        let bounds = bounds(self.p.iter().map(|p| p.map(f64::from)))?;
        Ok(GeneratedMesh {
            decoded: Arc::new(DecodedPrimitive {
                positions: self.p,
                normals: Some(self.n),
                tangents: Some(tangents),
                texcoords: vec![self.uv],
                indices: self.i,
                colors: None,
                joints: None,
                weights: None,
            }),
            bounds,
            fingerprint,
        })
    }
}
fn budget(vertices: usize, triangles: usize) -> Result<(), ParametricError> {
    let bytes = vertices
        .checked_mul(48)
        .and_then(|n| triangles.checked_mul(12).and_then(|i| n.checked_add(i)))
        .ok_or(ParametricError::Budget)?;
    if vertices > MAX_GENERATED_VERTICES
        || triangles > MAX_GENERATED_TRIANGLES
        || bytes as u64 > MAX_GENERATED_BYTES
    {
        Err(ParametricError::Budget)
    } else {
        Ok(())
    }
}
fn bounds(points: impl Iterator<Item = [f64; 3]>) -> Result<Bounds, ParametricError> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in points {
        for k in 0..3 {
            if !p[k].is_finite() {
                return Err(ParametricError::Degenerate("bounds"));
            }
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    if min[0].is_infinite() {
        return Err(ParametricError::Degenerate("empty geometry"));
    }
    Ok(Bounds { min, max })
}
pub fn generate_mesh(mesh: &ParametricMesh) -> Result<GeneratedMesh, ParametricError> {
    generate_mesh_with_cancel(mesh, &|| false)
}
/// Cooperative CPU cancellation; host scheduling and Web yielding remain outside the pure domain.
pub fn generate_mesh_with_cancel(
    mesh: &ParametricMesh,
    cancelled: &dyn Fn() -> bool,
) -> Result<GeneratedMesh, ParametricError> {
    check_cancel(cancelled)?;
    mesh.validate_metadata()?;
    let fingerprint = fingerprint_mesh(mesh)?;
    match mesh {
        ParametricMesh::Plane(v) => {
            grid(v.length, v.width, 1, 1, v.uv_scale, cancelled)?.finish(false, fingerprint)
        }
        ParametricMesh::Grid(v) => grid(
            v.length,
            v.width,
            v.x_segments,
            v.z_segments,
            v.uv_scale,
            cancelled,
        )?
        .finish(false, fingerprint),
        ParametricMesh::Cube(v) => {
            let mut b = Builder::new(24, 12, v.uv_scale, cancelled)?;
            let dims = [v.length, v.height, v.width];
            for axis in 0..3 {
                for sign in [-1., 1.] {
                    let u = (axis + 1) % 3;
                    let w = (axis + 2) % 3;
                    let mut n = [0.; 3];
                    n[axis] = sign;
                    let first = b.p.len() as u32;
                    for (x, z) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
                        let mut p = [0.; 3];
                        p[axis] = sign * dims[axis] / 2.;
                        p[u] = x * dims[u] / 2.;
                        p[w] = z * dims[w] / 2.;
                        b.vertex(p, n, [(x + 1.) / 2., (z + 1.) / 2.]);
                    }
                    b.triangle(first, first + 1, first + 2);
                    b.triangle(first, first + 2, first + 3);
                }
            }
            b.finish(false, fingerprint)
        }
        ParametricMesh::Circle(v) => {
            let n = v.segments as usize;
            let mut b = Builder::new(n + 2, n, v.uv_scale, cancelled)?;
            cap(&mut b, v.radius, 0., v.segments, 1.);
            b.finish(false, fingerprint)
        }
        ParametricMesh::UvSphere(v) => {
            let n = v.longitude_segments as usize;
            let m = v.latitude_segments as usize;
            let triangles = 2 * n * (m - 1);
            budget(
                if v.normal_mode == NormalMode::Flat {
                    triangles * 3
                } else {
                    (n + 1) * (m + 1)
                },
                triangles,
            )?;
            let mut b = Builder::new((n + 1) * (m + 1), triangles, v.uv_scale, cancelled)?;
            for j in 0..=m {
                check_cancel(cancelled)?;
                let theta = PI * j as f64 / m as f64;
                for i in 0..=n {
                    let phi = periodic_angle(i, n);
                    let normal = [
                        theta.sin() * phi.cos(),
                        theta.cos(),
                        theta.sin() * phi.sin(),
                    ];
                    let p = if j == 0 {
                        [0., v.radius, 0.]
                    } else if j == m {
                        [0., -v.radius, 0.]
                    } else {
                        scale(normal, v.radius)
                    };
                    b.vertex(p, normal, [i as f64 / n as f64, j as f64 / m as f64]);
                }
            }
            for j in 0..m {
                check_cancel(cancelled)?;
                for i in 0..n {
                    let a = (j * (n + 1) + i) as u32;
                    let d = a + (n + 1) as u32;
                    if j > 0 {
                        b.triangle(a, d, a + 1)
                    }
                    if j < m - 1 {
                        b.triangle(a + 1, d, d + 1)
                    }
                }
            }
            b.finish(v.normal_mode == NormalMode::Flat, fingerprint)
        }
        ParametricMesh::Cylinder(v) => frustum(
            v.radius,
            v.radius,
            v.height,
            v.radial_segments,
            v.height_segments,
            v.cap_bottom,
            v.cap_top,
            v.normal_mode,
            v.uv_scale,
            fingerprint,
            cancelled,
        ),
        ParametricMesh::Cone(v) => frustum(
            v.bottom_radius,
            v.top_radius,
            v.height,
            v.radial_segments,
            v.height_segments,
            v.cap_bottom,
            v.cap_top,
            v.normal_mode,
            v.uv_scale,
            fingerprint,
            cancelled,
        ),
        ParametricMesh::Torus(v) => {
            if (v.major_radius + v.minor_radius) as f32 == v.major_radius as f32
                || (v.major_radius - v.minor_radius) as f32 == v.major_radius as f32
            {
                return Err(ParametricError::Degenerate(
                    "torus minor radius collapses in f32",
                ));
            }
            let n = v.major_segments as usize;
            let m = v.minor_segments as usize;
            let triangles = 2 * n * m;
            budget(
                if v.normal_mode == NormalMode::Flat {
                    triangles * 3
                } else {
                    (n + 1) * (m + 1)
                },
                triangles,
            )?;
            let mut b = Builder::new((n + 1) * (m + 1), triangles, v.uv_scale, cancelled)?;
            for j in 0..=n {
                check_cancel(cancelled)?;
                let a = periodic_angle(j, n);
                for i in 0..=m {
                    let t = periodic_angle(i, m);
                    let normal = [a.cos() * t.cos(), t.sin(), a.sin() * t.cos()];
                    b.vertex(
                        [
                            (v.major_radius + v.minor_radius * t.cos()) * a.cos(),
                            v.minor_radius * t.sin(),
                            (v.major_radius + v.minor_radius * t.cos()) * a.sin(),
                        ],
                        normal,
                        [j as f64 / n as f64, i as f64 / m as f64],
                    );
                }
            }
            for j in 0..n {
                check_cancel(cancelled)?;
                for i in 0..m {
                    let a = (j * (m + 1) + i) as u32;
                    let d = a + (m + 1) as u32;
                    b.triangle(a, a + 1, d);
                    b.triangle(a + 1, d + 1, d)
                }
            }
            b.finish(v.normal_mode == NormalMode::Flat, fingerprint)
        }
    }
}
fn grid<'a>(
    length: f64,
    width: f64,
    nx: u32,
    nz: u32,
    uv: [f64; 2],
    cancelled: &'a dyn Fn() -> bool,
) -> Result<Builder<'a>, ParametricError> {
    let nx = nx as usize;
    let nz = nz as usize;
    let mut b = Builder::new((nx + 1) * (nz + 1), nx * nz * 2, uv, cancelled)?;
    for j in 0..=nz {
        check_cancel(cancelled)?;
        for i in 0..=nx {
            b.vertex(
                [
                    length * (i as f64 / nx as f64 - 0.5),
                    0.,
                    width * (j as f64 / nz as f64 - 0.5),
                ],
                [0., 1., 0.],
                [i as f64 / nx as f64, j as f64 / nz as f64],
            );
        }
    }
    for j in 0..nz {
        check_cancel(cancelled)?;
        for i in 0..nx {
            let a = (j * (nx + 1) + i) as u32;
            let d = a + (nx + 1) as u32;
            b.triangle(a, d, a + 1);
            b.triangle(a + 1, d, d + 1);
        }
    }
    Ok(b)
}
fn cap(b: &mut Builder, radius: f64, y: f64, segments: u32, sign: f64) {
    let center = b.vertex([0., y, 0.], [0., sign, 0.], [0.5, 0.5]);
    let start = b.p.len() as u32;
    for i in 0..=segments {
        let t = periodic_angle(i as usize, segments as usize);
        b.vertex(
            [radius * t.cos(), y, radius * t.sin()],
            [0., sign, 0.],
            [(t.cos() + 1.) / 2., (t.sin() + 1.) / 2.],
        );
    }
    for i in 0..segments {
        b.triangle(center, start + i, start + i + 1)
    }
}
#[allow(clippy::too_many_arguments)]
fn frustum(
    bottom: f64,
    top: f64,
    height: f64,
    n: u32,
    h: u32,
    bottom_cap: bool,
    top_cap: bool,
    normal: NormalMode,
    uv: [f64; 2],
    fingerprint: BlobId,
    cancelled: &dyn Fn() -> bool,
) -> Result<GeneratedMesh, ParametricError> {
    let triangles = n as usize
        * (2 * h as usize - usize::from(bottom == 0.) - usize::from(top == 0.))
        + n as usize * (usize::from(bottom_cap && bottom > 0.) + usize::from(top_cap && top > 0.));
    let vertices = (n as usize + 1) * (h as usize + 1)
        + (n as usize + 2)
            * (usize::from(bottom_cap && bottom > 0.) + usize::from(top_cap && top > 0.));
    budget(
        if normal == NormalMode::Flat {
            triangles * 3
        } else {
            vertices
        },
        triangles,
    )?;
    let mut b = Builder::new(vertices, triangles, uv, cancelled)?;
    for j in 0..=h {
        check_cancel(cancelled)?;
        let t = j as f64 / h as f64;
        let r = (1. - t) * bottom + t * top;
        for i in 0..=n {
            let a = periodic_angle(i as usize, n as usize);
            let normal = norm([a.cos(), (bottom - top) / height, a.sin()])?;
            b.vertex(
                [r * a.cos(), height * (t - 0.5), r * a.sin()],
                normal,
                [i as f64 / n as f64, t],
            );
        }
    }
    for j in 0..h {
        check_cancel(cancelled)?;
        for i in 0..n {
            let a = j * (n + 1) + i;
            let d = a + n + 1;
            if !(j == 0 && bottom == 0.) {
                b.triangle(a, a + 1, d)
            }
            if !(j == h - 1 && top == 0.) {
                b.triangle(a + 1, d + 1, d)
            }
        }
    }
    if bottom_cap && bottom > 0. {
        cap(&mut b, bottom, -height / 2., n, -1.)
    }
    if top_cap && top > 0. {
        cap(&mut b, top, height / 2., n, 1.)
    }
    b.finish(normal == NormalMode::Flat, fingerprint)
}
pub fn sample_curve(curve: &ParametricCurve) -> Result<Vec<[f64; 3]>, ParametricError> {
    sample_curve_with_cancel(curve, &|| false)
}
pub fn sample_curve_with_cancel(
    curve: &ParametricCurve,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<[f64; 3]>, ParametricError> {
    check_cancel(cancelled)?;
    use math::geometry::curve::{
        cubic_bezier_f64, rational_bspline_f64_validated, validate_rational_bspline_f64,
    };
    curve.validate_metadata()?;
    let mut points = Vec::with_capacity(curve.sampled_segment_count()? + 1);
    match curve {
        ParametricCurve::Bezier(v) => {
            // Temporary mathematical control values carry no author or vertex identity.
            let controls: Vec<[[f64; 3]; 4]> = match &v.shape {
                BezierShape::Free {
                    points: anchors,
                    closed,
                } => {
                    let count = anchors.len() - usize::from(!*closed);
                    (0..count)
                        .map(|i| {
                            let a = &anchors[i];
                            let b = &anchors[(i + 1) % anchors.len()];
                            [
                                a.position,
                                add(a.position, a.handle_right),
                                add(b.position, b.handle_left),
                                b.position,
                            ]
                        })
                        .collect()
                }
                BezierShape::Circle { radius } => {
                    let r = *radius;
                    let k = 4. * (2f64.sqrt() - 1.) / 3. * r;
                    let p = [[r, 0., 0.], [0., 0., r], [-r, 0., 0.], [0., 0., -r]];
                    let t = [[0., 0., k], [-k, 0., 0.], [0., 0., -k], [k, 0., 0.]];
                    (0..4)
                        .map(|i| {
                            [
                                p[i],
                                add(p[i], t[i]),
                                sub(p[(i + 1) % 4], t[(i + 1) % 4]),
                                p[(i + 1) % 4],
                            ]
                        })
                        .collect()
                }
            };
            let samples = v.samples_per_segment as usize;
            for (i, control) in controls.into_iter().enumerate() {
                check_cancel(cancelled)?;
                for j in 0..=samples {
                    check_cancel(cancelled)?;
                    if i > 0 && j == 0 {
                        continue;
                    }
                    points.push(
                        cubic_bezier_f64(control, j as f64 / samples as f64)
                            .map_err(|_| ParametricError::Degenerate("bezier evaluation"))?,
                    );
                }
            }
        }
        ParametricCurve::Nurbs(v) => {
            let (positions, weights, degree, knots) = match &v.shape {
                NurbsShape::Circle { radius } => {
                    let r = *radius;
                    (
                        vec![
                            [r, 0., 0.],
                            [r, 0., r],
                            [0., 0., r],
                            [-r, 0., r],
                            [-r, 0., 0.],
                            [-r, 0., -r],
                            [0., 0., -r],
                            [r, 0., -r],
                            [r, 0., 0.],
                        ],
                        vec![
                            1.,
                            std::f64::consts::FRAC_1_SQRT_2,
                            1.,
                            std::f64::consts::FRAC_1_SQRT_2,
                            1.,
                            std::f64::consts::FRAC_1_SQRT_2,
                            1.,
                            std::f64::consts::FRAC_1_SQRT_2,
                            1.,
                        ],
                        2,
                        vec![0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.],
                    )
                }
                NurbsShape::Free {
                    points,
                    control_sequence,
                    degree,
                    knots,
                    ..
                } => {
                    let p: std::collections::BTreeMap<_, _> =
                        points.iter().map(|p| (p.id, p)).collect();
                    (
                        control_sequence.iter().map(|id| p[id].position).collect(),
                        control_sequence.iter().map(|id| p[id].weight).collect(),
                        *degree as usize,
                        knots.clone(),
                    )
                }
            };
            validate_rational_bspline_f64(&positions, &weights, degree, &knots)
                .map_err(|_| ParametricError::Invalid("nurbs evaluation"))?;
            for span in degree..positions.len() {
                check_cancel(cancelled)?;
                let start = knots[span];
                let end = knots[span + 1];
                if start == end {
                    continue;
                }
                for j in 0..=v.samples_per_segment {
                    check_cancel(cancelled)?;
                    if !points.is_empty() && j == 0 {
                        continue;
                    }
                    let t = start + (end - start) * j as f64 / v.samples_per_segment as f64;
                    points.push(
                        rational_bspline_f64_validated(&positions, &weights, degree, &knots, t)
                            .map_err(|_| ParametricError::Degenerate("rational evaluation"))?,
                    );
                }
            }
        }
    }
    if curve.is_closed() {
        points.pop();
    }
    if points.len() < 2 || points.len() > MAX_CURVE_SEGMENTS + 1 {
        return Err(ParametricError::Budget);
    }
    if points.iter().flatten().any(|v| !v.is_finite()) {
        return Err(ParametricError::Degenerate("curve positions"));
    }
    Ok(points)
}
pub fn generate_curve(curve: &ParametricCurve) -> Result<GeneratedCurve, ParametricError> {
    generate_curve_with_cancel(curve, &|| false)
}
pub fn generate_curve_with_cancel(
    curve: &ParametricCurve,
    cancelled: &dyn Fn() -> bool,
) -> Result<GeneratedCurve, ParametricError> {
    let points = sample_curve_with_cancel(curve, cancelled)?;
    let fingerprint = fingerprint_curve(curve)?;
    let closed = curve.is_closed();
    let bounds = bounds(points.iter().copied())?;
    match curve.output() {
        CurveOutput::Line {
            width_pixels,
            color_linear,
        } => Ok(GeneratedCurve::Line(GeneratedLine {
            points,
            closed,
            width_pixels: *width_pixels,
            color_linear: *color_linear,
            bounds,
            fingerprint,
        })),
        CurveOutput::Tube {
            radius,
            radial_segments,
            cap_ends,
        } => tube(
            &points,
            closed,
            *radius,
            *radial_segments,
            *cap_ends,
            fingerprint,
            cancelled,
        )
        .map(GeneratedCurve::Tube),
    }
}
fn tube(
    points: &[[f64; 3]],
    closed: bool,
    radius: f64,
    radial_segments: u32,
    cap_ends: bool,
    fingerprint: BlobId,
    cancelled: &dyn Fn() -> bool,
) -> Result<GeneratedMesh, ParametricError> {
    let count = points.len();
    let n = radial_segments as usize;
    let spans = if closed { count } else { count - 1 };
    let caps = usize::from(!closed && cap_ends) * 2;
    let mut b = Builder::new(
        (count + usize::from(closed)) * (n + 1) + caps * (n + 2),
        spans * n * 2 + caps * n,
        [1., 1.],
        cancelled,
    )?;
    let mut tangents = Vec::with_capacity(count);
    let mut distances = vec![0.; count + usize::from(closed)];
    for i in 0..count {
        check_cancel(cancelled)?;
        let before = if i == 0 {
            if closed { points[count - 1] } else { points[0] }
        } else {
            points[i - 1]
        };
        let after = if i == count - 1 {
            if closed { points[0] } else { points[count - 1] }
        } else {
            points[i + 1]
        };
        if (i > 0 && dot(sub(points[i], before), sub(points[i], before)) <= 1e-24)
            || (i < count - 1 && dot(sub(after, points[i]), sub(after, points[i])) <= 1e-24)
        {
            return Err(ParametricError::Degenerate("tube repeated samples"));
        }
        if i > 0 && i < count - 1 {
            let a = norm(sub(points[i], before))?;
            let c = norm(sub(after, points[i]))?;
            if dot(a, c) < -0.999999 {
                return Err(ParametricError::Degenerate("tube reversal"));
            }
        }
        tangents.push(
            norm(sub(after, before)).map_err(|_| ParametricError::Degenerate("tube tangent"))?,
        );
        if i > 0 {
            distances[i] = distances[i - 1]
                + dot(sub(points[i], points[i - 1]), sub(points[i], points[i - 1])).sqrt();
        }
    }
    if closed {
        distances[count] = distances[count - 1]
            + dot(
                sub(points[0], points[count - 1]),
                sub(points[0], points[count - 1]),
            )
            .sqrt();
    }
    let total = *distances.last().unwrap();
    if total <= 1e-12 {
        return Err(ParametricError::Degenerate("tube zero length"));
    }
    let first = tangents[0];
    let axis = if first[1].abs() < 0.9 {
        [0., 1., 0.]
    } else {
        [1., 0., 0.]
    };
    let mut normals = vec![norm(cross(first, axis))?];
    for i in 1..count {
        check_cancel(cancelled)?;
        normals.push(transport(normals[i - 1], tangents[i - 1], tangents[i])?)
    }
    if closed {
        let seam = transport(normals[count - 1], tangents[count - 1], first)?;
        let angle = dot(first, cross(seam, normals[0])).atan2(dot(seam, normals[0]));
        for i in 1..count {
            check_cancel(cancelled)?;
            normals[i] = rotate(normals[i], tangents[i], angle * distances[i] / total);
        }
    }
    for (i, distance) in distances.iter().enumerate().take(spans + 1) {
        check_cancel(cancelled)?;
        let q = i % count;
        let binormal = norm(cross(tangents[q], normals[q]))?;
        for j in 0..=n {
            check_cancel(cancelled)?;
            let a = periodic_angle(j, n);
            let normal = add(scale(normals[q], a.cos()), scale(binormal, a.sin()));
            b.vertex(
                add(points[q], scale(normal, radius)),
                normal,
                [j as f64 / n as f64, distance / total],
            );
        }
    }
    for i in 0..spans {
        check_cancel(cancelled)?;
        for j in 0..n {
            check_cancel(cancelled)?;
            let a = (i * (n + 1) + j) as u32;
            let d = a + (n + 1) as u32;
            b.triangle(a, a + 1, d);
            b.triangle(a + 1, d + 1, d)
        }
    }
    if caps > 0 {
        for (i, sign) in [(0, -1.), (count - 1, 1.)] {
            let center = b.vertex(points[i], scale(tangents[i], sign), [0.5, 0.5]);
            let start = b.p.len() as u32;
            let binormal = norm(cross(tangents[i], normals[i]))?;
            for j in 0..=n {
                check_cancel(cancelled)?;
                let a = periodic_angle(j, n);
                let normal = add(scale(normals[i], a.cos()), scale(binormal, a.sin()));
                b.vertex(
                    add(points[i], scale(normal, radius)),
                    scale(tangents[i], sign),
                    [(a.cos() + 1.) / 2., (a.sin() + 1.) / 2.],
                );
            }
            for j in 0..n {
                check_cancel(cancelled)?;
                b.triangle(center, start + j as u32, start + j as u32 + 1)
            }
        }
    }
    b.finish(false, fingerprint)
}
fn rotate(v: [f64; 3], axis: [f64; 3], angle: f64) -> [f64; 3] {
    add(
        add(scale(v, angle.cos()), scale(cross(axis, v), angle.sin())),
        scale(axis, dot(axis, v) * (1. - angle.cos())),
    )
}
fn transport(n: [f64; 3], a: [f64; 3], b: [f64; 3]) -> Result<[f64; 3], ParametricError> {
    let cos = dot(a, b).clamp(-1., 1.);
    if cos < -0.999999 {
        return Err(ParametricError::Degenerate("tube reversed tangent"));
    }
    let axis = cross(a, b);
    let s = dot(axis, axis).sqrt();
    let next = if s < 1e-12 {
        n
    } else {
        rotate(n, scale(axis, 1. / s), s.atan2(cos))
    };
    norm(sub(next, scale(b, dot(next, b))))
}

fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), ParametricError> {
    if cancelled() {
        Err(ParametricError::Cancelled)
    } else {
        Ok(())
    }
}

fn canonicalize_zero(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Number(n) if n.as_f64() == Some(0.) => *value = serde_json::json!(0),
        serde_json::Value::Array(a) => {
            for v in a {
                canonicalize_zero(v);
            }
        }
        serde_json::Value::Object(o) => {
            for v in o.values_mut() {
                canonicalize_zero(v);
            }
        }
        _ => {}
    }
}

fn periodic_angle(index: usize, count: usize) -> f64 {
    if index == count {
        0.
    } else {
        TAU * index as f64 / count as f64
    }
}
