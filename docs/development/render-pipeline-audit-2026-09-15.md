# 渲染整合源码审计 · 2026-09-15

状态：只读审计完成，问题尚未实施修复。工作树 `worktrees/1c59/Cell`，基线 `efae72c`，detached HEAD。
禁用失效的 Git fsmonitor 后确认开始时无文件修改。未改 Rust、WGSL、Cargo 或项目作品。
实施方案见[渲染整合与场景运行计划](render-pipeline-integration-plan.md)。

## 1. 范围与证据口径

本轮追踪 Scene、Model、Material、Effect、Gaussian、Thumbnail 的正式入口，覆盖授权读取、依赖展开、
CPU 解码、GPU 准备、缓存、预算、绘制、时钟、文档激活与工作区合成。通过三个独立审计分支交叉复核。
这不是全仓逐行证明，也不是一次运行时性能基准；下列读写/分配/调用条件为源码事实，耗时、峰值内存和帧率仍待测。

未发现可以据此判定为 P0 的数据损坏、越权或已发生的 GPU OOM。P1 表示必须优先处理的正确性、无界增长或主要交互风险；
不使用未经测量的百分比或理论上限冒充实际故障。

## 2. 优先问题

| ID / 优先级 | 源码结论 | 证据与影响 | 修复边界 |
| --- | --- | --- | --- |
| A01 / P1 | BaseColor 仍读取、解码、上传完整 PBR 贴图 | [resource_snapshot.rs](../../editor/scene/src/resource_snapshot.rs) 73–80、152–165、579–614；[asset/mod.rs](../../three_d/src/asset/mod.rs) 200–211；[scene.rs](../../render/src/three_d/scene.rs) 631–680、899–917。显示选择发生在资源准备之后，关闭光照没有减少 MR/normal/AO/emissive 驻留 | 把完整作者/引用验证与当前显示所需 payload 分开。不能通过少验证身份、UV 或摘要来加速 |
| A02 / P1 | 各视图拥有独立 GPU 缓存，没有设备总账 | [scene.rs](../../render/src/three_d/scene.rs) 181–207；[scene_preview.rs](../../frontend/scene_view/src/scene_preview.rs) 318–335；[model_preview.rs](../../frontend/asset_preview/src/model_preview.rs) 155–178；[material_preview.rs](../../frontend/asset_preview/src/material_preview.rs) 127；[effect_preview.rs](../../frontend/asset_preview/src/effect_preview.rs) 167。相同资源跨 renderer 重复准备，局部预算不能限制合计 | 共用设备服务与消费方租约，保留每场景/视图工作集限额 |
| A03 / P1 | 蒙皮 palette 每次 update 重建且未计入预算 | [scene.rs](../../render/src/three_d/scene.rs) 53–54、755–771、1141–1159；[mod.rs](../../render/src/three_d/mod.rs) 44–62。每份固定 256×64 = 16KiB，临时 cache 只在本次 update 内共享；不同 pose 累积可绕过 geometry/texture 限额 | 增加 skin/dynamic bytes 准入和统计，跨 update 复用不变 pose；不同实例的 pose 仍须隔离 |
| A04 / P1 | Picker 缓存保留旧几何版本，没有总预算与正常淘汰 | [picking.rs](../../three_d/src/picking.rs) 179–182、214–217、399–405；[scene_editor/picking.rs](../../editor/scene/src/picking.rs) 19–48；[scene_preview.rs](../../frontend/scene_view/src/scene_preview.rs) 41。单 primitive 解码限额不能限制长期多版本累积 | 先 prune 当前投影不再引用的 key，加 bytes/entries 上限；后续接共享 CPU 几何缓存 |
| A05 / P1 | 静止、暂停或停止后，Scene 仍可能完整求值和更新资源 | [scene_preview.rs](../../frontend/scene_view/src/scene_preview.rs) 348–365 的条件包含 `self.playback.is_some()`；[editor_documents.rs](../../app/cell_editor/src/editor_documents.rs) 617–624 会建立预览钟。相机或 UI 重绘可触发不变动画/特效重采样、投影克隆、renderer.update | 使用资源/时间/clip/Draft 的评价 key；相机变化仅更新视图及相机相关排序 |
| A06 / P1 | 首帧等待完整图，异步 I/O 后还有集中同步解码/上传 | [resource_snapshot.rs](../../editor/scene/src/resource_snapshot.rs) 128–233；[project_controller.rs](../../app/cell_editor/src/project_controller.rs) 1517–1540、2739–2783；[model_previews.rs](../../app/cell_editor/src/project_controller/model_previews.rs) 455–481；[scene.rs](../../render/src/three_d/scene.rs) 555–708。一个资源慢会延迟整幅场景，GPU 回调还承担批量 CPU 工作 | 先分离 descriptor / readiness，再按可见资源分批 decode/upload；保留上一有效画面 |
| A07 / P1 | MatCap 非均匀贴图映射错误 | [static_preview.wgsl](../../render/src/three_d/static_preview.wgsl) 63–66、118–130：世界法线直接用于 MatCap UV；同一 MatCap 又被 mesh UV 与法线 UV 采样连乘。[scene.rs](../../render/src/three_d/scene.rs) 883–897 将 MatCap 绑入 base_texture | 视空间映射、一次捕获贴图采样；用非均匀 MatCap、相机绕转、无 UV 几何做 GPU 回归。旧测试注释称纯红，但浮动贴图已切到四象限；原红色期望恰好掩盖二次采样，R01会修正该期望 |
| A08 / P1（新功能前置） | 普通覆盖层不会挂起底层 UI/预览 | [application_layer_host.rs](../../eui/src/widgets/application_layer_host.rs) 81–119 仍 layout/render content；[editor_documents.rs](../../app/cell_editor/src/editor_documents.rs) 1046–1059 只看组 bounds；[ui.rs](../../app/cell_editor/src/ui.rs) 2388–2404、2471–2487、3074–3083 仍 tick、启动缩略图并 encode | 新增通用独占工作区展示和明确 Visible/Covered/Suspended 调度；不能只画黑色遮罩或 Modal |
| A09 / P2 | 过期读取结果被拒绝，但无用读取仍继续 | [project_controller.rs](../../app/cell_editor/src/project_controller.rs) 1320–1327、1535；[model_previews.rs](../../app/cell_editor/src/project_controller/model_previews.rs) 275–287。递增 generation 不等于取消工作，串行读任务还会阻塞前台需求 | 接现有取消 token / 优先级。只读任务可协作退出；作品写 Command 的完成回执仍必须消费 |
| A10 / P2 | 缩略图另建 GPU Device，不能直接共用视口 GPU Handle | [asset_thumbnail.rs](../../frontend/asset_preview/src/asset_thumbnail.rs) 155–197 创建 Instance/Adapter/Device/Renderer | CPU 准备仍可后台执行，GPU 缩略图任务迁入主设备低优先队列；Headless Host 允许显式独立设备及自己的总预算 |
| A11 / P2 | 材质工作室加载随后会被替换掉的模型原材质贴图 | [material_previews.rs](../../app/cell_editor/src/project_controller/material_previews.rs) 348–355；[material_preview.rs](../../frontend/asset_preview/src/material_preview.rs) 322–326 | geometry-only 模型需求，另加载被预览的材质；复用 A01 同一需求机制 |
| A12 / P2 | 每次 encode 重建批次、处理全部 draw、上传全部实例；构造器预建大量未用管线 | [view.rs](../../render/src/three_d/view.rs) 467–539、624–678、736–760；[scene.rs](../../render/src/three_d/scene.rs) 337–350；[outline.rs](../../render/src/three_d/outline.rs) 91–105 | 先测正常路径，再增加脏区上传、粗粒度可见性及设备管线缓存；不能把缓存命中微基准当实际帧收益 |

