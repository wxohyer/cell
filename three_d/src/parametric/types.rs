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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BezierHandleMode {
    Free,
    Aligned,
    Mirrored,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandleSide {
    Left,
    Right,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BezierPoint {
    pub id: CurvePointId,
    pub position: [f64; 3],
    pub handle_left: [f64; 3],
    pub handle_right: [f64; 3],
    pub handle_mode: BezierHandleMode,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum BezierShape {
    Circle {
        radius: f64,
    },
    Free {
        points: Vec<BezierPoint>,
        closed: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NurbsPoint {
    pub id: CurvePointId,
    pub position: [f64; 3],
    pub weight: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum NurbsShape {
    Circle {
        radius: f64,
    },
    Free {
        points: Vec<NurbsPoint>,
        control_sequence: Vec<CurvePointId>,
        degree: u32,
        knots: Vec<f64>,
        closed: bool,
    },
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BezierCurve {
    pub generator_version: u32,
    pub shape: BezierShape,
    pub samples_per_segment: u32,
    pub output: CurveOutput,
    pub surface: ParametricSurface,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NurbsCurve {
    pub generator_version: u32,
    pub shape: NurbsShape,
    pub samples_per_segment: u32,
    pub output: CurveOutput,
    pub surface: ParametricSurface,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurvePreset {
    BezierCurve,
    BezierCircle,
    NurbsCurve,
    NurbsCircle,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "family",
    content = "parameters",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ParametricCurve {
    Bezier(BezierCurve),
    Nurbs(NurbsCurve),
}
impl CurvePreset {
    pub const ALL: [Self; 4] = [
        Self::BezierCurve,
        Self::BezierCircle,
        Self::NurbsCurve,
        Self::NurbsCircle,
    ];
    pub fn default_curve<G: IdGenerator>(self, ids: &mut G) -> ParametricCurve {
        match self {
            Self::BezierCurve => ParametricCurve::Bezier(BezierCurve {
                generator_version: 1,
                shape: BezierShape::Free {
                    points: vec![
                        BezierPoint {
                            id: ids.generate(),
                            position: [-1., 0., 0.],
                            handle_left: [-0.5, 0., -0.75],
                            handle_right: [0.5, 0., 0.75],
                            handle_mode: BezierHandleMode::Free,
                        },
                        BezierPoint {
                            id: ids.generate(),
                            position: [1., 0., 0.],
                            handle_left: [-0.5, 0., -0.75],
                            handle_right: [0.5, 0., 0.75],
                            handle_mode: BezierHandleMode::Free,
                        },
                    ],
                    closed: false,
                },
                samples_per_segment: 24,
                output: Default::default(),
                surface: Default::default(),
            }),
            Self::BezierCircle => ParametricCurve::Bezier(BezierCurve {
                generator_version: 1,
                shape: BezierShape::Circle { radius: 1. },
                samples_per_segment: 16,
                output: Default::default(),
                surface: Default::default(),
            }),
            Self::NurbsCurve => {
                let points: Vec<_> = [
                    [-1., 0., 0.],
                    [-0.5, 0., 0.75],
                    [0.5, 0., -0.75],
                    [1., 0., 0.],
                ]
                .into_iter()
                .map(|position| NurbsPoint {
                    id: ids.generate(),
                    position,
                    weight: 1.,
                })
                .collect();
                let control_sequence = points.iter().map(|p| p.id).collect();
                ParametricCurve::Nurbs(NurbsCurve {
                    generator_version: 1,
                    shape: NurbsShape::Free {
                        points,
                        control_sequence,
                        degree: 3,
                        knots: vec![0., 0., 0., 0., 1., 1., 1., 1.],
                        closed: false,
                    },
                    samples_per_segment: 24,
                    output: Default::default(),
                    surface: Default::default(),
                })
            }
            Self::NurbsCircle => ParametricCurve::Nurbs(NurbsCurve {
                generator_version: 1,
                shape: NurbsShape::Circle { radius: 1. },
                samples_per_segment: 16,
                output: Default::default(),
                surface: Default::default(),
            }),
        }
    }
}
impl ParametricCurve {
    pub fn into_component(self) -> SceneComponentKind {
        match self {
            Self::Bezier(v) => SceneComponentKind::BezierCurve(v),
            Self::Nurbs(v) => SceneComponentKind::NurbsCurve(v),
        }
    }
    pub fn from_component(v: &SceneComponentKind) -> Option<Self> {
        Some(match v {
            SceneComponentKind::BezierCurve(v) => Self::Bezier(v.clone()),
            SceneComponentKind::NurbsCurve(v) => Self::Nurbs(v.clone()),
            _ => return None,
        })
    }
    pub fn output(&self) -> &CurveOutput {
        match self {
            Self::Bezier(v) => &v.output,
            Self::Nurbs(v) => &v.output,
        }
    }
    pub fn output_mut(&mut self) -> &mut CurveOutput {
        match self {
            Self::Bezier(v) => &mut v.output,
            Self::Nurbs(v) => &mut v.output,
        }
    }
    pub fn surface(&self) -> &ParametricSurface {
        match self {
            Self::Bezier(v) => &v.surface,
            Self::Nurbs(v) => &v.surface,
        }
    }
    pub fn surface_mut(&mut self) -> &mut ParametricSurface {
        match self {
            Self::Bezier(v) => &mut v.surface,
            Self::Nurbs(v) => &mut v.surface,
        }
    }
    pub fn is_closed(&self) -> bool {
        match self {
            Self::Bezier(v) => match &v.shape {
                BezierShape::Circle { .. } => true,
                BezierShape::Free { closed, .. } => *closed,
            },
            Self::Nurbs(v) => match &v.shape {
                NurbsShape::Circle { .. } => true,
                NurbsShape::Free { closed, .. } => *closed,
            },
        }
    }
    pub fn point_ids(&self) -> Vec<CurvePointId> {
        match self {
            Self::Bezier(BezierCurve {
                shape: BezierShape::Free { points, .. },
                ..
            }) => points.iter().map(|p| p.id).collect(),
            Self::Nurbs(NurbsCurve {
                shape: NurbsShape::Free { points, .. },
                ..
            }) => points.iter().map(|p| p.id).collect(),
            _ => vec![],
        }
    }
    pub fn remap_point_ids<G: IdGenerator>(&mut self, ids: &mut G) {
        let remap: BTreeMap<_, _> = self
            .point_ids()
            .into_iter()
            .map(|old| (old, ids.generate::<CurvePointId>()))
            .collect();
        match self {
            Self::Bezier(BezierCurve {
                shape: BezierShape::Free { points, .. },
                ..
            }) => {
                for p in points {
                    p.id = remap[&p.id]
                }
            }
            Self::Nurbs(NurbsCurve {
                shape:
                    NurbsShape::Free {
                        points,
                        control_sequence,
                        ..
                    },
                ..
            }) => {
                for p in points {
                    p.id = remap[&p.id]
                }
                for p in control_sequence {
                    *p = remap[p]
                }
            }
            _ => {}
        }
    }
}
