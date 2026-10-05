# 可选光追升级实施记录

日期：2026-10-05。起点：`raytrace` 分支 `e8107a92799405347841bb7e232327ca6aa804fb`。
任务已授权先形成交互设计，再按[RT0–RT9 计划](path-tracing-implementation-plan-2026-10-05.md)编码。
本页记录实际证据；后续阶段未因已有原型控件而完成。

## 阶段状态

| 阶段 | 当前结果 | 仍需验收 |
| --- | --- | --- |
| 交互设计 | Computer Use 现场参考、Next.js 可交互设计与源码审阅完成 | 管理员浏览器策略拒绝访问本机原型地址；原型视觉、GLB/HDR 及键盘流程未验收 |
| RT0 对照 | 三组 256²／16 SPP 线性 NPY 与 PNG 固定；实际 Metal 运行、内容摘要已保存 | 完整重复性能矩阵、EXR 和复杂材质场景随后续阶段补齐 |
| RT1 正式核心 | 输入／准备／tracer／shader 提升、OIDN 可选边界、Job 编码与宿主拆分、设备档案与公平准入已实现 | 真实最小化的新批次完成、物理 device loss、浏览器 GPU 运行仍未验收 |
| RT2 工作台与配方 | 交互设计已表达 8 灯组与 8 展示方案 | Native、共享配方、EXR／catcher 和逐项渲染正在后续实施 |
| RT3–RT9 | 保留已批准的范围与验收 | 尚未实施，不宣称已有新版 guide、SAH、作者扩展、玻璃、高级材质、生产接入或烘焙 |

## RT0／RT1 已完成的实现

- 正式入口 `render::pathtrace` 默认关闭。Arena re-export 单一实现，已删除其算法与 shader 副本。
- `PreparedScene` 的 GPU 内部表示不公开可写字段；调用方使用只读几何统计、默认相机与诊断。
- `pathtrace-denoise-oidn` 仅在 Native 引入可选 libloading；正式模块接受宿主选定的 OIDN 2 库，
  不发现 Blender、环境变量或 Arena 缓存。线程内 worker 复用滤波与缓冲，取消、coverage 及 epoch 保留。
- Core Job 提供 `retire_completed` 和 `encode_next`。Host 提供 encoder、FramePins、资源额度、
  tracked submission、poll 和完成回执。未提交批次的 guard Drop 标记 abandoned，任务报错并停止。
- 启动前合并 `GpuRequirements`，优先预留 8 个 storage binding；不可用时明确报告实际 4 槽档案。
  当前算法仍为 Compact4，Extended8 只登记接口／额度，尚无另一份算法。普通应用可在 WebGL 回退光栅。
- CellEditor／Scene frontend／SceneView／AssetPreview 转发 feature；开关不隐式请求新 GPU 设备。
- 每个 DeviceResources 的合作式 GPU 准入按交互／缩略图／后台 4:1:1 轮转；有限批次直到真实回执
  才释放 permit。它不抢占已提交 GPU 工作，也不是 GPU 耗时上限。
- 缩略图只要求可用 tracked slot，持续 UI 提交不再要求整设备空闲。HostWaker、取消、作者操作门禁、
  窗口遮挡／挂起、零尺寸和 surface 获取失败会撤回等待准入；已提交回读继续退休。

## 验证证据

### 原始输出等价

Apple M4／Metal。Cornell（seed 7、透明背景）、材质球（seed 11、白背景）、Rover（seed 13、
Aristea 1K 环境、柔光箱、无舞台、白背景），各 256×256、16 SPP、不降噪。

- 核心提升前后：3 场景 × 4 文件，**12/12 逐字节一致**。
- 宿主拆分后：同样 **12/12 逐字节一致**，包括 beauty RGBA、albedo RGB、normal RGB NPY 及 PNG。
- 配方和 SHA-256 见 [metadata](evidence/pathtrace-rt1-2026-10-05/capture-metadata.json)、
  [核心对照](evidence/pathtrace-rt1-2026-10-05/baseline-equivalence.json)、
  [宿主对照](evidence/pathtrace-rt1-2026-10-05/host-equivalence.json)。
