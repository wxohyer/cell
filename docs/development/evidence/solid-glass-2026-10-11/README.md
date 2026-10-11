# 厚玻璃与粗糙玻璃：2026-10-11 验证证据

本记录基线为 `raytrace@7883292c133f2a592a44f44055781df7918a0caa`。
本轮增加有限范围的 Solid 厚玻璃、粗糙玻璃与 Raster 折射预览，以本机 Blender
Cycles 为主要画质参照。当前已核实无窗口、最终 IOR=1 光栅与正式 CLI 证据；
实际应用窗口、保存重开和最终检查已补齐。本页只授已记录的有限能力，不授整个 RT0–RT9 完成。

机器摘要、原件 SHA 和命令收据见 [summary.json](summary.json)。完整运行原件位于
`/Volumes/App/codex/Cell-raytrace-qa/rt6/glass-core-01`；仓库只保存小型固定配方、
比较门、结果摘要与一张视觉对照图，不收集全部运行二进制、失败日志或构建缓存。

## 实现范围

- 正式 Material 保存 `solid` profile、原有 roughness/IOR、volume attenuation RGB 和
  distance；Draft、一次 Apply、Project Command、历史和保存重开沿原有入口。
- 路径追踪使用介质 Fresnel、镜面/匹配 IOR/TIR 事件、各向同性单次散射 GGX 与相关
  Smith、配对的反射/透射 PDF；只有成功 transmission 改变同 Job 的实例介质 owner。
- 均匀 Beer 吸收使用实际世界光程。闭合、外向、单个连通壳经过有预算的 packed
  几何检查；最多 8 个分离或严格嵌套实体，允许凹体。相机须在所有实体包围盒外。
- 交点的齐次剪切、共面组/邻面标记与零距离边界策略修复固定棱边样本，不授予全部
  浮点输入或多面角排序的精确保证。
- Raster 提供冻结不透明颜色、粗糙 mip 与逐对象背面厚度近似；其范围与物理光追分开。

完整参数与限制见 [Solid 能力说明](../../../../render/docs/solid-glass.md)、
[Raster 透射说明](../../../../render/docs/raster-transmission.md)及
[作者合同](../../../../editor/scene/docs/material-transmission-authoring.md)。

## Cycles 线性对照

固定来源为本机 Blender **5.2.0 LTS / `fbe6228777e7`**，CPU 渲染、降噪关闭、曝光 0、
Linear Rec.709 EXR。玻璃 closure 采用 **GGX Glass 单次散射**，不是 Multi GGX 或完整
Principled。共计 67 次实际 CPU 渲染：32 次 16² 正面白炉/吸收、32 次 128² 斜视四 seed
参考，以及 3 次 128² / 64 SPP 可视参考。版本、二进制、色彩配置、脚本与 EXR 哈希
保存在运行目录的 Cycles 证明中。

[斜视固定配方](oblique-fixture.json)包含同一闭合 cube、相机、世界尺度、2×2 方向环境、
IOR=1.5 和单位距离吸收色 `[0.8,0.6,0.4]`。以下比较采用每张 **128² / 128 SPP**、
seed 0–3 的四 seed 均值。两种正式 GPU ABI 共 24 个 Job，invalid samples 为 0，
12 对原始输出逐字节一致。

| roughness | 全图线性 RGB RMSE | 中心 32² 平均 RGB 最大通道差 | 两 ABI 原始输出 |
| --- | ---: | ---: | --- |
| 0 | 0.0011527872 | 0.0000196623 | 一致 |
| 0.3 | 0.0039804420 | 0.0011214376 | 一致 |
| 0.6 | 0.0095445441 | 0.0094436827 | 一致 |

固定门为全图 RMSE ≤ `1/16`、中心 `[48,80)²` 均值每通道差 ≤ `1/32`，没有根据输出
更改门、曝光或降噪。结果见 [比较数据](cycles-comparison.json)及
[预先固定的门](cycles-comparison-gates.json)。这些是有限同场景误差，不是完整 Cycles
模型等价或全部场景画质认证。

![Cell 与 Cycles 厚玻璃及粗糙玻璃对照](cell-cycles-glass.png)

该图复制自运行原件 `comparison-02/cell-cycles-glass.png`，源 SHA 在摘要中。
显示使用相同 Narkowicz 与 sRGB 转换；数值门使用未经显示转换的线性数据。

吸收映射按固定官方源码核实：Cycles Volume Absorption 的 extinction 为
`(1-nodeColor)*nodeDensity*objectVolumeDensity`，普通 mesh 的 density scale 为 1。
以 `sigma=-ln(Cell attenuation_color)/distance` 派生
`nodeDensity=max(sigma)`、`nodeColor=1-sigma/nodeDensity`，没有直接把 attenuation RGB
当 Blender 节点 Color。光滑有色白炉的 Cycles 四 seed 均值与独立解析目标各通道差
小于 `3.35e-5`。

