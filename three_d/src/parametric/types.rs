//! Explicit, versioned author parameters. Derived vertices never own persistent IDs.
use crate::{asset::AssetRef, document::SceneComponentKind};
use cell_id::{IdGenerator, IdGeneratorExt};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub const PARAMETRIC_GENERATOR_VERSION: u32 = 1;
pub const MAX_GENERATED_VERTICES: usize = 300_000;
pub const MAX_GENERATED_TRIANGLES: usize = 600_000;
pub const MAX_GENERATED_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_CURVE_POINTS: usize = 256;
pub const MAX_CURVE_SEGMENTS: usize = 16_384;
pub const MAX_NURBS_WORK: u64 = 2_000_000;
cell_id::define_id!(pub struct CurvePointId("curvepoint"));
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParametricError {
    #[error("unsupported parametric generator version")]
    Version,
    #[error("invalid parametric parameter: {0}")]
    Invalid(&'static str),
    #[error("parametric geometry budget exceeded")]
    Budget,
    #[error("parametric geometry is degenerate: {0}")]
    Degenerate(&'static str),
    #[error("invalid curve point identity")]
    PointIdentity,
    #[error("parametric generation cancelled")]
    Cancelled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalMode {
    Flat,
    Smooth,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParametricSurface {
    pub material: Option<AssetRef>,
    pub cast_shadows: bool,
    pub receive_shadows: bool,
}
impl Default for ParametricSurface {
    fn default() -> Self {
        Self {
            material: None,
            cast_shadows: true,
            receive_shadows: true,
        }
    }
}
macro_rules! mesh_type {
 ($name:ident {$($field:ident:$ty:ty=$val:expr),*})=>{
 #[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
 #[serde(deny_unknown_fields)]
 pub struct $name { pub generator_version:u32,$(pub $field:$ty,)*pub uv_scale:[f64;2],pub surface:ParametricSurface }
 impl Default for $name {fn default()->Self{Self{generator_version:PARAMETRIC_GENERATOR_VERSION,$($field:$val,)*uv_scale:[1.,1.],surface:ParametricSurface::default()}}}
 };
}
mesh_type!(PlaneMesh {
    length: f64 = 2.,
    width: f64 = 2.
});
mesh_type!(CubeMesh {
    length: f64 = 2.,
    width: f64 = 2.,
    height: f64 = 2.
});
mesh_type!(CircleMesh {
    radius: f64 = 1.,
    segments: u32 = 32
});
mesh_type!(UvSphereMesh {
    radius: f64 = 1.,
    longitude_segments: u32 = 32,
    latitude_segments: u32 = 16,
    normal_mode: NormalMode = NormalMode::Smooth
});
mesh_type!(CylinderMesh {
    radius: f64 = 1.,
    height: f64 = 2.,
    radial_segments: u32 = 32,
    height_segments: u32 = 1,
    cap_top: bool = true,
    cap_bottom: bool = true,
    normal_mode: NormalMode = NormalMode::Smooth
});
mesh_type!(ConeMesh {
    bottom_radius: f64 = 1.,
    top_radius: f64 = 0.,
    height: f64 = 2.,
    radial_segments: u32 = 32,
    height_segments: u32 = 1,
    cap_top: bool = true,
    cap_bottom: bool = true,
    normal_mode: NormalMode = NormalMode::Smooth
});
mesh_type!(TorusMesh {
    major_radius: f64 = 1.,
    minor_radius: f64 = 0.25,
    major_segments: u32 = 48,
    minor_segments: u32 = 16,
    normal_mode: NormalMode = NormalMode::Smooth
});
mesh_type!(GridMesh {
    length: f64 = 10.,
    width: f64 = 10.,
    x_segments: u32 = 10,
    z_segments: u32 = 10
});
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParametricMeshKind {
    Plane,
    Cube,
    Circle,
    UvSphere,
    Cylinder,
    Cone,
    Torus,
    Grid,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "parameters",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ParametricMesh {
    Plane(PlaneMesh),
    Cube(CubeMesh),
    Circle(CircleMesh),
    UvSphere(UvSphereMesh),
    Cylinder(CylinderMesh),
    Cone(ConeMesh),
    Torus(TorusMesh),
    Grid(GridMesh),
}
impl ParametricMeshKind {
    pub const ALL: [Self; 8] = [
        Self::Plane,
        Self::Cube,
        Self::Circle,
        Self::UvSphere,
        Self::Cylinder,
        Self::Cone,
        Self::Torus,
        Self::Grid,
    ];
    pub fn default_mesh(self) -> ParametricMesh {
        match self {
            Self::Plane => ParametricMesh::Plane(Default::default()),
            Self::Cube => ParametricMesh::Cube(Default::default()),
            Self::Circle => ParametricMesh::Circle(Default::default()),
            Self::UvSphere => ParametricMesh::UvSphere(Default::default()),
            Self::Cylinder => ParametricMesh::Cylinder(Default::default()),
            Self::Cone => ParametricMesh::Cone(Default::default()),
            Self::Torus => ParametricMesh::Torus(Default::default()),
            Self::Grid => ParametricMesh::Grid(Default::default()),
        }
    }
}
impl ParametricMesh {
    pub fn kind(&self) -> ParametricMeshKind {
        match self {
            Self::Plane(_) => ParametricMeshKind::Plane,
            Self::Cube(_) => ParametricMeshKind::Cube,
            Self::Circle(_) => ParametricMeshKind::Circle,
            Self::UvSphere(_) => ParametricMeshKind::UvSphere,
            Self::Cylinder(_) => ParametricMeshKind::Cylinder,
            Self::Cone(_) => ParametricMeshKind::Cone,
            Self::Torus(_) => ParametricMeshKind::Torus,
            Self::Grid(_) => ParametricMeshKind::Grid,
        }
    }
    pub fn surface(&self) -> &ParametricSurface {
        match self {
            Self::Plane(v) => &v.surface,
            Self::Cube(v) => &v.surface,
            Self::Circle(v) => &v.surface,
            Self::UvSphere(v) => &v.surface,
            Self::Cylinder(v) => &v.surface,
            Self::Cone(v) => &v.surface,
            Self::Torus(v) => &v.surface,
            Self::Grid(v) => &v.surface,
        }
    }
    pub fn surface_mut(&mut self) -> &mut ParametricSurface {
        match self {
            Self::Plane(v) => &mut v.surface,
            Self::Cube(v) => &mut v.surface,
            Self::Circle(v) => &mut v.surface,
            Self::UvSphere(v) => &mut v.surface,
            Self::Cylinder(v) => &mut v.surface,
            Self::Cone(v) => &mut v.surface,
            Self::Torus(v) => &mut v.surface,
            Self::Grid(v) => &mut v.surface,
        }
    }
    pub fn into_component(self) -> SceneComponentKind {
        match self {
            Self::Plane(v) => SceneComponentKind::PlaneMesh(v),
            Self::Cube(v) => SceneComponentKind::CubeMesh(v),
            Self::Circle(v) => SceneComponentKind::CircleMesh(v),
            Self::UvSphere(v) => SceneComponentKind::UvSphereMesh(v),
            Self::Cylinder(v) => SceneComponentKind::CylinderMesh(v),
            Self::Cone(v) => SceneComponentKind::ConeMesh(v),
            Self::Torus(v) => SceneComponentKind::TorusMesh(v),
            Self::Grid(v) => SceneComponentKind::GridMesh(v),
        }
    }
    pub fn from_component(v: &SceneComponentKind) -> Option<Self> {
        Some(match v {
            SceneComponentKind::PlaneMesh(v) => Self::Plane(v.clone()),
            SceneComponentKind::CubeMesh(v) => Self::Cube(v.clone()),
            SceneComponentKind::CircleMesh(v) => Self::Circle(v.clone()),
            SceneComponentKind::UvSphereMesh(v) => Self::UvSphere(v.clone()),
            SceneComponentKind::CylinderMesh(v) => Self::Cylinder(v.clone()),
            SceneComponentKind::ConeMesh(v) => Self::Cone(v.clone()),
            SceneComponentKind::TorusMesh(v) => Self::Torus(v.clone()),
            SceneComponentKind::GridMesh(v) => Self::Grid(v.clone()),
            _ => return None,
        })
    }
}
/// Blender `Curve.flag` 2D/3D 维度模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveDimensions {
    D2,
    #[default]
    D3,
}

/// Blender `Nurb.type` 样条类型（`CU_POLY` / `CU_BEZIER` / `CU_NURBS`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplineType {
    Poly,
    Bezier,
    Nurbs,
}

/// Blender `BezTriple.h1` / `h2` 独立手柄类型（`HD_FREE` / `HD_AUTO` / `HD_VECT` / `HD_ALIGN`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandleType {
    Free,
    Auto,
    Vector,
    #[default]
    Aligned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandleSide {
    Left,
    Right,
}

/// Blender `struct BezTriple`：锚点与左右手柄均存局部绝对坐标，左右手柄类型独立。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BezTriple {
    pub id: CurvePointId,
    /// `vec[1]`：控制点局部坐标。
    pub co: [f64; 3],
    /// `vec[0]`：左手柄局部绝对坐标。
    pub handle_left: [f64; 3],
    /// `vec[2]`：右手柄局部绝对坐标。
    pub handle_right: [f64; 3],
    /// `h1`：左手柄类型。
    pub handle_left_type: HandleType,
    /// `h2`：右手柄类型。
    pub handle_right_type: HandleType,
    /// 控制点倾斜角（弧度，`Ctrl+T` 调整）。
    pub tilt: f64,
    /// 控制点半径倍率（默认 `1.0`，`Alt+S` 调整）。
    pub radius: f64,
    /// 柔体/目标权重（默认 `1.0`）。
    pub weight: f64,
}

impl BezTriple {
    pub fn new(id: CurvePointId, co: [f64; 3], handle_left: [f64; 3], handle_right: [f64; 3]) -> Self {
        Self {
            id,
            co,
            handle_left,
            handle_right,
            handle_left_type: HandleType::Aligned,
            handle_right_type: HandleType::Aligned,
            tilt: 0.0,
            radius: 1.0,
            weight: 1.0,
        }
    }
}

/// Blender `struct BPoint`：NURBS / Poly 控制点，`co = [x, y, z, w]`。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BPoint {
    pub id: CurvePointId,
    /// `vec[4]`：`[x, y, z, w]`，其中 `w` 为 NURBS 有理权重。
    pub co: [f64; 4],
    /// 控制点倾斜角（弧度，`Ctrl+T` 调整）。
    pub tilt: f64,
    /// 控制点半径倍率（默认 `1.0`，`Alt+S` 调整）。
    pub radius: f64,
    /// 柔体/目标权重（默认 `1.0`）。
    pub weight: f64,
}

impl BPoint {
    pub fn new(id: CurvePointId, xyz: [f64; 3], w: f64) -> Self {
        Self {
            id,
            co: [xyz[0], xyz[1], xyz[2], w],
            tilt: 0.0,
            radius: 1.0,
            weight: 1.0,
        }
    }

    pub fn xyz(&self) -> [f64; 3] {
        [self.co[0], self.co[1], self.co[2]]
    }

    pub fn set_xyz(&mut self, xyz: [f64; 3]) {
        self.co[0] = xyz[0];
        self.co[1] = xyz[1];
        self.co[2] = xyz[2];
    }
}

/// Blender `struct Nurb`：单条样条，可为 Poly、Bezier 或 NURBS。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spline {
    pub spline_type: SplineType,
    /// `CU_NURB_CYCLIC`：是否首尾闭合。
    pub use_cyclic_u: bool,
    /// `CU_NURB_ENDPOINT`：NURBS 是否钳制贴合首尾端点（Path 默认开启）。
    pub use_endpoint_u: bool,
    /// `CU_NURB_BEZIER`：NURBS 类贝塞尔节点向量（精确有理圆默认开启）。
    pub use_bezier_u: bool,
    /// NURBS 阶数（`order = degree + 1`，范围 `2..=6`）。
    pub order_u: u32,
    /// 每段采样细分（默认 `12`）。
    pub resolution_u: u32,
    /// `spline_type == SplineType::Bezier` 时使用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bezier_points: Vec<BezTriple>,
    /// `spline_type == SplineType::Nurbs | SplineType::Poly` 时使用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<BPoint>,
}

