# Render 模块说明

本模块封装了 Cell 引擎的公共渲染能力，围绕 **渲染管线抽象**、**场景描述**、**交互输入** 三个方面组织代码：

- `core`：提供 `RenderContext`、设备能力探测等底层设施，封装 `wgpu` 的初始化与资源管理。
- `graph`：定义渲染图与渲染节点接口，便于以数据驱动的方式组合多个渲染 Pass。
- `scene`：聚合相机、灯光、材质与可渲染对象，实现对渲染世界的高层描述。
- `playground`：内置调试用的 Playground 渲染器，负责加载 glTF 模型并渲染 UI 叠层。
- `ui`、`transform` 等模块则提供辅助功能，例如 UI 绘制与矩阵变换工具。

## 设计思路

1. **模块职责清晰**：`mod.rs` 只负责子模块组织，具体结构体放在独立文件中，便于理解与维护。
2. **数据驱动渲染**：通过 `graph::RenderGraph` 将渲染流程拆分为节点，每个节点专注于自己的渲染任务。
3. **实时交互**：渲染器直接依赖独立的 `input` crate，统一处理输入配置与帧数据，避免重复导出。
4. **GPU 资源封装**：`core` 与 `playground` 中对 `wgpu` 资源的封装均有详细注释，帮助定位资源生命周期。

## 使用指引

1. 在上层应用中初始化 `RenderContext`，并创建 `RenderGraph` 添加自定义渲染节点。
2. 使用 `scene::Scene` 组织相机与渲染对象，可选地结合 `scene::camera_controller` 中的控制器更新相机。
3. 如需快速验证模型渲染效果，可直接实例化 `playground::PlaygroundRenderer`，调用 `load_gltf` 加载模型后在每帧调用 `render`。
4. 输入系统通过 `input` crate 提供，直接 `use input::{InputManager, InputFrame}` 即可获取输入状态。
5. 2D 编辑器网格通过 `UiGridState::with_style(UiGridStyle { .. })` 配置背景、
   主次网格颜色与透明度、主网格间隔和坐标轴强度；不覆盖样式时保持默认主题。
6. `UiMeshRenderer::current_frame_stats` 在一次成功提交后返回当前 Debug 模式真正执行的
   UI Draw Call、CPU paint range、GPU batch、Mesh/Atlas 上传字节、Mesh 规模和提交
   三角形数；这是提交计数，不是 GPU 时间或可见性结果。

不含矢量插入区段的常规 UI 上传会把 geometry 与 glyph 的 painter order 编译成单一索引流，
一个 UI pass 可提交一个 draw call。包含矢量时要区分离屏准备与原绘制位置的保序合成，
不能把常规路径的“一次 draw”扩展成整帧 GPU 工作量承诺。
vertex/index buffer 复用容量并只写变化区间，字体与图片 atlas 只上传脏矩形。
每个 GPU Renderer 分别保存字体和图片图集的 identity/revision；共享图集的
落后消费者在局部记录被其它消费者取走后执行全量上传，同步后的空闲帧不重复上传。
Playground 叠层也使用独立上传进度，并复用同一编译器，避免形成第二套排序与合批规则。
UI shader 支持显式 SDF image mode：从 atlas alpha 解码 distance range，并用屏幕导数生成
fill、stroke 和 glow coverage；默认圆角矩形仍走无纹理 analytic quad。

## 示例

```rust
use input::InputManager;
use render::{RenderContext, RenderGraph};
use render::playground::PlaygroundRenderer;

let mut input = InputManager::new();
let mut context = RenderContext::new(window, surface_config)?;
let mut graph = RenderGraph::new();
let mut playground = PlaygroundRenderer::new(
    context.device(),
    context.queue(),
    context.surface_format(),
    width,
    height,
    font_atlas,
    image_atlas,
);

// 添加自定义渲染节点
// graph.add_node(MyCustomPass::new());

// 每帧更新
playground.render(&mut encoder, surface_view);
```

更多细节可参考源码中的中文注释以及 `arena/render_playground` 示例应用。

## 依赖边界

- `render` 当前直接依赖的 Cell crate 是 `cell_graphics`、`cell_core`、`math`、`eui` 和 `input`；
  平台及第三方依赖以 [Cargo.toml](Cargo.toml) 为准。
- CPU 二维 UiMesh、SVG 规范化与三角化属于 `cell_graphics`；render 消费这些数据并拥有 GPU 准备/提交。
- 图标命名、包注册与来源修订属于 `cell_icons`，Widget/图集绑定属于 EUI，均不由 render 接管。
- GPU 资源、surface 错误和绘制提交属于 render；应用业务和工程持久化不属于 render。
- 当前 `render → eui` 是实际且被允许的依赖，不能声称渲染已完全脱离 EUI 类型。
- `arena/render_playground` 可以依赖 render，render 不得反向依赖 arena。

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

灯光颜色导入通过 `StandardMaterial::from_light_color(LightColor)` 接收 XYZ、色度或色温；
外部 GLDF 等格式由上层适配，不为一个颜色类型把网络客户端/归档解析库引入渲染核心。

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
