# Blueprint 画布平移性能测试报告

日期：2026-09-12。分析与分阶段方案见[优化方案](blueprint-pan-performance.md)。

## 结论与验收状态

200 节点稳态平移的 **CPU 响应 P95/P99 ≤ 10 ms 门禁已通过**。最终连续复测中，三个场景
CPU P99 分别为 **5.67、7.73、3.92 ms**；共 1080 帧有 2 帧超过 10 ms。每个场景的布局、
蓝图源几何重建和保留网格上传均为 **0**。文字布局缓存计数和源顶点不随平移改变。

**输入到 GPU 完成的 P95/P99 ≤ 10 ms 尚未通过**：最终 P99 为 28–30 ms。这是串行提交后
观察完成回调的墙钟时间，包含 GPU 工作、队列和驱动调度；不是 GPU 硬件执行时间，也不是
显示器 input-to-photon 延迟。不能据本报告承诺每一帧或屏幕端到端都在 10 ms 内完成。
首次建缓存和缩放后重建也不属于已达标的稳态范围。

## 测量对象与可复现基线

- 原版生产源码：`88e6c18755c2906097919859cf5b216913053cc2`，只有测试入口和只读 History
  查询辅助代码被补入独立副本；原版绘制、输入、布局与依赖均未修改。
- 优化版源文件与可执行文件 SHA-256 见[构建证据](evidence/blueprint-pan/after-build-evidence.json)。
  原版的独立源码核对、构建参数和测试补丁见[基线构建证据](evidence/blueprint-pan/before-build-evidence.json)。
- 同一 Apple M4、16 GB、macOS 26.6.2，Rust 1.90.0，`--locked --profile perf`，保留优化和
  debug symbols。LFS 字体已实体化。依赖与工具链未升级。
- 完整 CellEditor 工作台，逻辑尺寸 1600×1000、DPR=1。macOS 上使用固定 Windows 风格
  应用装饰，以保证前后工作台及画布尺寸一致；原生窗口视觉验收另行执行。
- 固定 200 节点：1 个 BeginPlay、199 个 Print String，20×10 排列，199 条有效 Flow 连接。
  通过正式 Project Command 导入保存后的蓝图，编译为合法运行图。
- 两种取景比例为 0.16 和 1.0；触控板 PixelDelta 和鼠标右键拖动均先经过真实 InputManager，
  再走 Editor 语义输入。逐帧断言画布确实移动，避免空转测试。
- 每场景预热 120 帧、采样 360 帧，保存所有逐帧值，按 nearest rank 计算分位数，不删除
  离群值。每 120 帧构成闭合往返轨迹。惯性续帧由单独功能回归覆盖，未混入性能分位数。
- `cpu_frame_ms` 从输入收集开始，直到 GPU 提交返回；`input_to_gpu_complete_ms` 继续计入
  完成回调观察等待。每帧串行等待，不用排队积压掩盖耗时。

## 最终连续复测

原版先运行，优化版随后运行；本任务未并行构建或跑其它测试。用户后台应用保持原状，
系统负载没有完全隔离，不能把分位数比例当作纯算法加速倍数。原始记录分别为
[原版](evidence/blueprint-pan/before-recheck.json)和[优化版](evidence/blueprint-pan/after.json)。

CPU 时间，单位 ms：

| 场景 | 原版 P95 / P99 | 优化版 P95 / P99 | 优化版最大值 | 优化版超过 10 ms |
| --- | ---: | ---: | ---: | ---: |
| 触控板平移 · 200 节点全部取景 | 112.53 / 318.15 | 3.67 / 5.67 | 9.00 | 0 / 360 |
| 触控板平移 · 1:1 局部视图 | 13.24 / 22.95 | 4.31 / 7.73 | 31.86 | 2 / 360 |
| 鼠标右键拖动画布 · 全部取景 | 93.20 / 108.93 | 3.21 / 3.92 | 4.88 | 0 / 360 |

全部三个场景由每 360 帧 360 次布局降为 **0 次布局**。优化版在这 360 帧内均为 **0 次蓝图
几何重建、0 次保留网格上传**。Workbench 主网格最多 821 个顶点；独立蓝图层保留 126280
个编译后 GPU 顶点，以 1 个 draw call 绘制。这里的 `mesh_rebuilt_frames=360` 指工作台外壳
及动态合成网格，不能误读为蓝图节点重新构建。