impl Spline {
    pub fn point_count(&self) -> usize {
        match self.spline_type {
            SplineType::Bezier => self.bezier_points.len(),
            SplineType::Nurbs | SplineType::Poly => self.points.len(),
        }
    }

    pub fn point_ids(&self) -> Vec<CurvePointId> {
        match self.spline_type {
            SplineType::Bezier => self.bezier_points.iter().map(|p| p.id).collect(),
            SplineType::Nurbs | SplineType::Poly => self.points.iter().map(|p| p.id).collect(),
        }
    }

    pub fn effective_order_u(&self) -> u32 {
        let count = self.point_count().max(2) as u32;
        self.order_u.clamp(2, count.min(6))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "output", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveOutput {
    Line {
        width_pixels: f64,
        color_linear: [f64; 3],
    },
    Tube {
        radius: f64,
        radial_segments: u32,
        cap_ends: bool,
    },
}
impl Default for CurveOutput {
    fn default() -> Self {
        Self::Line {
            width_pixels: 1.5,
            color_linear: [0.5; 3],
        }
    }
}

/// Blender `struct Curve`：统一曲线组件，支持多样条（Poly / Bezier / NURBS）、路径动画与管状/线框输出。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub dimensions: CurveDimensions,
    /// 默认预览细分（Blender `resolu = 12`）。
    pub resolution_u: u32,
    /// 是否启用路径动画（Blender `CU_PATH`，Path 预设默认开启）。
    pub use_path: bool,
    /// 路径动画帧数（Blender `pathlen = 100`）。
    pub path_duration: u32,
    /// 路径求值时间（Blender `ctime`）。
    pub eval_time: f64,
    /// `ListBase nurb`：曲线包含的所有样条。
    pub splines: Vec<Spline>,
    pub output: CurveOutput,
    pub surface: ParametricSurface,
}

pub type ParametricCurve = Curve;

/// Blender `Shift+A -> Curve` 五种标准预设。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurvePreset {
    BezierCurve,
    BezierCircle,
    NurbsCurve,
    NurbsCircle,
    Path,
}

