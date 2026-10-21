# 渐进 Scene 资源读取

`SceneLoadPlan` 把完整作者与 descriptor 图和后续 payload 就绪度分开。
原有 `SceneResourceSnapshot::load/load_with_demand/load_with_cache` 保留严格全量行为，内部消费同一计划；
任一 payload 失败仍返回错误。新宿主可按批次取得部分就绪的只读快照。
读取入口使用 `SceneSnapshotRequest` 携带项目、发布版本、完整加载预算和取消 Context；
显示需求、前一快照与共享缓存仍作为独立参数，不改变请求的授权和预算边界。

## 正式入口

1. `SceneLoadPlan::describe`：冻结 Project/Scene/ProjectRevision、作者版本与全文、Catalog 版本映射；
   验证全部 descriptor、manifest、依赖图、Scene/Prefab/FX 关系与资源总量预算，然后再次读取作者。
   此函数成功返回前不发布任何不完整 descriptor 图，也不读取 payload。
2. `plan.snapshot()`：包含完整作者 Scene、完整 projection，以及每个资源的 `readiness`。
3. `plan.step(port, budget, previous)`：读取/验证有界 blob 作业及执行资源 CPU 准备；返回实际进展。
   `step_with_yield` 允许宿主在每项工作前和 CPU 准备后插入真正的异步让步。
4. `snapshot.ready_projection()`：只保留模型和显示所需材质贴图都 Ready 的 draw；不会修改完整 projection
   或作者 Scene。`effect_resources_are_ready(version)` 供宿主单独延迟尚未就绪的 FX 实例绑定。
5. `is_complete()` 包含局部 Failed 的终态；`into_complete_snapshot()` 是严格兼容出口，会拒绝任何 Failed。
6. `request_demand` 在原 descriptor 图上追加此前未请求的贴图任务，先校验合并后的预算；已 Ready 的
   模型和贴图保持原 Arc。需求只累加，降低显示质量不减少驻留资源。
7. `reuse_residency` 将旧计划中版本和完整 descriptor 均相同的已验证数据转移到重新授权的新计划。
   变换等作者修改仍读取新的作者输入，但首个发布快照就包含原来 Ready 的资源，无须重新分批加载。
8. `resume` 给未关闭文档的计划安装新的读取 context；后续批次仍核对原作者/项目基线及资源身份。

`SceneResourceReadiness` 包括 Pending、Ready、NotRequested 和携带原始错误的 Failed。
Readiness 描述该资源自身 payload；`ready_projection` 和 FX helper 才执行相应显示依赖检查。
为了兼容现有手工构造的完整快照，空 readiness 表表示旧的全量输入。计划始终填充完整表。

## 字节、调度与限制

`SceneLoadStepBudget.max_payload_bytes` 限制本批获准的 blob 描述长度总和；已在该快照中的 blob 不重复收费。
外部共享缓存和 previous 命中按描述长度保守预留，因此实际成功读取的 payload 不超过获准额度。
`max_objects` 对每次 blob 读取/验证和每次资源 CPU 准备各收一个名额。元数据重授权检查单独计数。

当前 QueryPort 只支持整 role blob 读取。大于剩余额度的任务被跳过，其他可容纳任务仍可推进；
若完全不能推进，返回 `minimum_required_payload_bytes`。不会偷偷放行首个超额 blob，也不会内部无限重试。
宿主可以明确批准更大的后台 IO 批次；这个限额不等同于 Render 的每帧 GPU 上传限额。
`prioritize_resources` 只重新排列当前待办队列；宿主可在每批前按可见需求重新排序。
最后一个 blob 完成的资源优先进入 CPU 准备，避免被下一个慢 IO 挡住发布。

这一阶段仍以完整 Model/Texture 为 CPU 准备单位。一个资源内的大 primitive/mip 同步解码尚未拆段，
GPU 上传也不由本 API 执行。Native 宿主应放到受控 read worker；Web 应通过 `step_with_yield` 提供
macrotask/帧让步。默认 `step` 的 ready future 不能被宣称为浏览器线程让步；descriptor 阶段也尚未分步。