输入到 GPU 完成时间，单位 ms：

| 场景 | P95 | P99 | 最大值 | 超过 10 ms |
| --- | ---: | ---: | ---: | ---: |
| 触控板平移 · 200 节点全部取景 | 26.75 | 29.61 | 32.50 | 206 / 360 |
| 触控板平移 · 1:1 局部视图 | 24.56 | 28.27 | 128.44 | 222 / 360 |
| 鼠标右键拖动画布 · 全部取景 | 27.08 | 29.41 | 35.33 | 188 / 360 |

首次平移帧 CPU 时间，单位 ms（单独记录，不计入稳态分位数）：

| 场景 | 首帧 CPU |
| --- | ---: |
| 触控板平移 · 200 节点全部取景 | 70.84 |
| 触控板平移 · 1:1 局部视图 | 20.89 |
| 鼠标右键拖动画布 · 全部取景 | 13.32 |

## 失败采样与环境波动

较早一次最终构建采样确实失败，不能被复测覆盖。其全部原始值和失败断言保存在
[负载波动采样](evidence/blueprint-pan/after-contended-failure.json)及[失败日志](evidence/blueprint-pan/contended-failure.log)。
核对时观察到另一个工作区在编译，另有用户后台进程持续占用多个 CPU 核；输入收集、
应用更新、编码和提交均出现长尾。这是负载干扰的线索，不能证明所有延迟均来自该原因。
未停止其它任务、后台应用或更改系统性能设置。

CPU P99，单位 ms：

| 场景 | 较早原版基线 | 优化版失败采样 | 优化版最终复测 |
| --- | ---: | ---: | ---: |
| 触控板平移 · 200 节点全部取景 | 41.96 | 161.05 | 5.67 |
| 触控板平移 · 1:1 局部视图 | 5.04 | 79.39 | 7.73 |
| 鼠标右键拖动画布 · 全部取景 | 132.90 | 67.47 | 3.92 |

[较早优化版稳态记录](evidence/blueprint-pan/after-earlier-steady.json)的 CPU P99 为
3.34 / 4.82 / 4.11 ms。它使用相同最终生产逻辑，测试辅助统计随后有所补充；最终验收以
带完整源哈希的 `after.json` 为准。两次后期采样的缓存与布局计数均为零，说明调度长尾
没有重新触发被消除的蓝图工作。

Metal 编码器 timestamp 诊断曾返回全零，已判定无效；没有把零当成 GPU 耗时，也没有
加入原生 HAL 绕过或不可靠的计时补丁。当前测试默认关闭诊断，可选探针只接纳有效数据。

## 实现变化与作用

1. **布局传播**：Canvas 平移只请求 Paint；修复 Hierarchy、Palette、Project Browser 的
   子控件清理，移除每帧无意义的工作台布局。Palette 的绘制状态与拖放几何 generation 分开。
2. **源几何缓存**：同一文档快照、选择和缩放复用节点、文字及 Bezier 网格。平移不进入
   缓存键；缓存包含离屏内容，最终视口统一裁剪。冷建时用节点索引和连接状态集合替代重复扫描。
3. **GPU 保留网格**：网格只在变化时上传，平移仅更新视图 uniform。复用已有 Blueprint
   网格背景目标，保持网格背景、节点、连线和动态反馈的顺序，不增加额外中间截图。
4. **常量处理**：sRGB 通道转换采用 256 项精确查表；常规 Data Pin 使用现有 Shader 的
   解析圆形，减少圆周三角形。颜色逐位等价、Pin 中心半径与描边有回归。
5. **失效和回退**：选择、缩放、文档/epoch、字体与图片 atlas、设备/格式按范围失效。
   Node Draft、连线融合和行内编辑保留动态路径。超出 1024 节点、4096 连接或 64 MiB 源网格
   时回退，并记忆拒绝结果。GPU 错误清除旧投影，作品和历史仍由 ProjectSession 持有。

CPU 网格缓存第一阶段曾达到 17–19 ms P95，且使 1:1 局部视图变慢，因此继续实施 GPU
保留层；没有以减少样本、降低渲染质量或跳过真实平移来通过门禁。

## 正确性、运行与视觉证据

