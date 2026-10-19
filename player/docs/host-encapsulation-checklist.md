# 共享 Host 封装收口清单

本清单记录 P3 的源码封装状态；测试与 Native/Web 运行是否通过，以总控验收记录为准。
不能通过向正式调用方公开整个运行表来维持旧 App 测试。

| 原临时公开区域 | 当前状态 | 测试方式 |
| --- | --- | --- |
| ApplicationHost 的 input、Owner、Blueprint instance/pending 表 | 已恢复 private | 真正 Project 集成通过指定 Owner 的 child 快照、pending 数量/指定身份读取；输入仅借用不可变 Arc |
| ApplicationHost 的输出队列与字节计数 | 已恢复 private | 检查有界队列长度/字节数的标量；消息仍只经正式 publish/take 入口 |
| FunctionTaskHost 的 pending、backend、libraries、retained、state | 已恢复原 private；内部类型仅 crate 可见 | 真实任务/取消/FIFO/预算测试迁到拥有这些字段的 Player 模块 |
| Buffer/Typed/Builtin 的候选、载荷 credit、permit 与完成状态 | 已恢复原 private / crate 范围 | 原测试在同模块验证真实 SDK/VM/后端，不给 App 公开整张候选表 |
| 对象库 Grant、访问 generation 与 advance 预算 | 已恢复原 private / crate 范围 | 原权限隔离、代次耗尽、软预算测试迁到原模块 |
| SceneAnimator/UiValue/PublicNumber 访问 snapshot | 保持 public 的只读值投影 | 修改快照不能授予权限；实际宿主按当前 generation 重验 |
| last_metrics、hold、特定观测/故障分支 | 编译门为 `cfg(any(test, feature = "test-support"))` | 普通 Cell 不启用 test-support，不保留测试状态或分支 |
| Native helper 路径/签名 | 唯一窄 `platform::helper::plan_at` | 测试 fixture 显式注入测试可执行文件及编译期 QA 摘要；缺 policy 不占/不借成功缓存，计划不一致拒绝；生产没有环境/PATH fallback |

正式组合口保留 Scene Host、预览政策、输入/渲染 snapshot、运行生命周期与 `HostDispatcher`。
它们不提供作者写入端口；底层 maps、许可和预算并不随组合口公开。

内部回归不依赖 App/Project：直接构造已编译图、使用 SDK sealed package，或以纯
`blueprint_compiler` dev-dependency 作为真实编译 oracle。小图 fixture 只构造签名已校验的
测试节点，不复制运行或校验算法。唯一 sealed fixture 位于
[`function-library-probe.cellfn`](../../blueprint_function_wasm/fixtures/function-library-probe.cellfn)，
迁移未修改字节；历史证据的原路径保持原记录。

App 的真实 Project、作者冻结与 GUI 接入回归保留在 App。源码位置变化不能作为删除回归、
把过滤命中零项记为通过、跳过 ignored 实际后端门禁或假造 GUI 验收的理由。
