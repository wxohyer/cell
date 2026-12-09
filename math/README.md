# math：轻量数学、几何与算法工具

`math` crate 为 Cell 提供不依赖渲染后端的基础数学类型、二维/三维几何和颜色。公共 API 按“基础类型 → 几何模型 → 算法”分层，渲染层只消费结果数据。

## 提供的模块
- `core`：向量、点、尺寸、包围盒、平面、射线、矩阵、四元数、欧拉角与 `Transform3`；`Affine3d` 提供 f64 仿射组合，保留剪切，并在相机原点相减后才转换为 GPU f32。
- `shape2d`：矩形 `Rect`、圆、椭圆、圆角矩形等二维几何原语及工具函数。
- `geometry`：线段、曲线、样条、多边形与闭合环。
- `algorithm`：距离、相交、离散化和二维布尔运算。
- `color`：`Color32` 表示未预乘的 RGBA 颜色，`Rgba`/`Hsva`/`HsvaGamma` 提供线性与 HSV
  颜色空间之间的互转工具。
- `stroke`：描述描边宽度、颜色与线帽 (`LineCap::Flat`/`Square`/`Round`)。
- `path`：`PathBuilder` 与 `Path` 支持线段、二次/三次贝塞尔、`Close` 等命令组合；内置弧线离散化。

## 验证

```bash
cargo test --locked -p math
cargo clippy --locked -p math --all-targets -- -D warnings
```

矩阵和线段基础回归使用手算结果及几何性质，不依赖第三方数学库作为测试基准。
`Mat4::orthographic_rh` 使用右手坐标与 0–1 深度；`try_inverse` 使用 f64 消元和相对行尺度选主元，
支持大正交视域，奇异或无法以有限 f32 表示逆矩阵时返回 None。
`quaternion_from_euler_xyz_f64` / `quaternion_to_euler_xyz_f64` 提供一致的内禀 XYZ（qX × qY × qZ）
弧度转换；极点选择 Z=0，拒绝非有限输入。既有 f32 `Quat` 的 XYZ 转换复用同一公式。

二维布尔运算可额外使用 `cargo test --locked -p math --features clipper-calibration` 与 `clipper2` 对照校准。

详细用法见 [Boolean2d 使用说明](docs/boolean2d.md)。

## 二维绘制迁移

`UiMesh`、`UiMeshBuilder`、`Vertex`、`GlyphQuad`、`TextureMapping` 和旧 `SvgIcon`
已迁入 [`cell_graphics`](../graphics/README.md)。调用方直接依赖它，math 不反向重导出。
向量、路径、颜色、形状和通用几何算法继续由 math 提供。

旧 3D Mesh/Material/Texture 容器与 OBJ/glTF I/O 已退役；新的三维资源属于 cell_3d 设计范围，
进度见[三维实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)。
本包不依赖 UI、GPU、图标资源或应用。

`geometry::curve` 还提供有界 f64 三次 Bézier 和有理 B-spline 求值：
`cubic_bezier_f64`、`validate_rational_bspline_f64`、`rational_bspline_f64`。
节点、次数、控制点、权重和参数域校验返回错误而非 assert；迭代 de Boor 在齐次坐标中计算，
支持严格正权重及重复内部节点，不将无权 B-spline 冒充 NURBS。领域层在分配前继续实施
采样与工作量预算。该数学接口不持有作者点身份或编辑器状态。


`camera_navigation` 提供非序列化的 f64 相机姿态、轨道、平面及自由移动纯求解。
输入为 Move/Look/Orbit/Pan/Zoom/Cancel 等设备无关意图；对角移动保持速度，单次控制积分
最多使用 0.1 秒，暂停/失焦由调用方 Cancel 清输入与惯性。初始 roll 和越界 pitch 保留，
转向只限制继续向外的增量。父级下姿态回写用严格 `decompose_trs` 拒绝剪切或退化。

`plot`提供无函数所有权的有界采样规划与f64裁剪；`polynomial`提供有限二次多项式、
缩放/补偿判别式、稳定实根分类及三种表示的数值核验。a=0在数学模型中允许退化，
“严格二次函数不接受0”是教案输入策略。没有固定epsilon把极小非零a当作0，也不把
近相切的两个根伪装为精确重根。超出有限数值或表示精度时明确返回失败。
这两个模块都不依赖Widget、Blueprint、Runtime或应用。


Plot自适应采样按层处理区间，小预算预留细分余量，保留已求值中点，并以屏幕弦法向误差
决定细分（默认0.3逻辑像素）；视口外同侧区间结合三点曲率转折估计跳过无可见贡献的细分。
它仍是有限黑盒采样，跳变与定义域缺口不连线，耗尽预算明确Limited，不保证发现任意高频细节。
