# 光追历史引用与 GPU 资源退休

日期：2026-10-07。状态：**上游事实核对与未来实现约束；未实现 temporal／ReSTIR**。
Cell 审阅基线为 `d37c991a8ece5320af3018ca8d2f98bffbd5ff57`。审阅期间其他工作将 HEAD
推进到 `064dc18b`，以下本地行号与行为结论固定于前述基线，不包含并行修改。

本文补充[可选光追设计](path-tracing-upgrade-design.md)及
[设备资源域](../../render/docs/device-resources.md)，不改变作者格式、Project 权威或当前积分器。
可选 temporal 算法是否接入、统计性质和质量门槛仍需单独设计与验收。

## 1. 上游版本与证据

参考 [Bevy PR #25996](https://github.com/bevyengine/bevy/pull/25996)，标题为
“Solari: Add support for alpha masked materials”。以 2026-10-07 实际取得的
[官方 Pull API](https://api.github.com/repos/bevyengine/bevy/pulls/25996) 为准：

| 项目 | 已核实值 |
| --- | --- |
| PR 状态 | `state=closed`、`merged=true` |
| 创建时间 | `2026-10-01T15:35:04Z` |
| 合并时间 | `2026-10-05T08:07:30Z`，北京时间 2026-10-05 16:07:30 |
| 合并 commit | `2d54877355673b95caec61a878c1c008bb10a05e` |
| 合并 commit 的父提交 | `430c448d4b0878741fa025836ffc26b852438cf2` |
| PR head | `9fa10b8746b82ad8469cc8d3811a679d85fbb0c2` |
| 合并 commit author／committer 时间 | 均为 `2026-10-05T07:31:13Z`，不等于 PR 合并完成时间 |
| 实际合并差异 | 7 文件，101 additions／16 deletions |

合并对象及父提交通过[官方 Commit API](https://api.github.com/repos/bevyengine/bevy/commits/2d54877355673b95caec61a878c1c008bb10a05e)
再次核对。PR 中的 10 个提交不等于 main 上新增 10 个独立提交；合并对象有一个父提交。
初始搜索／网页缓存显示 Open 的结果已过期；本轮官方 PR 页面也显示 Merged，不能继续沿用旧状态。
匿名 API 首次请求遇到 HTTP 403 rate limit，随后使用本机已有认证的 `gh api` 成功读取当前数据。

API 原始 JSON、固定 commit 源码、摘要及 CI 原始日志保存在本机
`/Volumes/App/codex/Cell-raytrace-qa/rt4d/solari/radiance-audit-20261007/`。
它们是研究生成物；以下公开链接固定到 commit，文档不依赖这台机器的缓存才能查阅。

## 2. 该 PR 实际修复了什么

Alpha Mask 查询使上一帧可见性路径需要解析命中的实例、三角形、材质与纹理。合并版本的
[bindings.wesl](https://github.com/bevyengine/bevy/blob/2d54877355673b95caec61a878c1c008bb10a05e/crates/bevy_solari/src/scene/bindings.wesl#L149-L177)
对当前 TLAS 和 `previous_frame_tlas` 都迭代候选交点，经过同一 alpha test 后确认交点。
上一帧加速结构仍能返回实例索引时，立即把那个索引或它指向的几何 buffer 槽分配给新对象，
会使历史查询读到新对象的数据。PR 描述将此问题归于 temporal ReSTIR visibility。

合并代码使用两项相互配合的退休措施：

| 生产入口 | 改动与精确边界 |
| --- | --- |
| [IndexAllocator](https://github.com/bevyengine/bevy/blob/2d54877355673b95caec61a878c1c008bb10a05e/crates/bevy_solari/src/scene/binder/allocator.rs#L4-L55) | 新增 `retired` 列表。`retire(index)` 暂不放回 free；`recycle_retired()` 才转入可分配列表。原 `release()` 仍立即复用，不能说所有分配器调用都统一延迟。 |
| [InstanceState](https://github.com/bevyengine/bevy/blob/2d54877355673b95caec61a878c1c008bb10a05e/crates/bevy_solari/src/scene/binder/instances.rs#L90-L123) | 新增 `retired_buffers`，保留被当前帧移除的 vertex/index slab 引用。 |
| [实例移除](https://github.com/bevyengine/bevy/blob/2d54877355673b95caec61a878c1c008bb10a05e/crates/bevy_solari/src/scene/binder/instances.rs#L443-L467) | `release_buffers` 先放入退休列表；`remove_instance` 对实例 slot 调用 `retire`，不立即 `release`。 |
| [帧起始回收](https://github.com/bevyengine/bevy/blob/2d54877355673b95caec61a878c1c008bb10a05e/crates/bevy_solari/src/scene/binder/instances.rs#L198-L207) | `begin_frame` 回收上一批 retired slots，并释放那批 slab 引用。 |
| [调用顺序](https://github.com/bevyengine/bevy/blob/2d54877355673b95caec61a878c1c008bb10a05e/crates/bevy_solari/src/scene/binder/mod.rs#L174-L206) | 每次 scene prepare 先 begin_frame，再更新 assets、移除／刷新实例，随后上传并推进 TLAS。 |

这是与 Solari 上一帧数据使用窗口和调度顺序配套的实现。补丁没有新增“等待所有 GPU fence”
的通用机制；不能把其一帧延迟直接等同于任意引擎的 GPU 完成证明，也不能假设任意长度的历史都只需等一帧。

### 实际存在且执行过的上游回归

合并 commit 确实新增
[`index_allocator_holds_retired_slots_until_recycled`](https://github.com/bevyengine/bevy/blob/2d54877355673b95caec61a878c1c008bb10a05e/crates/bevy_solari/src/scene/binder/allocator.rs#L233-L244)。
它验证：分配 0 → retire 0 → 下一次得到 1 → recycle → 又可得到 0；high-water mark 保持 2。

不仅检查了测试源码，还读取了官方
[Ubuntu CI job 111659915409](https://github.com/bevyengine/bevy/actions/runs/37278208262/job/111659915409)。
Job API 的 `head_sha` 为上述合并 commit，结论 success；原日志在
`2026-10-05T07:38:36Z` 明确记录该单测 `ok`，属于 workspace lib／bin／test 阶段；
bench 阶段又执行了一次。**这是 CPU allocator 回归的实际执行证据**，本轮没有本机运行 Bevy。

审阅的 7 文件合并差异没有新增删除／同帧创建／history 开关的端到端 GPU 图像回归，
也没有新增 geometry buffer 退休的独立集成测试。不能把 PR 总 checks 数、截图工作流成功或该 CPU 单测
扩大解释为这些场景已验收。

## 3. Cell 已有机制及不适用之处

当前 Cell 的[软件光追核心](../../render/docs/path-tracing.md)是冻结 `PreparedScene` 上的渐进积分。
本轮在该核心中未发现 ReSTIR reservoir、重投影 history 或保存上一帧 geometry index 的数据结构。

| 当前机制 | 实际含义与源码位置 |
| --- | --- |
| 同 epoch 累积 | trace.wgsl（`../../render/src/pathtrace/shaders/trace.wgsl`） 的 Pixel 保存 beauty、samples/epoch、receiver、albedo、normal；不保存 instance/triangle history 索引。epoch 不同会重置工作像素。 |
| 冻结场景 | [PreparedScene](../../render/src/pathtrace/prepare.rs) 与 [PathTracer](../../render/src/pathtrace/tracer.rs) 的 `Arc<PreparedScene>`、scene buffers 保留当前作业的几何及打包表示。 |
| 完整图像发布 | tracer 的工作累积与 presentation front/back 分离；完整 sweep 的复制完成后交换。旧 front 可继续显示，并携带自己的 camera/settings/epoch/tag。它不等于可供新射线查找几何的 temporal history。 |
| GPU 在途计费 | [FramePins／ResourceLease](../../render/src/core/resource_budget.rs) 保有 CPU 账本引用；它们本身不持 wgpu 对象，也不验证 scene/job epoch。`ManagedBuffer` 将真实 buffer 与 lease 配对，已编码的 GPU 引用由 wgpu 保留。 |
| 真实提交完成 | [DeviceResources::submit_tracked](../../render/src/core/device_resources.rs) 经 allocation transaction 绑定独立 submission 和 pins，由 queue completion 退休。掉落 receipt handle 不提前释放；停止绘制后仍需 poll。 |
| 迟到读回／过滤 | [RenderJob](../../render/src/pathtrace/job.rs) 在 reset_pending 时只退休旧 readback，不解码发布；tracer 对发布检查 completion、cancelled、epoch、尺寸。降噪分块上传再次核对 serial/epoch；Arena 还核对完整 DenoiseTag。 |

上述检查有严格范围：`RenderJob::reset` 先设置 reset_pending，退休流程可能先处理旧完整图发布，
随后才应用 tracer.reset。不能宣称用户切换请求发出后任何旧 front 都立即消失。
`cancel()` 停止后续采样并请求当前快照，不中断已提交 GPU 工作，也不自动改变 epoch。
已提交 batch 被放弃会走 abandoned／失败回执，不能把未知提交当成未执行的新样本盲目重试。

来源身份与地址也必须区分：

- 当前 Blend alpha 随机键采用输入 instance ordinal 与过滤前 raw triangle ordinal，避免 BLAS/TLAS
  存储重排改变同一候选的判断；相关实现及回归见
  来源身份测试（`../../render/src/pathtrace/prepare/source_identity_tests.rs`）。
- `Hit.instance/triangle`、BVH leaf range、emitter 表中的索引仍是当前 PreparedScene 的数组地址。
  上述 source ordinal 不是持久作者 primitive ID，不能跨来源拓扑变化直接当同一对象。
- 未来 history 必须把来源／场景 generation 与物理分配 generation 一起限定。GPU 数字索引、
  CPU 地址或一个复用的 slot 都不能单独充当历史对象身份。

因此，**当前源码没有足够证据表明 Cell 存在 Solari 的同一 temporal 索引复用缺陷**。
同样，现有 FramePins 与 epoch 也不能直接证明未来 history 的索引映射已被保护。

其它不可直接照搬的部分包括 Solari 的硬件 ray query、binding arrays 与 TLAS 组织；Cell 当前保留
软件 BVH 和 Compact4。该 PR 对 Blend 等模式仍采用 opaque 策略，Cell 的 Blend 是随机覆盖；
两者不能因共同支持 Alpha Mask 就被当作同一材质／采样合同。

## 4. 未来 history 的最低生命周期合同

本节为**未实现的设计约束**，不引入同名 Rust API，不要求 RT4 为采用该参考而新增 ReSTIR。
延续[输入与作品权威契约](editor-interaction-command-contract.md)：Project Command 决定作品变更；
renderer 仅消费授权冻结快照。history 是可丢弃派生缓存，不保存作者正文、Undo 或第二份 Revision。

### 两个条件同时满足才能回收

一个已从当前场景移除的 slot／范围可以重新使用，至少需要同时满足：

1. **逻辑历史引用结束**：没有仍可参与计算的 history、上一场景快照、reservoir、可见性查询或
   待发布作业会按旧映射访问它；对应 source/scene/allocation generation 校验通过。
2. **GPU 使用结束**：所有已经编码或提交、可能访问旧资源的工作都已退休，或所属设备域已失效。
   未提交的编码也要通过现有 guard 放弃路径退役，不能只查已提交数量。

history 清空不代表 GPU 完成；GPU 完成也不代表下一帧不会再次使用仍存活的 history。
FramePins 提供后一部分的提交责任，未来 history 所有者还需保留实际资源、完整旧映射和相应账本 lease。
不能只 pin 大 buffer，却在同一 buffer 内把仍被历史引用的范围改写为新对象。

| 状态 | 允许动作 |
| --- | --- |
| Live | 当前快照可以引用；来源身份、分配 generation 和范围一致。 |
| Retired | 当前场景不再引用，但 history 或 GPU 任一条件未结束；继续计费，不进入可用 free list。 |
| Reusable | 两个条件均结束；复用时更新分配 generation，旧引用必须明确拒绝。 |

有界历史窗口、每视图与每设备额度必须在实现前冻结。若采用“延迟 N 帧”，必须证明所有历史
最多只跨 N 帧且关联提交已完成；暂停、遮挡、变帧率、乱序 worker 或多帧在途不能绕过证明。
更换相机／尺寸、资源版本、拓扑、材质可见性、采样档案与设备域需要显式 history 失效表。
已冻结旧视图可显示完整旧图，但不能把新视图的拾取／作者 Draft 当作该图的几何事实。

### 预算、取消及设备失效

- 准入同时覆盖 current、history、retired geometry、工作／发布缓冲、reservoir／guides、上传／读回
  和旧新重叠峰值；退役等待期间继续按实际 owner 计费。设置 slot 数、历史帧数和 retired 字节上限。
- 超预算时可拒绝新候选、降低已明确的派生质量或丢弃可选 history；丢弃后仍等待 GPU 责任退休。
  不能提前复用旧 slot，也不能无限保留每帧全量快照、把额度变成仅统计数字。
- 取消停止新工作与历史发布，继续消费已提交回执；不得通过丢 future 把未知写入／GPU提交结果解释为失败。
  旧 generation 的 worker 返回可以退休自己的资源，但不得恢复已失效 history 或覆盖新结果。
- 真正 device loss 使设备域、history 和 GPU 表示失效；新设备重建必须使用新 generation。
  账本只退休 submitted pins，仍由业务／pool 持有的 lease 继续承担责任。
  Surface lost／resize／occluded 不是 device loss，不能借它们强行释放所有在途资源。
- 多视图共享几何时，某视图关闭只释放自己的 history 引用；其他视图和真实提交仍需保活。
  阻塞整个设备等待空闲不是长期资源回收或公平调度策略。

## 5. 实现前须保留的最小回归

以下是 **Cell 未来测试定义**，不冒充上游或本轮已运行的用例。

| 用例 | 必须观测的结果 |
| --- | --- |
| 删除 A 后同一逻辑帧创建 B | 强制 allocator 尝试复用相同 slot，A/B 使用不同三角形数、颜色与 Alpha Mask。历史查询只能访问完整 A 快照或明确失效，不能把旧身份解析成 B；当前帧正确访问 B，无越界。 |
| history-on／history-off 对照 | 同冻结当前场景、相机和采样条件检查当前命中身份、可见性、alpha及数值有限性。On 的旧映射故障不能在 Off 中仍伪装成历史问题。temporal 会改变估计／相关性，除非初始采样合同明确相同，否则不能强求所有 beauty PNG 逐位相等。 |
| 分别解除两个条件 | 先结束 GPU、仍保留 history时不可复用；先清 history、仍有编码／提交时也不可复用；两者均结束后可复用且旧 generation 拒绝。 |
| 连续 churn 与预算 | 重复删除／创建、共享 vertex/index buffer 与材质／纹理变更；验证 retired 资源有界、峰值准入、引用计数及拒绝时旧结果完整。 |
| 暂停／遮挡／取消／关闭视图 | 无 surface 时仍消费回执；没有新采样也能最终退休；迟到结果不能复活已取消 history，其他视图不被误释放。 |
| reset／resize／device loss | 新 epoch 不接受不匹配尺寸或 generation 的历史；直接账本 invalidate 测试与真实设备失效测试分开报告。 |

采用可追踪 source/scene/allocation generation 的诊断输出核对这些条件；仅颜色近似相同或
无 GPU validation error 不足以证明未发生索引串用。只有明确需要时才扩展更多 temporal 算法比较，
不以 DropMesh PNG 差异归因资源生命周期缺陷。

## 6. 当前 Cell 测试覆盖与验证边界

本轮只读确认下列测试源码存在，没有重新执行 Cargo、GPU、浏览器或 Native 应用：

- [resource_budget.rs](../../render/src/core/resource_budget.rs)：独立提交退休、丢 receipt 保活、
  未提交／拒绝提交析构、外域拒绝、invalidate 后仍存活 lease 计费。
- [device_resource_domain.rs](../../render/tests/device_resource_domain.rs)：真实 buffer 与队列完成后退账，
  包含 Native/Web 测试入口；存在入口不等于本轮跨平台运行。
- pathtrace_job.rs（`../../render/tests/pathtrace_job.rs`）：无 surface pump、pause/resize、旧 readback、
  已发布旧视图 metadata、降噪上传拒绝、模拟 invalidate、abandoned batch。
- bvh_gpu_tests.rs（`../../render/src/pathtrace/prepare/bvh_gpu_tests.rs`） 与来源身份测试：
  同一静态来源的 BLAS/TLAS payload 置换后身份／命中／shadow一致；不是跨拓扑的持久身份或 temporal history 回归。

本地测试尚未覆盖保存 geometry index 并在下一帧重用的 history，因为该生产能力尚未接入。
本轮上游核实仅支持第 2 节列出的 allocator CPU 回归与合并事实；未来双条件回收、同帧删除创建、
history-off 对照和完整设备失效门禁必须随实际实现补齐。
