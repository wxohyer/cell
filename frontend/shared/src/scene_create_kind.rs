//! 视口和层级菜单共用的设备无关场景创建选项。
//! 选项由应用映射为领域命令；本模块不持有作者数据。

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum SceneCreateKind {
    SpatialAudio,
    AmbientAudio,
    MusicAudio,
    NarrationAudio,
    Plane,
    Cube,
    Circle,
    UvSphere,
    Cylinder,
    Cone,
    Torus,
    Grid,
    BezierCurve,
    BezierCircle,
    NurbsCurve,
    NurbsCircle,
    Path,
    Point,
    Sun,
    Spot,
    Area,
    Camera,
    OrbitCamera,
    PlanarMoveCamera,
    FlyCamera,
}

/// 场景创建菜单的静态分组，集中提供标签、图标与可选对象种类。
pub struct SceneCreateGroup {
    pub label: &'static str,
    pub icon: &'static str,
    pub kinds: &'static [SceneCreateKind],
}

impl SceneCreateKind {
    pub const MESH: [Self; 8] = [
        Self::Plane,
        Self::Cube,
        Self::Circle,
        Self::UvSphere,
        Self::Cylinder,
        Self::Cone,
        Self::Torus,
        Self::Grid,
    ];
    pub const CURVE: [Self; 5] = [
        Self::BezierCurve,
        Self::BezierCircle,
        Self::NurbsCurve,
        Self::NurbsCircle,
        Self::Path,
    ];
    pub const LIGHT: [Self; 4] = [Self::Point, Self::Sun, Self::Spot, Self::Area];
    pub const CAMERA: [Self; 4] = [
        Self::Camera,
        Self::OrbitCamera,
        Self::PlanarMoveCamera,
        Self::FlyCamera,
    ];
    pub const AUDIO: [Self; 4] = [
        Self::SpatialAudio,
        Self::AmbientAudio,
        Self::MusicAudio,
        Self::NarrationAudio,
    ];
    pub const ALL: [Self; 25] = [
        Self::SpatialAudio,
        Self::AmbientAudio,
        Self::MusicAudio,
        Self::NarrationAudio,
        Self::Plane,
        Self::Cube,
        Self::Circle,
        Self::UvSphere,
        Self::Cylinder,
        Self::Cone,
        Self::Torus,
        Self::Grid,
        Self::BezierCurve,
        Self::BezierCircle,
        Self::NurbsCurve,
        Self::NurbsCircle,
        Self::Path,
        Self::Point,
        Self::Sun,
        Self::Spot,
        Self::Area,
        Self::Camera,
        Self::OrbitCamera,
        Self::PlanarMoveCamera,
        Self::FlyCamera,
    ];
    pub const GROUPS: [SceneCreateGroup; 5] = [
        SceneCreateGroup {
            label: "添加声音",
            icon: "cell/resources/audio",
            kinds: &Self::AUDIO,
        },
        SceneCreateGroup {
            label: "添加相机",
            icon: "cell/resources/camera",
            kinds: &Self::CAMERA,
        },
        SceneCreateGroup {
            label: "添加网格 Mesh",
            icon: "cell/resources/mesh-parametric",
            kinds: &Self::MESH,
        },
        SceneCreateGroup {
            label: "添加曲线 Curve",
            icon: "cell/resources/curve-bezier",
            kinds: &Self::CURVE,
        },
        SceneCreateGroup {
            label: "添加光源",
            icon: "cell/resources/light",
            kinds: &Self::LIGHT,
        },
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::SpatialAudio => "空间音效",
            Self::AmbientAudio => "环境声音",
            Self::MusicAudio => "背景音乐",
            Self::NarrationAudio => "解说声音",
            Self::Plane => "平面",
            Self::Cube => "方盒",
            Self::Circle => "圆面",
            Self::UvSphere => "UV 球",
            Self::Cylinder => "圆柱",
            Self::Cone => "圆锥",
            Self::Torus => "圆环",
            Self::Grid => "网格",
            Self::BezierCurve => "贝塞尔曲线",
            Self::BezierCircle => "贝塞尔圆",
            Self::NurbsCurve => "NURBS 曲线",
            Self::NurbsCircle => "NURBS 圆",
            Self::Path => "路径 Path",
            Self::Point => "点光源",
            Self::Sun => "太阳光",
            Self::Spot => "聚光灯",
            Self::Area => "面光源",
            Self::Camera => "普通相机",
            Self::OrbitCamera => "轨道相机",
            Self::PlanarMoveCamera => "平面漫游相机",
            Self::FlyCamera => "自由飞行相机",
        }
    }
    pub const fn menu_label(self) -> &'static str {
        match self {
            Self::Plane => "平面 Plane",
            Self::Cube => "方盒 Cube",
            Self::Circle => "圆面 Circle",
            Self::UvSphere => "UV 球 UV Sphere",
            Self::Cylinder => "圆柱 Cylinder",
            Self::Cone => "圆锥 Cone",
            Self::Torus => "圆环 Torus",
            Self::Grid => "网格 Grid",
            Self::Camera => "添加相机",
            _ => self.name(),
        }
    }
    pub const fn command_label(self) -> &'static str {
        match self {
            Self::SpatialAudio => "创建空间音效",
            Self::AmbientAudio => "创建环境声音",
            Self::MusicAudio => "创建背景音乐",
            Self::NarrationAudio => "创建解说声音",
            Self::Plane => "创建平面",
            Self::Cube => "创建方盒",
            Self::Circle => "创建圆面",
            Self::UvSphere => "创建 UV 球",
            Self::Cylinder => "创建圆柱",
            Self::Cone => "创建圆锥",
            Self::Torus => "创建圆环",
            Self::Grid => "创建网格",
            Self::BezierCurve => "创建贝塞尔曲线",
            Self::BezierCircle => "创建贝塞尔圆",
            Self::NurbsCurve => "创建 NURBS 曲线",
            Self::NurbsCircle => "创建 NURBS 圆",
            Self::Path => "创建路径",
            Self::Point => "创建点光源",
            Self::Sun => "创建太阳光",
            Self::Spot => "创建聚光灯",
            Self::Area => "创建面光源",
            Self::Camera => "创建相机",
            Self::OrbitCamera => "创建轨道相机",
            Self::PlanarMoveCamera => "创建平面漫游相机",
            Self::FlyCamera => "创建自由飞行相机",
        }
    }
    pub const fn icon(self) -> &'static str {
        match self {
            Self::SpatialAudio | Self::AmbientAudio | Self::MusicAudio | Self::NarrationAudio => {
                "cell/resources/audio"
            }
            Self::Plane => "cell/resources/mesh-plane",
            Self::Cube => "cell/resources/mesh-box",
            Self::Circle => "cell/resources/mesh-disk",
            Self::UvSphere => "cell/resources/mesh-uv-sphere",
            Self::Cylinder => "cell/resources/mesh-cylinder",
            Self::Cone => "cell/resources/mesh-cone",
            Self::Torus => "cell/resources/mesh-torus",
            Self::Grid => "cell/resources/mesh-grid",
            Self::BezierCurve => "cell/resources/curve-bezier",
            Self::BezierCircle => "cell/resources/curve-bezier-circle",
            Self::NurbsCurve => "cell/resources/curve-nurbs",
            Self::NurbsCircle => "cell/resources/curve-nurbs-circle",
            Self::Path => "cell/resources/curve-nurbs",
            Self::Point => "cell/resources/light-point",
            Self::Sun => "cell/resources/light-sun",
            Self::Spot => "cell/resources/light-spot",
            Self::Area => "cell/resources/light-area",
            Self::Camera => "cell/resources/camera",
            Self::OrbitCamera => "cell/resources/camera-orbit",
            Self::PlanarMoveCamera => "cell/resources/camera-planar",
            Self::FlyCamera => "cell/resources/camera-fly",
        }
    }
}
