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
- `mesh3d`：Unity 风格的 `Mesh3d`/`SubMesh`/`Vertex3d` 数据结构，支持材质、纹理以及 OBJ / glTF 序列化。
- `io`：3D 网格的 OBJ、glTF 转换。

## 验证

```bash
cargo test -p math
cargo clippy -p math --all-targets -- -D warnings
```

矩阵和线段基础回归使用手算结果及几何性质，不依赖第三方数学库作为测试基准。

二维布尔运算可额外使用 `cargo test -p math --features clipper-calibration` 与 `clipper2` 对照校准。

详细用法见 [Boolean2d 使用说明](docs/boolean2d.md)。

## 二维绘制迁移

`UiMesh`、`UiMeshBuilder`、`Vertex`、`GlyphQuad`、`TextureMapping` 和旧 `SvgIcon`
已迁入 [`cell_graphics`](../graphics/README.md)。调用方直接依赖它，math 不反向重导出。
向量、路径、颜色、形状和通用几何算法继续由 math 提供。

3D Mesh/Material/Texture 与模型 OBJ/glTF I/O 暂时保留，等待三维领域统一迁移。
本包不依赖 UI、GPU、图标资源或应用。
