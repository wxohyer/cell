# math：Mesh 构建与几何基元

`math` crate 为 Cell 渲染管线提供轻量的几何与网格构建工具，接口设计参考了 [`epaint`](https://github.com/emilk/egui/tree/master/crates/epaint)。该模块聚焦二维场景：将基础图元、路径、文字占位等数据转为可供 GPU 使用的顶点与索引缓冲。

## 提供的模块
- `core`：向量 (`Vec2/Vec3/Vec4`)、点 (`Point2/Point3`)、尺寸、包围盒 (`Aabb`)、平面、射线、矩阵 (`Mat3/Mat4`)、四元数与欧拉角，以及统一的 `Transform3` 变换接口。
- `core::scalar`：提供常用的标量常数（如 `PI`、`TAU`、角度转换因子）与插值、`smoothstep`、`ping_pong` 等高频函数，方便在几何与动画代码中复用。
- `shape2d`：矩形 `Rect`、圆、椭圆、圆角矩形等二维几何原语及工具函数。
- `geometry`：线段等基础曲线类型，便于与 `cgmath` 的空间运算对照测试。
- `color`：`Color32` 表示未预乘的 RGBA 颜色，`Rgba`/`Hsva`/`HsvaGamma` 提供线性与 HSV
  颜色空间之间的互转工具。
- `stroke`：描述描边宽度、颜色与线帽 (`LineCap::Flat`/`Square`/`Round`)。
- `path`：`PathBuilder` 与 `Path` 支持线段、二次/三次贝塞尔、`Close` 等命令组合；内置弧线离散化。
- `uimesh`：`UiMeshBuilder` 负责根据填充/描边样式生成顶点 (`Vertex`) 与索引，以及文字用的 `GlyphQuad`。
- `mesh3d`：Unity 风格的 `Mesh3d`/`SubMesh`/`Vertex3d` 数据结构，支持材质、纹理以及 OBJ / glTF 序列化。
- `algorithm::boolean2d`：原生实现的多边形布尔运算与偏移工具，支持并/交/差、偏移以及矩形裁剪（校准测试可通过 `--features clipper-calibration` 启用 `clipper2` 比对）。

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

builder.add_path(&path, Some(Color32::from_rgb(250, 220, 60)), None);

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
- 贝塞尔细分采用基于曲线长度的自适应步数；`UiMeshBuilder::with_tolerance` 可调节离散化误差。
- Round 线帽与椭圆细分使用 12 段采样，如需更平滑可考虑在外部调节。

## 后续扩展建议
- 引入多边形细分算法以支持凹多边形与自相交路径。
- 在 `GlyphQuad` 中加入字体标识、字形索引等元数据，与文字渲染流水线对接。
- 增加粗略包围盒、面积计算等工具函数，辅助编辑器拾取与布局。
- 与渲染模块约定统一的顶点格式（位置/颜色/UV）并提供二进制缓冲打包函数。

## 数学库完善性评估
- **基础要素齐全**：`core` 模块覆盖常用几何与线性代数类型，新加入的 `core::scalar` 常量与函数填补角度换算、插值与周期包装等常见需求空缺。
- **维度聚焦明确**：库专注于 2D/3D `f32` 精度，若涉及高维或高精度计算需额外模块补充。
- **算法层面可扩展**：现有布尔运算、曲线与网格生成满足常见 UI/渲染需求，但对凹多边形三角化、曲线优化与数值稳定性仍有提升空间。
- **测试覆盖持续增强**：曲线与新添标量工具均配有单元测试，建议未来对极值输入、退化图元及并发场景继续扩展测试案例。