## 已核实的验证层

| 层 | 实际结果 | 原件 |
| --- | --- | --- |
| 独立数学 GPU | 629 行，两种生产 shader 来源路径，零错误；原相对 `1/2048`、方向 `2^-15` 与 selector ±2 bins 门保留 | `math-gpu-14/*/independent-check-14.json` |
| 正式斜视 Job | 24 Job，128²/128 SPP，invalid=0；双 ABI 原始结果一致 | `oblique-gpu-09`、`oblique-independent-check-09.json` |
| 几何/介质 Job | 杯体、旋转非均匀、负 scale、IOR=1 杯、同 IOR 嵌套共 5×2 Job；64²/64 SPP；双 ABI 原始结果一致、诊断与 scope 通过 | `geometry-gpu-01` |
| 定向边界 helper | 12 个 dyadic 共边/顶点/擦边/零距离案例，两种生产来源路径；精确预期与输出一致 | `edge-gpu-01.log` |
| Raster 透射 | 正式管线薄片、厚度吸收、覆盖、mip、预算和恢复通过；IOR=1 不模糊、不产生虚假掠射反射 | `raster-transmission-gpu-04.log`、`raster-ior-one-gpu-01.log` |
| Raster 反射 | scalar IOR/specular/clearcoat direct 与 IBL 复验通过；specular maps 的 alpha-linear/RGB-sRGB 测试通过 | `raster-reflection-gpu-02.log`、`raster-reflection-gpu-01.log` |
| 预览宿主预算 | 完整 target forecast 的 2 项 CPU 测试通过；192²/512²/2048² 正式 Raster GPU 分配与回读通过，旧单目标预算拒绝与超尺寸原子性保留 | `raster-transmission/preview-budget-cpu-01.log`、`preview-budget-gpu-01.log` |
| 受影响 lib | 782 passed，46 ignored | `affected-lib-02.log` |
| 材料 integration | 格式 11、导入 17、作者动作 10 passed | `material-extensions-final.log`、`material-import-final.log`、`material-author-final.log` |
| Arena snapshot | 27 passed，2 ignored；141 项未由本次筛选运行 | `arena-snapshot-final-02.log` |
| 共享 wasm | 受影响共享包 compile check 通过；没有浏览器运行结论 | `shared-wasm-final.log` |
| 旧不透明 raw | **8 个**固定 opaque full Pixel80：旧 Material30 v7 与 neutral Material32 正式 Job 逐字节一致 | `legacy-raw-final-01.log` |
| 正式作者项目 | 无窗口 Apply、保存、只读重开通过；来源未降格为手写 fixture | `formal-source-01/create-project-01.log`、`create-proof-01.json` |

Raster reflection 的 `gpu-01` 整次命令是 **1 passed / 1 failed**：maps 子测试已通过，
scalar 对照 fixture 的光照信号不满足原门。保留失败原件后，修正 fixture，门未变，
scalar 在 `gpu-02` 重新通过。本记录没有将 `gpu-01` 整次命令写成通过。

本轮旧 raw 收据是上述 **8 个 opaque 案例**，没有重新执行历史 84 份 coat/Thin 语料。
helper 中的两种 shader 来源路径也不能冒充正式场景完整 C4/E8 绑定；正式 Job 一行
另行给出这一层证据。

## 正式配方与待补齐项目

[正式来源配方](formal-source-fixture.json)是 128² / 64 SPP、有色粗糙 cube、白环境、
相机 `[3,2,4]`、正交 half-height 1.8。它与 half-height 1.35、方向彩色环境的线性比较
fixture 是两个明确场景，不能混用输出或归因。

无窗口正式项目为运行目录下的 `formal-source-01/project-01/SolidGlass.cell`，recipe
asset 为 `asset:01a12886-2d64-7ef1-8217-5af38a859b6f`。

正式 CLI 完成两 ABI × EXR/PNG 共 4 Job，128² / 64 SPP、invalid=0，GPU validation、
OOM 与 internal scope 均通过、无在途帧。两个 EXR 逐字节一致，两个 PNG 逐字节一致；
独立解码的线性 float32 全部有限、非负且 alpha=1，独立显示转换与 PNG 最大差0 LSB。
原作者项目和执行时源码 seal 保持。详见 [CLI 摘要](formal-cli.json)。应用 CPU 定向测试
另通过85项，5项显式 ignored GPU 未执行于该命令。

Native15 首次打开真实 RoughGlass 材质时，确认暴露原预览宿主只为单 HDR/depth 目标
设置上限的问题，实际报告 `view transmission targets` 预算不足。应用已正常退出，
该失败作为集成回归保留。现已增加共享 `StaticViewLimits::for_preview` 完整目标估算，
材质预览、模型预览和资产缩略图三个 frontend 宿主改用同一入口。估算覆盖主 HDR/depth、
selection mask/filter、不透明透射 mip 链和两张透射深度，使用 checked 算术：
HDR/postprocess 上限为 `24×edge² + 8×Σ mip_edge²`，depth 上限为 `12×edge²`。
这只设置每 view 上限；实际分配仍须经过设备/consumer 账本与在途 FramePins 保活。

