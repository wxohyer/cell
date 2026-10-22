# Web 蓝图拖动的完整帧边界

2026-10-21。用户报告在 447 节点、481 连接的蓝图中拖动节点时整个界面短暂变黑或变白，
小图没有同样现象。本次修复共享 Host 的两个资源延期边界，不修改蓝图作品格式或拖动 Command。

## 机制与修复

1. 静态蓝图可将节点烘焙到外部 GPU 图层，节点拖动时切换为 CPU 节点绘制。新主 UI mesh
   因在途提交压力准备失败时，原 Host 仍执行最新 producer，可能把旧主 mesh 与新图层混用。
   现在主 UI 准备未成功就保留上次呈现画面，不执行新 producer，也不消费新图像退休队列。
   completion polling 同样遵守退休边界；字体终止故障仍允许清理。
2. 原 Host 在 producer、共享上传 pump 与资源 pin 之前取得 surface texture，后续资源拒绝
   可能放弃这张已取得的画布。WebGPU 会自动呈现当前 drawing buffer，wgpu Web 后端的
   `present` 不承担原生交换链的显式呈现语义。现在先完成准备和最终提交检查，再执行 Web
   延迟 configure、取得画布和完整绘制，减少延期路径呈现未绘制画布的风险。

Native 保持原来的 producer 前取得 drawable 顺序。Web 若晚取得画布时暂时失败，仍提交
已准入的离屏编码并安装原退休通知，再报告 surface 不可用；不能丢弃已经编码的 Trace batch。

依据为本仓库 `eui_winit/src/lib.rs`、`frontend/blueprint/src/blueprint_surface.rs`、
`frontend/blueprint/src/blueprint_paint.rs` 与锁定的 `vendor/wgpu/src/backend/webgpu.rs`。
浏览器 drawing buffer 生命周期见 [WebGPU Explainer](https://gpuweb.github.io/gpuweb/explainer/#canvas-configuration)。

资源退休继续使用原 `UiPreparationRetry` 与 queue completion 唤醒，不增加无条件 RAF；
不扩大提交配额，也不禁用蓝图 GPU 缓存。producer 仍应遵守共享预算，最终检查不是跨线程资源预留。

## 验证与限制

测试及浏览器操作使用 GPT-6.1 sol low。真实 GPU 回归强制填满在途槽，检查准备拒绝时
producer 不运行、旧合成目标和 external target 像素保持，以及退休后恰一次恢复并呈现匹配的新内容。
具体结果和最终浏览器采样记录保存在本机
`/Volumes/App/codex/cell-blueprint-web-flicker/`，交付说明分别列出编译、测试与实际界面结果。

隔离 Web 课件通过正式目录导入，以原 446 节点课件经 UI 添加孤立 BeginPlay 达到 447/481。
第一次旧版本逐步截图采样的 12 帧未复现全屏黑白；不能以此否定用户报告，也不能把离屏 GPU
回归等同于实际浏览器闪烁频率或显示器扫描验收。原用户标签未用于后续压力测试。

独立同浏览器 WebGPU 最小实验确认：红色已提交画面后，下一 RAF 仅调用 `getCurrentTexture`
而不提交绘制，下一帧变黑；不取得新 texture 的对照保持红色。证据为本机
`webgpu-red-submitted.png`、`webgpu-acquire-no-submit.png`、`webgpu-no-acquire-preserved.png`
和 `webgpu-semantics-run.txt`。这是浏览器自动呈现机制的实证，不等于已在课件自然拖动中捕获同一触发帧。

最终自动回归：Apple M4 / Metal 真实 GPU 9 项通过，CPU 74 项通过（9 项 GPU 用例在普通
CPU 入口中 ignored，已另行串行执行），共享 wasm 检查通过，保留既有 1 条平台 warning。
其中无 drawable 的离屏提交回归读回红色，completion=1、abandonment=0、readback wake=1，
所有 pins 退休；不以离屏测试冒充实际浏览器 swapchain。结果见本机 `qa-final3-summary.json`。
最终 Web 资源为 `cell_editor-b8fce654d07cdfb2_bg.wasm`，页面／JS／Wasm HTTP 200 且匹配 dist，
记录为 `qa-final3-http.json`。

修复版实际 Web 回归使用同一隔离副本，恢复原有 447 节点后，为便于导航又通过 UI 添加一个
孤立 BeginPlay，最终 448 节点／481 连接。连续 120 次鼠标移动耗时 4.048 秒，CDP 被动采样
123 帧，外围界面黑／白帧指标均为 0，canvas 尺寸 setter 和 context-lost 记录均为 0；
Escape 后再释放鼠标，节点回原位。DPR=2，backing=3420×1972，client=1710×986，
高度与用户截图不完全相同，不宣称像素级相同条件。证据为 `fixed-summary.json`、
`fixed-frame-060.jpg`、`fixed-before-drag.png` 与 `fixed-after-cancel.png`。
重开过程中曾出现一次自动化标签转到 `about:blank`，重开后完成回归，未确认应用侧原因。