A03 中大量独立 pose 可以推导出很大的理论分配，但本轮没有测到该内存峰值。
A07 是已有 Material MatCap 路径的问题，不代表当前 Scene 默认已经使用全局 MatCap 显示覆盖。

## 3. 应保留的已有能力

- `RenderContext::shared_device()` 已有共享设备所有权身份，但这不等于资源去重，见
  [context.rs](../../render/src/core/context.rs) 9–15、45–49。
- Scene/Asset snapshot 已有冻结 Catalog、精确版本、每次授权、摘要/块校验以及结束重验；
  Scene completion 会核对 request generation、项目、场景与 revision，见
  [resource_snapshot.rs](../../editor/scene/src/resource_snapshot.rs) 224–233、520–542、636–669，
  [project_controller.rs](../../app/cell_editor/src/project_controller.rs) 2739–2770。缓存命中不得绕过这些检查。
- 读取失败可保留旧 Scene 画面；过期画面不能作为编辑事实来源，见
  [project_controller.rs](../../app/cell_editor/src/project_controller.rs) 1242–1274。
- `TimeSample / PlaybackGroup` 已与 GPU encode 次数分离，暂停时不推进时间；
  [runtime/mod.rs](../../three_d/src/runtime/mod.rs) 可复用，不能再建按 wall clock 自走的效果时钟。