## 身份、权限与失败

每批前后核对 ProjectRevision 和完整作者文档；每批实际使用某个资源前重新授权其精确 content 身份，
并与冻结 Catalog 的版本、摘要及长度比较，缓存命中同样执行。`SceneSnapshotReadPort::reauthorize_resource`
默认重新读取完整 content header 并校验；持有同一不可变输入来源的冻结 Reader 可在实际摘要证明后
复用描述符证明，但每次仍核当前项目、作者游标规则与完整资产组权限，不以缓存命中授予读取权限。
`SceneSnapshotStats.resource_checkpoints` 记录已接受的精确检查次数，包括零新读取字节的检查。
重复 checkpoint 实际新读取的字节计入
`SceneSnapshotStats.authorization_bytes_read`，与完整 descriptor 图的字节限额分开，但仍受总 OperationContext 限制。
调度／重试 Reader 包装器必须显式转发 `reauthorize_resource` 到内部 Reader，并保留原参数、
Context 与取消／Busy 规则；仅转发 `read` 会重新落入默认完整 header 路径，丢失内部不可变来源证明。
完整根作者 checkpoint 仍单独计入相同的授权字节统计，不能把“资源 header 零新读取”写成总授权字节必为零。

Model 完整 metadata 与角色使用索引首次触达时惰性建立，封闭证明持有精确的不可变
`Arc<AssetDocument>`，后续小批次复用该证明；替换另一个 Arc 不继承旧证明。每个 blob 的摘要、
角色、长度及 typed 使用范围仍逐项检查。元数据证明不是 Project 权限或 payload 校验的替代；
Busy 时可保留该不可变证明，但候选 residency、已接受的读取统计与任务游标仍在批次末复核后一次安装。
`SceneLoadProgress.payload_metadata_validations` 仅报告这次成功批次中新构造的证明数；
`plan.metadata_proofs_built()` 是诊断用的实际累计成功证明构造数，包含 Busy 批次已做而未发布的工作。
因此 Busy 恢复后，后续成功批次可以报告 0 次新构造，不能用它单独表示整次加载的实际 metadata 工作。

取消、权限、身份错配、作者/项目改变、Session/预算错误属于 fatal：计划中止且保留上一次已发布快照。
只有 payload 的 NotFound、校验失败或规范 CPU 内容解码失败标记为该资源 Failed；独立资源继续加载。
错误终态不自动重试。切项目、换作者由宿主取消旧 context 并创建新计划；显示需求扩展复用原计划，
切换文档保留已完成或尚未完成的计划，返回时续载。宿主还需核对自己的
request generation，不能把迟到结果安装到新视图。

批次候选只复制 Arc 支持的 residency maps，不为每个 blob 复制整个作者文档和 projection。
最终作者复核成功后才一次安装候选。`residency_generation` 只在批次实际推进后增加；它是显示缓存版本，
不写项目、不改变 dirty/Undo，也不应进入动画时间求值键。部分快照始终保留共享 CPU cache 的计费所有者。

## 宿主接线

EditorDocuments 必须把 residency_generation 加入快照替换条件。ScenePreview 资源准备键应包含它，
而动画/FX 逻辑求值仍使用作者、clip、时间和 Draft。尚未就绪资源只影响显示，不应清空作者实体树。
宿主需保留前一批 Arc 快照供绘制；下一批 worker 的 pending future 不要求主界面等待。
隐藏视图、优先级、公平调度、FrameDemand 和 GPU 上传额度属于后续应用/渲染接线。

`scene_editor/tests/resource_snapshot.rs` 覆盖 descriptor 先完成、字节背压、慢资源前已有物体可见、
坏/缺 payload 隔离、权限/身份错误终止、取消与作者改变、完整 API 等价和作者历史不变。