impl CurvePreset {
    pub const ALL: [Self; 5] = [
        Self::BezierCurve,
        Self::BezierCircle,
        Self::NurbsCurve,
        Self::NurbsCircle,
        Self::Path,
    ];

    pub fn default_curve<G: IdGenerator>(self, ids: &mut G) -> Curve {
        match self {
            Self::BezierCurve => {
                // Blender default Bézier curve (mapped to XZ ground plane).
                let spline = Spline {
                    spline_type: SplineType::Bezier,
                    use_cyclic_u: false,
                    use_endpoint_u: false,
                    use_bezier_u: false,
                    order_u: 4,
                    resolution_u: 12,
                    bezier_points: vec![
                        BezTriple::new(
                            ids.generate(),
                            [-1.0, 0.0, 0.0],
                            [-1.5, 0.0, 0.5],
                            [-0.5, 0.0, -0.5],
                        ),
                        BezTriple::new(
                            ids.generate(),
                            [1.0, 0.0, 0.0],
                            [0.0, 0.0, 0.0],
                            [2.0, 0.0, 0.0],
                        ),
                    ],
                    points: Vec::new(),
                };
                Curve {
                    dimensions: CurveDimensions::D3,
                    resolution_u: 12,
                    use_path: false,
                    path_duration: 100,
                    eval_time: 0.0,
                    splines: vec![spline],
                    output: Default::default(),
                    surface: Default::default(),
                }
            }
            Self::BezierCircle => {
                // Blender default Bézier Circle (4 points, cyclic, radius 1).
                let k = 4.0 * (2.0_f64.sqrt() - 1.0) / 3.0;
                let anchors = [
                    [1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [-1.0, 0.0, 0.0],
                    [0.0, 0.0, -1.0],
                ];
                let tangents = [
                    [0.0, 0.0, k],
                    [-k, 0.0, 0.0],
                    [0.0, 0.0, -k],
                    [k, 0.0, 0.0],
                ];
                let bezier_points = anchors
                    .into_iter()
                    .zip(tangents)
                    .map(|(co, t)| {
                        BezTriple::new(
                            ids.generate(),
                            co,
                            [co[0] - t[0], co[1] - t[1], co[2] - t[2]],
                            [co[0] + t[0], co[1] + t[1], co[2] + t[2]],
                        )
                    })
                    .collect();
                Curve {
                    dimensions: CurveDimensions::D3,
                    resolution_u: 12,
                    use_path: false,
                    path_duration: 100,
                    eval_time: 0.0,
                    splines: vec![Spline {
                        spline_type: SplineType::Bezier,
                        use_cyclic_u: true,
                        use_endpoint_u: false,
                        use_bezier_u: false,
                        order_u: 4,
                        resolution_u: 12,
                        bezier_points,
                        points: Vec::new(),
                    }],
                    output: Default::default(),
                    surface: Default::default(),
                }
            }
            Self::NurbsCurve => {
                // Blender default NURBS Curve (4 points, order 4, open).
                let points = [
                    [-1.5, 0.0, 0.0],
                    [-1.0, 0.0, -1.0],
                    [0.0, 0.0, -1.0],
                    [0.0, 0.0, 0.0],
                ]
                .into_iter()
                .map(|p| BPoint::new(ids.generate(), p, 1.0))
                .collect();
                Curve {
                    dimensions: CurveDimensions::D3,
                    resolution_u: 12,
                    use_path: false,
                    path_duration: 100,
                    eval_time: 0.0,
                    splines: vec![Spline {
                        spline_type: SplineType::Nurbs,
                        use_cyclic_u: false,
                        use_endpoint_u: false,
                        use_bezier_u: false,
                        order_u: 4,
                        resolution_u: 12,
                        bezier_points: Vec::new(),
                        points,
                    }],
                    output: Default::default(),
                    surface: Default::default(),
                }
            }
            Self::NurbsCircle => {
                // Blender NURBS Circle (8 rational control points, cyclic, order 3, bezier knots -> exact circle).
                let w = std::f64::consts::FRAC_1_SQRT_2;
                let pts = [
                    ([1.0, 0.0, 0.0], 1.0),
                    ([1.0, 0.0, 1.0], w),
                    ([0.0, 0.0, 1.0], 1.0),
                    ([-1.0, 0.0, 1.0], w),
                    ([-1.0, 0.0, 0.0], 1.0),
                    ([-1.0, 0.0, -1.0], w),
                    ([0.0, 0.0, -1.0], 1.0),
                    ([1.0, 0.0, -1.0], w),
                ]
                .into_iter()
                .map(|(p, weight)| BPoint::new(ids.generate(), p, weight))
                .collect();
                Curve {
                    dimensions: CurveDimensions::D3,
                    resolution_u: 12,
                    use_path: false,
                    path_duration: 100,
                    eval_time: 0.0,
                    splines: vec![Spline {
                        spline_type: SplineType::Nurbs,
                        use_cyclic_u: true,
                        use_endpoint_u: false,
                        use_bezier_u: true,
                        order_u: 3,
                        resolution_u: 12,
                        bezier_points: Vec::new(),
                        points: pts,
                    }],
                    output: Default::default(),
                    surface: Default::default(),
                }
            }
            Self::Path => {
                // Blender default NURBS Path: 5 collinear points [-2..2], order 5, use_endpoint_u = true, use_path = true.
                let points = [
                    [-2.0, 0.0, 0.0],
                    [-1.0, 0.0, 0.0],
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [2.0, 0.0, 0.0],
                ]
                .into_iter()
                .map(|p| BPoint::new(ids.generate(), p, 1.0))
                .collect();
                Curve {
                    dimensions: CurveDimensions::D3,
                    resolution_u: 12,
                    use_path: true,
                    path_duration: 100,
                    eval_time: 0.0,
                    splines: vec![Spline {
                        spline_type: SplineType::Nurbs,
                        use_cyclic_u: false,
                        use_endpoint_u: true,
                        use_bezier_u: false,
                        order_u: 5,
                        resolution_u: 12,
                        bezier_points: Vec::new(),
                        points,
                    }],
                    output: Default::default(),
                    surface: Default::default(),
                }
            }
        }
    }
}

impl Curve {
    pub fn into_component(self) -> SceneComponentKind {
        SceneComponentKind::Curve(self)
    }

