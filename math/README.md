# math：轻量数学、几何与网格工具

`math` crate 为 Cell 提供不依赖渲染后端的 `f32` 数学类型、二维/三维几何、颜色、网格构建和格式转换。公共 API 按“基础类型 → 几何模型 → 算法 → I/O”分层，渲染层只消费结果数据。

## 提供的模块
- `core`：向量、点、尺寸、包围盒、平面、射线、矩阵、四元数、欧拉角与 `Transform3`。
- `shape2d`：矩形 `Rect`、圆、椭圆、圆角矩形等二维几何原语及工具函数。
- `geometry`：线段、曲线、样条、多边形与闭合环。
- `algorithm`：距离、相交、离散化和二维布尔运算。
- `color`：`Color32` 表示未预乘的 RGBA 颜色，`Rgba`/`Hsva`/`HsvaGamma` 提供线性与 HSV
  颜色空间之间的互转工具。
- `stroke`：描述描边宽度、颜色与线帽 (`LineCap::Flat`/`Square`/`Round`)。
- `path`：`PathBuilder` 与 `Path` 支持线段、二次/三次贝塞尔、`Close` 等命令组合；内置弧线离散化。
- `uimesh`：`UiMeshBuilder` 负责根据填充/描边样式生成顶点 (`Vertex`) 与索引，以及文字用的 `GlyphQuad`。
- `mesh3d`：Unity 风格的 `Mesh3d`/`SubMesh`/`Vertex3d` 数据结构，支持材质、纹理以及 OBJ / glTF 序列化。
- `io`：SVG 解析和 UI/3D 网格的 OBJ、glTF 转换。

## 验证

```bash
cargo test -p math
cargo clippy -p math --all-targets -- -D warnings
```

矩阵和线段基础回归使用手算结果及几何性质，不依赖第三方数学库作为测试基准。

二维布尔运算可额外使用 `cargo test -p math --features clipper-calibration` 与 `clipper2` 对照校准。

详细用法见 [Boolean2d 使用说明](docs/boolean2d.md)。

## 快速上手
```rust
use math::{Color32, Rect, Stroke, UiMeshBuilder, Vec2};

let mut builder = UiMeshBuilder::new();
let fill_color = Color32::from_rgb(64, 128, 192);
let stroke = Stroke::new(2.0, Color32::white()).with_line_cap(math::LineCap::Round);

builder.add_rect(
    Rect::from_center_size(Vec2::new(0.0, 0.0), Vec2::new(200.0, 80.0)),
    Some(fill_color),
    Some(stroke),
);

let path = math::PathBuilder::new()
    .move_to(Vec2::new(-50.0, -40.0))
    .quadratic_to(Vec2::new(0.0, 80.0), Vec2::new(50.0, -40.0))
    .close()
    .build();

builder.add_path(&path, Some(Color32::from_rgb(250, 220, 60)), None).unwrap();

let mesh = builder.finish();
// mesh.vertices / mesh.indices / mesh.glyphs 即可提交给渲染层。
```

## 已支持的几何能力
- 矩形、圆与椭圆：可同时生成填充与描边网格；椭圆细分段数可自定义。
- 多边形：针对凸多边形采用三角扇细分；输入顶点允许首尾重复。
- 贝塞尔曲线：通过 `add_quadratic_bezier` / `add_cubic_bezier` 或 `PathBuilder` 中的对应命令生成折线并描边。
- Path：支持线段、二次/三次贝塞尔、`Close` 指令组合；对闭合路径可填充，对任意路径可描边。
- 文字占位：`add_text_quad` 将字形信息存入 `UiMesh::glyphs`，方便后续纹理采样渲染。
- 样式：描边支持线宽和线帽，`Round` 线帽会自动添加半圆帽；`Square` 线帽会延长端点。
- OBJ 导出：`UiMesh::write_obj(path)` 与 `Mesh3d::write_obj(path)` 可将二维/三维网格导出为 Wavefront OBJ，便于快速导入 DCC 或查看器验证结果。
- glTF 导出：`Mesh3d::write_gltf(path)` 会生成 `.gltf` 与配套 `.bin` 缓冲文件，可携带材质、纹理索引等 PBR 信息。

## 实现细节
- 所有浮点运算采用 `f32`，与渲染端的 MVP 变换保持一致。
- 填充针对凸图形执行扇形三角化，后续可替换为更通用的 Earcut/Monotone 分割算法。
- Path 展平返回 `Result`：坐标绝对值不超过 1,000,000、总点数不超过 65,536、细分深度不超过 24；拒绝非有限数值和不收敛输入。SVG 输入限制 1 MiB，单个 SVG 网格超过点数预算或失败会回滚该图形，不移除已绘制图形。
- 贝塞尔细分采用基于误差的自适应步数；`UiMeshBuilder::with_tolerance` 可调节离散化误差。
- Round 线帽与椭圆细分使用 12 段采样，如需更平滑可考虑在外部调节。

## 边界

- `UiMesh` 可携带不依赖资源实现的 `TextureMapping`；拼接前由资源所有者将归一化采样坐标对齐到同一图集版本。
- `math` 不依赖 wgpu、winit、EUI、render 或应用 crate。
- 渲染和 UI 消费数学结果；数学层不感知 GPU 生命周期。
- 所有浮点类型以 `f32` 为当前公共精度，退化输入和自交多边形的限制应由调用方处理。
