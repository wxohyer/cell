# P4-A0-1：已有作者根的 Full 读取作业

> 日期：2026-10-29。实现基线：合同提交 `9f878a84`；本文随候选源码提交。
> 状态：A0-1接口片的Core、Native真实文件、真实Chrome IndexedDB及wasm编译已通过；
> 不代表A0全部来源、Chunked、容量或生产消费者接入完成。证据见阶段进展。

本片遵守[根读取合同](../architecture/document-root-read-contract.md)，仅在既有
`memory-first-authoring` 功能下提供受控 Full 作业，不接生产消费者、不改格式、writer 或容量。
正式阶段状态由[阶段进展](large-document-p4-p6-progress.md)统一记录。

## 来源与所有权

[ProjectFullAuthorReader](../../project/src/document_root_reader.rs) 通过原
`ProjectSessionQueryPort::session_author_root_lease` 取得已经存在的 working copy。
请求明确包含 ProjectId、AssetId、published revision 与 EditCursor；取得后逐一比较来源字段，
并由原 Port 验证 Principal、Session 生命周期与当前 `project.view` / `asset.view`。
没有 working copy 时沿原接口返回 Unsupported，不通过读取 Saved 自动补建作者副本。

reader 固定借用签发它的 Port，强持原作者 lease，不可 Clone、不可换源。来源描述
`ProjectConfirmedAuthorSource` 给出 project、asset、published revision、cursor、opaque root、
domain 和可选 working schema；它是原作者根的观察信息，不是 Saved anchor、物理对象地址、
canonical codec 的新证明或当前写入前值。接受新作者编辑后，已持有的旧根仍按原 lease 规则
读取；重读不会静默替换成 latest。

每次 Full 请求开始、物化结束及结果交付前均检查取消和原 Port 当前授权。缓存命中也走相同
检查。原 lease 生命周期失效时返回原错误，不因 RAM 中仍有 body 而继续授权。reader 的
Port 借用约束其 Rust 生命周期；Session 内恢复、discard 等生命周期替换仍由原 lease 校验
负责。丢弃 reader 释放其 lease；本片没有持久页 reader pin，不提供 P5 删除保护。

`read_full(&mut self)` 返回借用正文，不额外复制 Vec，也不生成完整引用闭包。调用者若复制
输出或将其用于其它动作，须继续遵守该动作的权限、来源和保留合同；一次返回不能撤回调用者
已复制的字节。后续 Run、Publish、导出等接线不在本片范围。

## 显式预算与单调账本

`ProjectDocumentReadLimits` 没有默认额度，调用方须在原项目能力内显式提供：

| 字段 | 限制 |
| --- | --- |
| `max_full_bytes` | 每次同步全文物化的保守编码上界 |
| `max_logical_bytes` | 同一作业累计编码上界费用 |
| `max_full_requests` | Full 调用次数，包含随后取消、失权、超限的调用 |
| `max_retained_bytes` | 作业持有根的完整编码投影上界 |
| `max_temporary_bytes` | 单次物化编码投影的保守临时额度 |

open 在持有 lease 前将 `max_retained_bytes` 传给原 Port，返回后再复核编码上界。read 在调用
原同步 materialize 前检查单次、累计、临时及平台 usize 上界。OperationContext 原有
`byte_budget` 同时约束本作业累计逻辑费用，不能逐次重新开始计费。

`ProjectDocumentReadUsage` 保留单调值：

| 字段 | 计量语义 |
| --- | --- |
| `full_requests` | 所有 Full 调用；u64 溢出时饱和并拒绝后续准入 |
| `materialize_requests` | 实际调用原 materialize 的次数，含调用后失败，不等于实际 encode 次数 |
| `logical_bytes_charged` | 已准入请求按当次编码上界预扣之和；缓存命中同样收费，后续失败不退款 |
| `retained_bytes_bound` | 持有根的保守编码投影上界 |
| `temporary_bytes_bound` | 已准入物化请求中的最大编码投影上界；缓存命中也保守预留 |
| `physical_io_bytes` | 本 RAM reader 发起的物理 I/O，当前为零；不含项目打开或预先准备正文 |

被预算拒绝的请求不会重置此前费用。按上界收取的逻辑费用可以高于最终输出 bytes；这是显式
保守准入，不将其冒充实际解码字节或实际 encode 次数。原 body 的 OnceLock 可能由其它
持有者并发填充，不能通过调用前后的缓存状态推导精确 encode 次数。

held 与 temporary 只约束完整编码投影；它们不是完整 typed 工作状态、索引、领域编码器内部
额外分配、线程栈或实际 RSS/峰值的计量证明。本片不新增页、依赖展开、解压或 reader 解码
操作，相应全面成本及消费者账本仍待后片落实，不以零值声称这些路径已验。

## 取消与未支持能力

本片是同步 Full materializer：取消只在开始、原同步 materialize 调用之前与之后可观察。
调用方可通过原 OperationContext 共享 token 或 `reader.cancel()` 取消；调用中的同步 encode
不能被中途抢占，取消不抹除已经发生的费用，也不修改作者、History 或 Saved。
OperationContext 当前没有 deadline，超时为 NOT_SUPPORTED。

本片不支持精确 Saved reader、Saved-only 回退、Chunked、逻辑页或物理范围读取、依赖闭包、
跨进程/Tab reader 注册、GC 删除保护、生产 CLI/Agent/Run/Publish/export 接线、容量开放。
精确 Saved 仍使用原 `read_saved_author_document` 的 immutable AssetRevision/content anchor；
新的受控 Saved 作业留 A0-2，不把它与本片 ConfirmedAuthor 来源混用。
GUI/属性/渲染后置，Preview 继续暂停。

## 验收登记

实现代理只提供源码与合同；独立 QA 拥有新 Core 与 Blueprint 正式 Provider 测试，并在主代理
复核候选后构建、执行。所有新测试产生物按本机约定放在 `/Volumes/App/codex` 下。

| 轴 | 必要证据 | 当前状态 |
| --- | --- | --- |
| Core 作业 | 累计额度、缓存收费、失败不退款、编码前拒绝、取消前后与源码身份 | PASS；具体范围见阶段进展 |
| Native 真文件/原 Port | 原 working copy、旧根、当前授权/lifecycle、读取纯度与关闭重开 | PASS；具体范围见阶段进展 |
| 真实 Chrome/IndexedDB/原 Port | 同候选同 case，真实 Provider 与 IDB，不借旧 P3 结果冒充 | PASS；具体范围见阶段进展 |
| wasm 共享编译 | 新共享 API 的 wasm32 检查 | PASS；具体范围见阶段进展 |
| GUI/视觉 | 本片无消费者接入，不计入本片验收 | 后置 |

测试 fixture 可以使用正式创建/接受命令形成的已有 working copy；原完整 author 只读入口不
承诺创建 working copy，不能把测试直接注入 body 当作正式 Provider 的驻留链证据。旧 Saved
锚点、Save N/tail M、CP 等既有基础事实只按原阶段记录引用，本片未复跑就不重新确认。

实际reference Discard仍Unsupported，测试核该拒绝保留cursor/history/catalog与旧根；
真正生命周期替换是后续R4F，原Port Conflict传播由受控Core fixture证明。后端重开是
新Provider实例，不冒称OS进程或浏览器重启。原编译红/oracle红及后续成功分别保留。