    pub fn from_component(v: &SceneComponentKind) -> Option<Self> {
        match v {
            SceneComponentKind::Curve(curve) => Some(curve.clone()),
            _ => None,
        }
    }

    pub fn output(&self) -> &CurveOutput {
        &self.output
    }

    pub fn output_mut(&mut self) -> &mut CurveOutput {
        &mut self.output
    }

    pub fn surface(&self) -> &ParametricSurface {
        &self.surface
    }

    pub fn surface_mut(&mut self) -> &mut ParametricSurface {
        &mut self.surface
    }

    pub fn is_closed(&self) -> bool {
        self.splines.first().is_some_and(|s| s.use_cyclic_u)
    }

    pub fn point_ids(&self) -> Vec<CurvePointId> {
        self.splines.iter().flat_map(Spline::point_ids).collect()
    }

    pub fn remap_point_ids<G: IdGenerator>(&mut self, ids: &mut G) {
        let remap: BTreeMap<_, _> = self
            .point_ids()
            .into_iter()
            .map(|old| (old, ids.generate::<CurvePointId>()))
            .collect();
        self.remap_point_ids_with(&remap);
    }

    pub fn remap_point_ids_with(&mut self, remap: &BTreeMap<CurvePointId, CurvePointId>) {
        for spline in &mut self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &mut spline.bezier_points {
                        if let Some(&new_id) = remap.get(&p.id) {
                            p.id = new_id;
                        }
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &mut spline.points {
                        if let Some(&new_id) = remap.get(&p.id) {
                            p.id = new_id;
                        }
                    }
                }
            }
        }
    }
}