- Model/Effect 非活动标签已有暂停/释放行为，见
  [model_document.rs](../../frontend/asset_preview/src/model_document.rs) 207–213，
  [effect_document.rs](../../frontend/asset_preview/src/effect_document.rs) 133–139。
  问题在于“被运行层覆盖”尚未进入可见性合同，不是所有后台页无条件继续播放。
- PBR 五贴图、工作室 IBL、曝光、HDR 显示变换、Mesh/FX/Gaussian 的正式预览已经存在。
  投影阴影、Bloom、AO 与可执行通用 Render Graph 尚未存在，不能用开关冒充实现。

## 4. 当前管线与运行语义

[view.rs](../../render/src/three_d/view.rs) 694–857 的真实实现为固定编码顺序：环境背景、Opaque/Mask、
网格、排序的 Blend、线性 FX/Gaussian 扩展、选择遮罩、显示映射、编辑叠层，最后由 Host 合成 EUI。
FX/Gaussian 与透明 mesh 没有跨类别统一排序；整合初期必须保留已知限制和颜色合同，不能仅改名为 Graph 就宣称解决。

`ShadingMode::{BaseColor, Scene, MaterialPreview}` 把着色与光源来源混在一个枚举，见
[lighting.rs](../../render/src/three_d/lighting.rs) 9–28。质量档、视图用途、成本策略尚未形成独立正式输入。
`ShaderPool/HandlePool` 目前只是简单容器，也不构成有准入、淘汰、设备代次和提交生命周期的资源服务。

Scene 当前按钮只是预览动画与特效。作者 Animator 有 `controller/autoplay`，但
[scene_effects.rs](../../frontend/scene_view/src/scene_effects.rs) 314–343 只取 clips/speed。
独立 Blueprint 文档运行态也不是 Scene 组件运行态，见
历史 [blueprint_runtime.rs](https://github.com/wxohyer/cell/blob/dac1293870b70aa9d08b320993061f22322f9d3d/frontend/blueprint/src/blueprint_runtime.rs) 9–35、84–105（P6 已删除该文件；现行执行归属见
[执行内核说明](../architecture/blueprint-execution-kernel.md)）。
因此新 Run 必须建立运行会话，首批明确支持 Animator/Effect；不能宣称已经运行任意脚本、物理或音频。

Gaussian 的不可变数据可共享，但排序、相机及实例缓冲应按 view/提交隔离。
[gaussian.rs](../../render/src/gaussian.rs) 137–168 当前会对自身缓冲 `queue.write_buffer`；
直接把同一个 GaussianRenderer 借给两个视图可能产生相机覆盖，不能机械复制静态几何共享方案。

## 5. 文档漂移

| 文档 | 漂移 | 处理方式 |
| --- | --- | --- |
| [三维渲染设计](../architecture/three-d-rendering-system.md) 第1、2节 | 仍把已退役的 `render::graph/Playground` 当现有事实，把现已存在的 three_d/effects 标成拟建 | 加当前审计说明；保留其配置、依赖图、色彩和资源生命周期的目标合同，以新分步计划推进 |
| [静态场景快照](../../editor/scene/docs/static-scene-snapshot.md) | 描述早期静态里程碑，含拒绝 SkinnedMeshRenderer 的旧限制 | 标明历史阶段适用范围；运行/渐进资源设计以当前代码为基线，不另造静态/动态平行读取器 |

## 6. 实施前应记录的基线

固定同一机器/Adapter、窗口像素、渲染策略、源码与资源版本。至少覆盖真实内燃机、两 Scene 共用一模型、
Scene+模型+材质预览共资源、反复换模型 revision、多个蒙皮 pose、一个慢/坏资源和 Gaussian 双视图。

分别记录 descriptor/payload 读取字节、decode/upload 字节、首次占位/首个真实物体/完整质量耗时、
CPU prepare/encode、可用时的 GPU timestamp、每 view/scene/device 工作集和峰值、隐藏视图的 tick/paint/encode。
首轮不预设“快 X 倍”；先用计数证明减少了什么，再用相同场景说明实际交互改善。