- 原始 NPY/PNG 保留本机 ignored captures；未将来源模型或环境复制进版本库。
- 各次 min/mean SPP 16/16，invalid samples 0。观察耗时不构成重复性能基准。

### 测试与编译

下列命令均使用锁定依赖；构建设置 `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`。

| 验证 | 结果 |
| --- | --- |
| `cargo test --locked -p render --features pathtrace --test pathtrace_preparation --test shader_validation` | 3 准备回归与实际 Metal shader 验证通过 |
| `cargo test --locked -p render --features pathtrace-denoise-oidn --lib core::` | 49 通过，7 个原有真实 GPU ignored 测试未在该命令执行 |
| `cargo test --locked -p render --features pathtrace-denoise-oidn --test pathtrace_job` | 4 通过：无 Surface 完成／pause／cancel／resize／旧回读，双 Job，共享域失效，丢弃 encoder |
| `cargo test --locked -p render --features pathtrace-denoise-oidn --test pathtrace_oidn` | 缺库错误通过；实际库项另行显式执行 |
| `CELL_TEST_OIDN_LIBRARY=… cargo test --locked -p render --features pathtrace-denoise-oidn --test pathtrace_oidn -- --ignored` | Blender 本机 OIDN 2 实际 CPU 过滤通过，guide 有／无／有、coverage、取消、非法输入 |
| `cargo test --locked -p asset_preview --lib asset_thumbnail -- --include-ignored` | 8 通过，包括 2 个真实 Metal 缩略图回归及挂起撤回准入 |
| `cargo check --locked --manifest-path arena/raytrace/Cargo.toml --all-targets` | Native GUI／CLI 与测试目标编译通过 |
| `cargo test --locked -p eui_winit --lib` | 33 Host 回归通过 |
| `cargo check --locked -p cell_editor --features pathtrace-denoise-oidn --lib` | 正式组合入口编译通过 |
| `cargo check --locked -p cell_editor --no-default-features --lib` | 默认关闭路径编译通过 |
| `cargo check --locked -p eui_winit -p cell_editor --features cell_editor/pathtrace-denoise-oidn --target wasm32-unknown-unknown --lib` | Wasm 编译通过，OIDN Native 代码不进入 Web；浏览器运行未验证 |

共享设备失效用例调用已存在的预算 invalidate，不等于实际 GPU 被拔除或驱动发生 device loss。
Job 测试无 Window／Surface，证明新批次可离屏完成；不代替实际窗口最小化验收。

### Native 运行与视觉

本机 QA bundle 启动实际 Arena：Rover 完成 768²／16 SPP／OIDN，Computer Use 截图可见实际
模型、光追输出与状态；后续窗口已被用户切换为 Sony 录音机的 512²／256 SPP 深度预览。
这证明正式核心已接入原有 Native 演示。新布局仍在 RT2，不能以旧界面截图宣布交互改版完成。

### 环境与限制

- 环境检查确认 LFS 实体化。Rust 1.99.0、wgpu/naga 30.0.1 未升级。
- 根 Cargo.lock 只新增 render 对已锁定 libloading 0.8.9 的使用；没有引入新版本。
- Arena 独立 lock 修剪原已不使用的包，没有升级余下依赖。
- 缩略图第一次测试编译遇到 `No space left on device (os error 28)`。保留全部缓存，迁移生成的
  `arena/raytrace/target/debug` 至 `/private/tmp/cell-raytrace-ca75-debug-20261005`，以 symlink 恢复
  原路径；源码、模型、asset-cache 和 OIDN 目录未移动。重新编译与 8 项测试通过。
- 当前已有 Project 恢复代码的 6 项 dead_code 警告，本次不改其范围。
- 格式、依赖和文档门禁随每个提交边界执行；浏览器策略限制与 Native GPU 能力分开记录。
