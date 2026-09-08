# Render 模块说明

`render` 提供共享 GPU 设备、UI 绘制、图集、矩阵转换和帧调度能力。
旧三维实验已按 [ADR-0027](../docs/adr/0027-three-d-domain-and-effects.md) 退役；
新的三维绘制入口尚未实现，进度见[实施记录](../docs/development/three-d-implementation-progress.md)。

- `core`：`RenderContext`、设备能力探测和 GPU 初始化。
- `ui`：正式 `UiMeshRenderer`、二维网格和可缩放 SVG 绘制。
- `altas`：字体/图片图集与素材导出。
- `frame_scheduler`、`surface_error`：重绘策略与 surface 错误处理。
- `transform`：共享矩阵转换工具。

## UI 使用契约

`UiGridState::with_style(UiGridStyle { .. })` 配置背景、主次网格颜色与透明度、
主网格间隔和坐标轴强度；不覆盖样式时保持默认主题。
`UiMeshRenderer::current_frame_stats` 在一次成功提交后返回当前 Debug 模式真正执行的
UI Draw Call、CPU paint range、GPU batch、Mesh/Atlas 上传字节、Mesh 规模和提交
三角形数；这是提交计数，不是 GPU 时间或可见性结果。

不含矢量插入区段的常规 UI 上传会把 geometry 与 glyph 的 painter order 编译成单一索引流，
一个 UI pass 可提交一个 draw call。包含矢量时要区分离屏准备与原绘制位置的保序合成，
不能把常规路径的“一次 draw”扩展成整帧 GPU 工作量承诺。
vertex/index buffer 复用容量并只写变化区间，字体与图片 atlas 只上传脏矩形。
每个 GPU Renderer 分别保存字体和图片图集的 identity/revision；共享图集的
落后消费者在局部记录被其它消费者取走后执行全量上传，同步后的空闲帧不重复上传。
UI shader 支持显式 SDF image mode：从 atlas alpha 解码 distance range，并用屏幕导数生成
fill、stroke 和 glow coverage；默认圆角矩形仍走无纹理 analytic quad。

## 依赖边界

- `render` 当前直接依赖的 Cell crate 是 `cell_graphics`、`cell_core`、`math`、`eui` 和 `input`；
  平台及第三方依赖以 [Cargo.toml](Cargo.toml) 为准。
- CPU 二维 UiMesh、SVG 规范化与三角化属于 `cell_graphics`；render 消费这些数据并拥有 GPU 准备/提交。
- 图标命名、包注册与来源修订属于 `cell_icons`，Widget/图集绑定属于 EUI，均不由 render 接管。
- GPU 资源、surface 错误和绘制提交属于 render；应用业务和工程持久化不属于 render。
- 当前 `render → eui` 是实际且被允许的依赖，不能声称渲染已完全脱离 EUI 类型。
- 应用和 arena 可以依赖 render，render 不得反向依赖应用或 arena。

## 验证

```bash
cargo test --locked -p render
cargo bench --locked -p render --bench ui_offscreen
# 需要真实可用 GPU/后端；以下为 lib 内显式 ignored 测试，不由上面的普通测试执行
cargo test --locked -p render --lib ui::vector::tests::vector_offscreen_msaa_color_cache_and_limits -- --ignored --exact --nocapture
cargo test --locked -p render --lib ui::vector::tests::gradient_pixels_match_raster_and_reuse_geometry -- --ignored --exact --nocapture
```

两个 GPU 测试位于 [src/ui/vector.rs](src/ui/vector.rs)，不是 `--test vector_composition` 的测试项。
分别确认实际运行了对应的一条测试；筛选后 `0 tests` 不能当作验收通过。
GPU 回归应记录提交、平台、Adapter/后端与实际执行结果；没有执行不能用 CPU 单元测试或 wasm
编译代替。浏览器实际运行与不同后端支持范围还需单列，不能把一个原生后端的结果外推到所有平台。

离屏 benchmark 分别测量复用 UI mesh 和每帧重新上传 UI mesh 的端到端 GPU 完成耗时；
详细口径见[性能基准测试](../docs/development/performance-benchmarking.md)。

## 可缩放 SVG 的局部抗锯齿

`ui::vector::VectorRenderer` 消费 graphics 的共享源坐标网格；首次使用才创建管线，普通 UI
保持原路径。紧凑 GPU 顶点12字节，同源几何在不同尺寸复用顶点/索引上传。每个准备尺寸
使用局部4x MSAA，再在原 UI 绘制位置合成；不会改全屏采样数或把矢量批次移到文字后面。

线性/径向 SVG 渐变使用共享参数表和色标表，按原填充/描边顺序绘制索引区段。
每份参数80字节、色标32字节，计入4 MiB GPU几何预算；纯色来源复用空绑定，不新增表上传。
片元以二分查找色标，在 straight sRGB 插值后转线性颜色参与混合。改变输出尺寸复用表和网格，
不按缩放复制颜色，也不把渐变烘焙成固定分辨率贴图。

MSAA resolve 是线性预乘颜色，经 sRGB 纹理存储；UI 合成时还原 straight RGB 后应用 tint，
避免重复乘 alpha。显式光栅对照使用预乘双线性过滤，透明像素 RGB 不污染边缘。

预算分别为：矢量 resolve 8 MiB、光栅对照4 MiB、GPU几何4 MiB、单份MSAA暂存最多16 MiB；
矢量目标最长边1024、光栅512，纹理各16项、几何64项。旧帧持有 `Arc<PreparedVector>`，
在用纹理不会被淘汰或漏计；预算满时返回明确错误，原有资源仍可用。驱动 staging 和在途
释放不包含在上述逻辑驻留统计中。`clear_unused` 用于清理，常规活动帧使用 LRU。
这些驻留/输出预算不是硬实时保证；多来源 CPU 准备、算法临时内存和帧尾延迟应独立测量。

`UiMeshRenderer::vector_errors` 提供本次准备诊断，`vector_stats` 和 `UiRenderStats.vector`
提供累计准备/上传、当前驻留及 CPU 来源保活字节。计数不是 GPU 完成耗时；正常 UI draw
calls 不包括准备阶段的离屏 pass。GPU颜色与顺序回归见 `render/tests/vector_composition.rs`；
后端资源/像素回读测试为 `vector_offscreen_msaa_color_cache_and_limits`（显式 ignored GPU测试）。
渐变与光栅像素对照为 `gradient_pixels_match_raster_and_reuse_geometry`（同样显式 ignored）。
