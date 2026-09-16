# 场景资源渐进显示

场景编辑器使用 [SceneLoadPlan](../../../scene_editor/docs/progressive-scene-loading.md) 分批消费完整已授权的
作者和 descriptor 图。Project/Scene 正文、Undo、Revision 仍由 ProjectSession 管理。

## 调度与身份

`project_controller/scene_loading.rs` 把 descriptor 和 payload 工作派到现有 ProjectTaskHost。
每批有独立 receipt，所有批次共享一个 generation OperationContext；消费 receipt 后重新挂接 token。
切 Project、Scene、作者版本或显示需求会取消 generation。迟到作者 Command 仍按正式发布路径消费。

Descriptor refresh 保持 root author-read 优先级；后续 payload 队列只请求 background poll，
不在批次之间占用作者命令准入。Blueprint/UI 作者读取仍排在 payload 前面。
独占运行可调用 `set_scene_payload_loading_suspended` 停止隐藏视图的新 payload 批次和对应 poll 需求；
已发回执与 descriptor 刷新继续处理。`has_pending_author_operation` 只豁免显式标记的纯 Scene payload 读取，
不会把未知命令结果或未完成作者操作视为可取消读取。
默认每批 4 项任务、16 MiB payload；仅在计划明确报告无法推进时，才提高下一批后台 IO 额度，
且不得超过 Scene 总量上限。这不是 GPU 每帧额度，也不隐式放行超额的首个 blob。

Web 每项任务间等待 setTimeout Promise，交还浏览器 input/paint 事件循环；Native 在工作线程执行。
单个大型 Model/Texture 内的同步解码仍需后续拆分，尚不承诺严格的单任务毫秒上限。

## 显示与动画

EditorDocuments 两个安装入口比较 residency_generation。ScenePreview 保留完整的动画求值 projection，
通过 `retain_ready_draws` 生成显示副本；集合和需求均未变化时，不重复执行 static renderer 资源准备。
拾取只检查显示副本，避免命中尚未显示的模型。

动画求值键不包含 residency_generation。相机、暂停期间资源到达和显示切换不会推进时钟。
SceneEffects 先求值纯效果帧，再将已 Ready 的资源绑定到渲染输入；`refresh_resources` 不重新采样帧。
一个 effect 缺少资源时，其他效果和机械模型继续显示。依赖资源的效果 fit 部分会延后；再次 Fit 可使用完整数据。

## 失败与验收

Pending/Failed payload 提示独立于会禁用属性编辑的 scene.error。权限、身份、Session 或作者改变仍使
整个 generation 失败。先消费错误 receipt，再清理 token，防止把权限错误误判为取消并持续重试。

Controller 回归覆盖 descriptor 先安装、payload 后出现、作者历史不变、批次间作者 Command 抢先执行并
取消旧 generation。CPU FX 回归覆盖冻结帧的资源重绑定；暂停场景 Metal 回归增加 Pending → Ready，
验证时钟和动画/FX 求值次数不增加。编译与这些回归不代替完整浏览器交互或真实工程视觉验收。