实际 GPU 回归在 192²、512²、2048² 完成玻璃预览，中心 RGBA 均为 `[226,226,226,255]`；
也检查超尺寸拒绝不改变已成功 view 的 stats，并用旧单 HDR 目标上限复现原预算失败。
CPU 另核对完整 ViewGraph 字节、非2次幂尺寸、零尺寸及 checked overflow 拒绝。
这些验证关闭了离屏预算回归，**Native16 实际窗口与重开仍 pending**，不能用离屏
分配和单像素回读代替最后的应用验收。

实际 Native16 已通过材质球 Raster、吸收色/距离 Draft、Cancel 恢复、一次 Apply、保存和重开。
确认保存的 Material 作者版本只增加一次，吸收色 `[0.75,0.6,0.4]`、距离2和实体模型均保留。
该材质编辑使用验收副本；Model/Recipe 的精确材质 pin 继续引用原 `[0.8,0.6,0.4]` / 距离1。

原配方正交相机的无限 far 不在当前 Raster 深度投影范围内。验收副本通过正式 GUI 一次
Apply 改为 far100后保存，实际 Raster 显示白环境下的有色 cube；原 CLI/Cycles 参考保持。
随后实际窗口 Trace 完成128² / **64/64 SPP**、Off降噪，并显示有色粗糙玻璃。
日志直接确认 C4 / Solid key8 / THIN0-COAT0-SOLID1；正常退出回执已记录。
见 [窗口与作者收据](native-author-and-window.json)。

本轮采用生成在运行目录的窄日志 Host 调用原 `cell_editor::run`，以记录真实管线分支。
它没有注入作者数据、UI状态或图片。窗口截图可在任务历史核对，本仓库未声称保存了
单独 Native PNG。窗口异常计数没有单独导出，零 invalid 结论来自前述 CLI 与完整 Job。

先前两次窗口首次 Metal 创建管线的长等待和未经归因的进程退出已保留原始堆栈/日志；
最终构建在重启后完成。不能将这次成功写成已修复驱动冷编译原因或稳定时延验收。
另外，匹配Native八storage和LINE设备的C4离屏16²/4SPP回归实际通过，总观测2.93秒，
但无兼容Surface，仍不是完整窗口或冷编译性能基准。

最后的Inspector12项、共享wasm、变更Rust格式、539篇文档与差异检查通过。本地提交号由最终交付与包含本页的 Git 历史给出；推送、合并与部署不在本轮授权范围。

## 可复核命令与限制

下列是本轮运行入口；Cargo 使用 `--locked`，专用缓存位于运行生成物目录，GPU 验证
由主代理串行调度。精确 archive 二进制、命令数组、输出目录及原始日志 SHA 见摘要。

```sh
cargo test --locked -p render -p cell_3d -p cell_3d_tools -p scene_editor -p asset_preview \
  --features render/pathtrace,asset_preview/pathtrace --lib -- --test-threads=1
cargo test --locked -p render --features pathtrace --test pathtrace_solid_jobs \
  solid_oblique_cycles_jobs_two_abis -- --ignored --exact --nocapture
cargo test --locked -p render --features pathtrace --test pathtrace_solid_jobs \
  solid_concave_transformed_and_nested_jobs_two_abis -- --ignored --exact --nocapture
cargo test --locked -p render --features pathtrace --test pathtrace_solid_intersections \
  solid_shared_edge_vertex_tangent_and_exact_zero_gpu -- --ignored --exact --nocapture
cargo test --locked --manifest-path arena/raytrace/Cargo.toml --lib snapshot -- --test-threads=1
cargo check --locked --target wasm32-unknown-unknown \
  -p render -p cell_3d -p cell_3d_tools -p scene_editor -p asset_preview \
  --features render/pathtrace,asset_preview/pathtrace
```

需要 fresh output 的 Job/helper 命令分别使用 `CELL_SOLID_JOBS_OUTPUT`、
`CELL_SOLID_EDGE_OUTPUT`，不得覆盖已封存运行原件。Cycles 采用本机官方 Blender
`-b --factory-startup --python` 入口、CPU 和固定 OCIO 配置；全部产物留在运行目录。

这些原生 GPU 收据来自 Apple M4 / Metal，不证明浏览器 WebGPU、其他平台后端、
性能预算、完整焦散收敛、dispersion、scattering/SSS、各向异性或完整 Principled 支持。
有限 f64 资格与补偿交点不是 all-float 精确嵌入认证。Raster 的冻结不透明快照无法
准确表示后绘制玻璃、嵌套、内部多次反射或全部透明阴影。
