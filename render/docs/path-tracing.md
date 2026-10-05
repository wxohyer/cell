# 可选路径追踪核心

`render/pathtrace` 默认关闭。开启后提供冻结的 CPU 输入、资源校验与 BLAS/TLAS 准备、
软件路径积分、累积、完整图像发布和异步读回。核心不读取 Project、来源文件或 Widget，
由宿主持有 encoder、FramePins、提交和 poll。

```toml
render = { path = "../render", features = ["pathtrace"] }
```

入口为 `render::pathtrace::{input, prepare, tracer, job}`。材质、几何与着色器来自 Arena 的
等价提升；本阶段保持四个 storage binding、Lambert/GGX、既有 NEE/MIS、LOD0 与 guide
表示。原算法限制仍然存在，不能因模块提升声称已有玻璃、mip、生产烘焙或浏览器宿主。

`PathTracer` 使用现有 DeviceResources、consumer lease、FramePins 和预算。
GUI/CLI 的任务 pump、库位置发现、CPU 来源转换和样例仍属于上层调用方。
Core Job 接受宿主 encoder、FramePins 与预算；编码返回的 EncodedJobBatch guard 必须在实际
tracked submission 成功后交给 Queue completion，丢弃时报告 abandoned，不能默默卡在 pending。Arena 的模块名
暂时 re-export 正式实现，没有另一份算法。无窗口运行不表示 render 依赖树已脱离 EUI。

`shader_sources()` 返回实际生产 shader 文本供后端验证。基础数据、共享实例、取消、非法
几何与变换回归位于 [pathtrace_preparation](../tests/pathtrace_preparation.rs)，GPU shader
验证位于 [shader_validation](../tests/shader_validation.rs)。

```bash
cargo test --locked -p render --features pathtrace --test pathtrace_preparation --test shader_validation
cargo check --locked -p render --no-default-features
cargo check --locked -p render --features pathtrace --target wasm32-unknown-unknown --lib
```

真实 GPU、GUI、浏览器、性能和场景接入分别验收。后续任务与所有权见
[实施计划](../../docs/development/path-tracing-implementation-plan-2026-10-05.md)。

## OIDN、档案与工作准入

Native 可选 `pathtrace-denoise-oidn` 开启 OidnBackend／线程内 OidnWorker。Host 显式给出库路径，
负责线程、取消与发布 epoch；缺失 OIDN 不妨碍不降噪路径。Wasm 不编译 FFI。

`gpu_requirements(required)` 在启动前请求 4 槽最低能力／8 槽偏好。能力来自实际 Device limits，
Compact4 是当前实现，Extended8 尚未编码。App 可选注册使用 required=false，WebGL2 保持光栅。
共享有限工作使用 [设备工作准入](device-resources.md#合作式离屏工作准入)，不在核心 Job 内提交。
实际阶段与平台证据见[实施记录](../../docs/development/path-tracing-implementation-progress-2026-10-05.md)。

## 相机投影与裁剪

TraceCamera 保留旧的默认透视，并支持 Orthographic half_height、可选 authored aspect、
near>=0、可选 far>near。有限 f32 范围及视轴在编码前验证；near/far 只裁剪 primary，
secondary 继续访问完整场景。guide/debug 复用同一 primary 射线。
`output_extent(longest_edge)` 供 Host 按源 aspect 选择图像尺寸，PNG/读回必须用实际 width/height。
来源 camera 选择和 canonical TRS 元数据由 Host adapter 负责，不由 render 读取 glTF 文件。

Host可冻结 `CameraSnapshot`，以同一TraceCamera、rebased bounds、f64 origin及输出尺寸
获得trace/raster两种相机。矩阵直接使用正式Trace射线基，保留source aspect和WebGPU
深度0..1；不经OrbitCamera重设clip。零透视near派生为max(scene extent×1e-5,1e-20)，
无far正交相机取冻结bounds前向深度加4倍extent margin；两项调整由
`CameraClipAdjustment`显式返回，同时应用两条路径。正值作者clip和无限远透视保持。
不可表示或不可逆矩阵先拒绝。`PreparedScene::bounds()`仅提供只读重基边界。
此快照不是作者格式，当前Arena UI/CLI尚未采用该共享policy。

实际Metal [同相机回归](../tests/material_preview_gpu.rs) 对照大世界原点、source aspect、
透视／正交与near/far的主可见性。coverage边界允许AA差异，不宣称RGB等价或浏览器运行。

实际正交覆盖率及近／远裁剪由 [GPU Job 回归](../tests/pathtrace_job.rs) 检查。