| 验证范围 | 结果 | 证据 |
| --- | --- | --- |
| Blueprint/Palette/作者层/整应用相关回归 | 81 通过，5 默认忽略 | [日志](evidence/blueprint-pan/blueprint-tests.log) |
| EUI 网格捕获、变换、裁剪、atlas | 5 通过 | [日志](evidence/blueprint-pan/eui-tests.log) |
| eui_components 全部库测试 | 220 通过 | [日志](evidence/blueprint-pan/components-tests.log) |
| render 库测试 | 49 通过，3 默认忽略 | [日志](evidence/blueprint-pan/render-tests.log) |
| Hierarchy 三种领域无关移动不布局 | 1 通过 | [日志](evidence/blueprint-pan/hierarchy-test.log) |
| GPU 顶点不变时平移、裁剪、文字、阴影 | 1 显式通过，覆盖 2× DPR | [日志](evidence/blueprint-pan/render-gpu-test.log) |
| 完整工作台 CPU/GPU 图层切换 | 1 显式通过 | [日志](evidence/blueprint-pan/layer-gpu-test.log) |
| GPU 缓存与未缓存图像对照 | 1 显式通过，6 组取景/位移/选择 | [日志](evidence/blueprint-pan/cache-gpu-test.log) |
| 共享代码 wasm32 编译 | 通过 | [日志](evidence/blueprint-pan/wasm-check.log) |
| 优化原生编辑器构建及窗口运行 | 通过 | [构建日志](evidence/blueprint-pan/native-build.log) |

GPU 对照采用原有绘制路径作参考，覆盖初始 CPU→GPU、平移、缩放、分数位移、Node Draft
取消和画布外像素；并检查外部纹理数量稳定。功能回归覆盖选择/快照/atlas 失效、预算回退、
惯性、发布一次 Command、取消、权限/Revision 拒绝、断线保留其它分支、作者 Undo/Redo
和保存重开。性能测试还断言正文序列化字节、文档身份、Revision 和 History 投影前后相同。

实际原生窗口打开独立 200 节点工程，确认节点与连接数量、全部取景、向外滚动后重新进入
视口、工具栏与其它面板裁剪；平移后保存/撤销仍禁用。窗口自动化的耗时不作为性能数据。
全量 GPU 缓存状态矩阵（设备丢失、格式切换、atlas 重置、行内编辑、保存重开后的所有
视觉组合）未逐项实机验收；不能把 CPU 状态回归或源码审查冒充这些视觉证据。

最终测试生成的全图和局部画面：

![200 节点全部取景](evidence/blueprint-pan/fit_200_visible.png)

![1:1 局部视图](evidence/blueprint-pan/one_to_one_local.png)

## 后续复测入口

```bash
# 完整性能记录，且严格要求 CPU P95/P99 和零重建计数达标
CELL_BLUEPRINT_PAN_REPORT=target/perf/blueprint-pan.json \
CELL_BLUEPRINT_PAN_ENFORCE_CPU_BUDGET=1 \
cargo test --locked --offline --profile perf -p cell_editor --lib \
  blueprint_pan_performance -- --ignored --nocapture --test-threads=1

# 更严格的 CPU + GPU 完成双重 10 ms 门禁；本机当前结果尚未通过
CELL_BLUEPRINT_PAN_REPORT=target/perf/blueprint-pan-full-gate.json \
CELL_BLUEPRINT_PAN_ENFORCE_BUDGET=1 \
cargo test --locked --offline --profile perf -p cell_editor --lib \
  blueprint_pan_performance -- --ignored --nocapture --test-threads=1

# 显式像素回归；普通 cargo test 不自动运行 GPU 用例
cargo test --locked --offline --profile perf -p cell_editor --lib \
  blueprint_pan_layer_transitions_match_cpu_pixels -- --ignored --test-threads=1
cargo test --locked --offline --profile perf -p cell_editor --lib \
  blueprint_pan_cache_gpu_matches_uncached_when_offscreen_content_enters -- --ignored --test-threads=1
cargo test --locked --offline --profile perf -p render --lib \
  retained_gpu_translation -- --ignored --test-threads=1
```

后续优先在固定空闲环境复验 GPU 完成长尾，再使用支持且已验证的 GPU 时间戳区分实际绘制
耗时与调度等待；若要求屏幕端到端 10 ms，还必须增加真实窗口呈现/显示链路测量。
性能 JSON、基线补丁、图像及构建哈希索引见[证据目录](evidence/blueprint-pan/README.md)。
