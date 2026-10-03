# Raytrace · 独立路径追踪实验

Rust + wgpu Compute / WGSL，界面使用 EUI 与 eui_components。正式 Cell 模块保持不变；
本目录是独立 Cargo workspace，通过 path 复用已有模块。输入资产只读，所有参数均为临时预览状态。

- [批准的设计](design.md)
- [three-gpu-pathtracer / Cycles 源码参考](source-analysis.md)

## 运行

在 Cell 根目录执行，使用根 `rust-toolchain.toml` 的 Rust 1.90.0：

```bash
# 首次构建前确认 LFS 字体等资源完整
python3 scripts/check_environment.py

# 交互界面
cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin raytrace

# 无窗口出图（与 GUI 共用核心）
cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless -- \
  --scene cornell --size 512 --spp 64 --out arena/raytrace/captures/cornell.png

cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless -- \
  --scene materials --size 512 --spp 256 --out arena/raytrace/captures/materials.png

# 只读 GLB 与 Radiance HDR 环境
cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless -- \
  --glb /absolute/model.glb --hdr /absolute/studio.hdr --spp 64 \
  --out arena/raytrace/captures/model.png
```

CLI 的 `--help` 列出分辨率、样本数、tile 大小、seed、反弹次数、曝光、超时和输出参数。
共享依赖锁定为根 lockfile 已有版本；实验自己的 lockfile 不会自动随根文件更新。
macOS 可执行 `arena/raytrace/scripts/bundle-macos.sh`，生成本地 `target/Raytrace.app`。

## 当前实现

- 静态三角网格、CPU 二叉 BLAS/TLAS、共享几何实例、镜像/非均匀变换、固定场景原点。
- Lambert + GGX 可见法线采样、金属度/粗糙度 PBR；BaseColor、MR、Normal、Emissive 贴图，UV0–3、UV 变换、wrap、最近/双线性过滤。
- Opaque 与 Alpha Mask，所有射线共享 Mask 求交；不额外叠加 AO 贴图。
- 点光、方向光、聚光、矩形光、发光三角形；光源分布、HDR 重要性采样、NEE/MIS、Russian roulette。
- 单内核有界 tile、每像素确定性随机流、f32 HDR 累积；显示曝光与累积独立。可切换世界法线/深度诊断。
- 内置 Cornell Box、金属度/粗糙度材质球；规范 Cell 资源适配、自包含 GLB 和 HDR 导入。
- EUI 场景选择、相机导航、采样/光照参数、暂停/继续/取消、PNG 导出。相机导航时暂用较低分辨率，停止后重新积累正式尺寸。
- `RenderJob` 自己提交有限批次、异步完成与读回；GPU 完成后推进下一批。已有设备域上的后台任务可由 HostWaker 驱动，无需 surface 绘制回调。
- CPU 准备只有一个 worker，取消时保留最新请求；过期结果不替换当前场景。CLI 不创建隐藏窗口。

SPP 状态来自读回的 GPU 每像素计数；不是 FPS。PNG 是曝光与 ACES 拟合映射后的 sRGB 图，
`TraceImage.pixels` 保留显示前的线性 HDR。当前不提供 EXR 或光照烘焙输出。

## 模块与复用边界

| 文件 | 职责 |
| --- | --- |
| [input.rs](src/input.rs) | 冻结的 CPU 场景/相机/材质/灯光输入 |
| [adapters.rs](src/adapters.rs) | 复用 cell_3d_tools、规范 CPU 解码与 SceneRenderSource；不发布 Project 资产 |
| [prepare.rs](src/prepare.rs) | 有界校验、可取消 BVH 构建、GPU 数据布局、灯光/HDR 分布 |
| [tracer.rs](src/tracer.rs) | 设备域、分块上传、计算、显示映射、非阻塞读回 |
| [job.rs](src/job.rs) | GUI/CLI 共用作业泵；提交、完成、重置、取消、快照 |
| [app.rs](src/app.rs) | EUI 组合与临时预览参数 |
| [headless.rs](src/bin/headless.rs) | 离屏 CLI 宿主与派生图片输出 |

核心不读取 Widget 或文件路径，不自行创建 Device。GPU 资源使用正式 render 的 DeviceResources、
consumer lease 和 FramePins 记账；已提交任务完成前保留资源。显示通过 ExternalImageTarget 合成，按原图比例居中适配视口。场景数据打包为 4 个 storage buffer，
兼容当前 EUI Host 的 downlevel device limits。每个 job 的上传预算独立；尚未接入所有 UI/后台 producer 的统一帧配额仲裁。

## 明确限制

- 首先支持 Native/Metal。GPU 核心已通过 wasm32 编译；浏览器宿主尚未接入，当前 UI 文件选择/CPU worker 宿主为 Native。
- 不依赖硬件 ray query、bindless、浮点原子或 GPU timestamp。显示耗时包含 CPU、提交、GPU 与读回。
- 自包含 GLB 最大 64 MiB；拒绝外部依赖、动画/蒙皮、Alpha Blend、Unlit、MatCap 及无法表示的扩展。
- 准备阶段限制 20 万三角形、65536 实例、4096 材质、累计 4194304 纹理/HDR texel、256 个解析灯；GPU 还需满足实际设备绑定与预算。
- 贴图目前只采 LOD0。法线贴图需有效的法线、切线和对应 UV；不支持时明确报错。
- 玻璃、体积、动态场景、降噪、自动适应采样、UV 展开/烘焙、正式项目预览服务和可选 feature 提取留待后续阶段。
- 与 Blender 的匹配、复杂 GLB 和 WebGPU 浏览器效果尚需独立验收。首版的运行结果不代表所有材质或大型场景均已验证。

## 验证记录

2026-10-03，Apple M4 / Metal：

| 层次 | 结果 |
| --- | --- |
| 环境 | `check_environment.py` 通过，锁定工具链与 LFS 资源完整 |
| 编译 | Native binaries、`cargo check --all-targets`、wasm32 `--lib` 通过；共享依赖版本无漂移 |
| GPU | 64²/1 SPP 首光、512²/64 SPP Cornell Box与材质球、256²法线诊断、双材质 GLB 256²/32 SPP实际生成 PNG；管线验证与无效样本检查通过 |
| Native GUI | 实际窗口完成采样；检查保持比例显示、重置、暂停、曝光不重采样、继续、取消与 Save Panel 导出 |
| 文档 | 本目录链接/位置/空白检查和 rustfmt 通过；全库 check_docs 仍报告其它两份既有验收文档的 20 个缺失日志链接 |
| 未验收 | Rust 测试套件未运行；浏览器、Blender 数值对照、大型/复杂 GLB、所有灯型与材质组合未逐项验收 |

本地生成物在忽略目录 `captures/`：`cornell-64.png`、`materials-64.png`、`glb-cube.png`、
`normals.png`、`gui-export.png`。它们是本机运行结果，不随源码分发。多窗口并发会影响耗时，
本轮时间只记录端到端完成，不作为独占 GPU 性能基线。
