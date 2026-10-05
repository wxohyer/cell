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

## CPU准备布局预算

`TraceImage`提供读回、clone和实际capacity布局查询。`RenderJob.image`为不可变Arc；
Host可调用`retire_completed_with_image_admission`在数组分配前预留，完成登记后才替换旧图像。
注册失败保留旧owner；旧epoch读回直接retire，不创建CPU数组。OIDN worker提供四个Rust
buffer的当前／增长forecast，库内部存储不包含在计数中。降噪上传与RGBA转换也提供
分配前admission callback；Host须保持图像owner及返回guard直至消费结束。

`prepare::estimate_preparation[_with_cancel]`在大型输出分配前扫描冻结输入，返回
`PreparationEstimate`。它复用严格零面积判定，保持“已有filtered面＋本mesh raw面”
上限；共享mesh只建一份BLAS，发光面按每个emissive实例计数。纹理按(image、sRGB用途)
去重，黑色／关闭环境仍计入其texel和CDF数组。

输出Vec一次可失败精确预留，不依赖push扩容或TLAS collect的原分配复用。
`retained_bytes`包含typed/packed records双份和字符串余量；`scratch_bytes`包含
mesh ranges、锁定Rust BTree节点保守上界、light weights，以及最大BLAS/TLAS/HDR临时数组。
`managed_peak_bytes`还覆盖先完成的有界计数扫描，扫描临时Vec不会留在准备阶段。
`PreparedScene::retained_cpu_bytes()`按实际capacity报告保留布局字节。

512MiB准入现在包含输出capacity及元数据，不再只比较数组len。128MiB单storage
binding限制保留。估算不是所有camera/PBR/transform的完整验证，也不包含借用源输入、
旧候选、canonical proof、编码／解码工作集、递归栈、allocator bookkeeping、GPU或RSS。
Host必须先为扫描预留至多384KiB（当前64位对象上限），再把准备peak和已有来源／
快照统一准入；当前Arena尚未完成此整作业账本。升级Rust需复核BTree节点512字节上界。


## 完整帧与同镜头比较

`PathTracer::presented_view()`只报告已经成功提交并完成发布的 front：camera、settings、
source尺寸、epoch 和可选 Host snapshot tag。工作视图改变时该元数据保持原样，下一整帧
发布后再更新。tag由上层随临时材质／来源更新设置，不是 Project Revision。

上层光栅比较器用该快照构造 `CameraSnapshot`，保持 rebased origin、原始裁剪与投影；
`StaticSceneView::set_preview_display`可指定内容画幅和透明／单色背景，display margin
与光追 resolve 一致，默认配置保持现有调用方行为。调用方先绘制未注册的 external image
候选，再用 `ExternalImageRegistry::register_pair`原子替换双视图。候选受真实设备预算约束；
注册容量仅描述已注册图，失败时两项注册及其像素保持旧值。


## 接地环境背景

TraceSettings的grounded_background仅参与相机primary miss，不参与NEE和secondary环境求值。
参数由cell_3d的纯GroundedBackground验证，render的trace与raster背景共享一份WGSL。
这是dome-plane-v1投影；不生成地板或阴影。TraceUniform尾加两vec4，shader摘要包含实际
拼接源码，已发布view保留该settings。无Window透视／正交与隐藏背景等价回归见
[RT2e证据](../../docs/development/evidence/pathtrace-rt2e-2026-10-06/README.md)。
