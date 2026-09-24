# 场景资源渐进显示

场景编辑器使用 [SceneLoadPlan](../../../editor/scene/docs/progressive-scene-loading.md) 分批消费完整已授权的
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

## 分段 GPU 接线

ScenePreview 的正式 Static 路径只调用 `begin_streamed_update`、按共享 CPU 余额调用
`prepare_streamed_uploads`，再通过 `finish_streamed_uploads_with_budget` 接受 fence 完成的候选。
本视图不调用 scheduler pump；Host 在所有 producer 后统一 pump 一次。CPU 余额小于最小顶点粒度
时传 0；实际打包字节立即报告给同一 FrameResourceBudget。

作者/动画求值、CPU residency、GPU 资源接受和成功编码的显示 projection 分开保存。
GPU 候选未完成时使用已接受的旧材质、机械姿态和 `SceneEffectsFrame`；该帧通过 Arc 冻结 FX 与资源，
相机重绘不混入较新 CPU 样本的火花或锚点。拾取使用最后成功编码的 projection/source，避免资源虽已
GPU commit、但本帧额度不足尚未画出时命中新对象。高亮始终匹配本次 renderer 接受的 draw identity。
CPU descriptor 更新不会过早驱逐仍显示的旧几何拾取依赖；新图像成功编码后才退休。

视图/阴影动态数据按 `estimated_dynamic_upload_bytes` 先预留，FX 使用
`prepare_managed_with_budget`；两者和 queued 静态资源消费同一 Host allowance。CPU 与 FX 待办、暂时
额度不足共同投影到 FrameDemand。单次 material/pose commit 大于整帧上限时记录源/资源/质量/budget
签名的拒绝，普通动画 tick 不重复准备；源、预算或显式 seek/显示请求变化后才重试。

较丰富的请求模式在相应 GPU demand 就绪前不会采样尚未上传的贴图；旧着色保持到接受。
跨 Project/Scene/device 时清除旧 accepted 状态和旧图像，不能以保留预览为由显示外国作用域资源。
正式 UI 只接收 sealed CPU 数据，不执行 fallback 解码；小型测试和离线 procedural 来源在 CPU 准备
阶段规范解码，再由 `PreparedResources::from_verified` 聚合，lookup 仍检查 descriptor fingerprint。

Metal 回归以 4 KiB/frame 分批上传新 MatCap：Pending 像素与旧材质/FX 完全一致，旋转相机仍改变旧图，
提交后变为新材质且不额外采样；另以 100 B/frame 拒绝 240 B commit，连续播放 tick 不重复求值/准备，
提高预算后恢复。固定初始化和尚未迁移路径的上传是否纳入 rate 计数由 Host/各 producer 的覆盖表说明，
这些回归不把逻辑额度当作驱动全部传输或显存使用量。

独占运行开始时 `EditorDocuments::suspend_gpu_preparation` 取消各 Scene 未接受的 Static/FX 上传句柄，
释放未完成 CPU packing 的所有权；共享任务的其他消费者仍保留。已接受/已显示投影、FX、图像与时钟不清空。
清除待提交请求键后，同一 source 在 Stop 恢复时可重新准备，且不强迫动画再次求值。显示和拾取投影还按
`renderer.scene_draw_identities` 过滤，选中零缩放的动画节点不会把未绘制的 identity 放进高亮 mask。
