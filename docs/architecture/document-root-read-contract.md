# 文档根读取合同：P4 前置

> 日期：2026-10-26。状态：P4 实现前的读取语义合同与缺口登记，**不是 P4 已实现或验收通过**。
> 源码观察基线：Main `bb5760a6dd5268800daea33327bc70880700693b` 加本轮在途 P3 修改；
> 这里只列可见接口，不把在途实现当作已冻结产品事实。不定义新的 ABI、wire 字段或格式版本。

本文将 [输入、Command 与作品权威契约](editor-interaction-command-contract.md)、
[ADR-0035 单基线](../adr/0035-single-project-format-baseline.md)与
[ADR-0036 canonical 与精确 Saved](../adr/0036-canonical-author-documents-and-staged-persistence.md)
落实到读取方。执行顺序和退出条件见[实施计划](../development/large-document-authoring-implementation-plan.md)，
逐消费者接线见[P4 清单](../development/p4-document-reader-checklist.md)。

## 1. 权威、表示与已存在入口

ProjectSession/Document 是唯一作者及保存事实来源；读取句柄是 Project 签发的观察凭证，
不拥有正文、历史、作者 revision 或写入权。GUI、CLI、Agent、Run 与导出复用原 Session Port；
Storage 只读取字节，领域 Adapter 定义合法语义与 canonical codec。不得另建 Editor 文件服务、
独立 Saved 选择器或由缓存决定最新版本。

当前[引用格式 schema](../../project/src/reference_format/schema.rs)的 `Representation` 是
`Full { body, semantic_digest }` 与 `Delta { base, delta, reverse }`，不是 Chunked。
本文的“完整正文读取”也包括 Delta 链经正式领域能力还原正文；它不表示只读某个物理 Full 对象
就能跳过版本、身份与关系校验。CAS 索引、媒体 parts、发行包 chunk 和压缩均不能充当作者语义页。

| 可见接口 | 当前语义 | P4 尚须补齐 |
| --- | --- | --- |
| [ProjectSessionQueryPort / ProjectSessionPort](../../project/src/session_port.rs) | 原 Provider 上的 source、查询、权限与作者/Saved 读取接缝 | 沿原接缝扩展根/页能力；不由本文宣布新增 Rust 类型 |
| [session_author_root_lease / validate_author_root_lease](../../project/src/session_edit.rs) | `memory-first-authoring` 下绑定 project、asset、published revision、edit cursor、Principal 与 Session 生命周期，持有精确内存 root；可取仍保留的旧结果 root | 持久页的 reader 注册、跨进程/Tab 保护和累计页预算尚不能由此推出 |
| 同文件 `ProjectAuthorRootLease::read_component / materialize` | 每次经原 Port 复核凭证；typed component 不编码全文，完整物化显式传 max_bytes | 同步方法没有 OperationContext，不得声称已有页 I/O、可中途取消或后台 CPU 调度 |
| [ProjectDocumentBytes](../../project/src/working_document.rs) | opaque root identity、共享不可变 body、有上界的显式 materialize | 内存 root identity 不等于持久 Saved anchor 或 CAS 路径 |
| [read_author_document](../../project/src/author_read.rs) | 工作副本优先，否则保存/初始正文；请求绑定 project、asset、expected project revision、max_bytes；完整领域 references；不创建副本 | 多次调用要另冻结/复核作者 cursor；project revision 单独不能识别所有未保存作者变化 |
| [read_saved_author_document](../../project/src/package_source_read.rs) | 请求精确 AssetRevision，委托正式 `read_resource_blob` 的 content role；返回完整 bytes/hash，再经领域验证与引用枚举 | P3-R2 要保证 revision 的不可变 Saved anchor；不能从 current ImageIndex 重建后冒充该 revision 原保存表示 |
| [saved_publication_snapshot / read_saved_publication_blob / read_resource_blob](../../project/src/resource_read.rs) | 已发布元数据来源与精确 project/asset/revision/role 的块读取；有身份、权限、长度/摘要和 read authority 检查 | 返回 Vec 的端口不是正文分页；已发布与作者目录要保持各自选择规则 |
| [OperationContext](../../storage/src/storage.rs)、[ResourceReadPort](../../resources/src/read_port.rs) | cancellation、deadline、priority、单次预算与精确资源键；缓存仍需当前授权和领域证明 | 单次 with_budget 不等于多页/多依赖累计账本；`read_exact` 不替代可信 descriptor 的领域内容证明 |

接口存在仅是接线依据。P3-R2 Saved/冷恢复、P3-R4 正常项目能力和 P4 实际平台门仍按各阶段
独立验证；本文不推定当前 Full/Delta 候选已对所有领域或正常依赖拓扑开放。

## 2. 精确 source 与三种不同的身份

每个逻辑读取作业必须固定以下语义信息；可由原 Session 内 opaque handle 承载，不要求全都
成为外部序列化字段。外部 JSON、路径和对象 hash 不能自行制造合法句柄。

1. 完整 ProjectId、AssetId、领域及其 canonical codec/version 与 working schema；跨资产引用
   同时核对 owner、类型、成员身份及要求的 AssetRevision，不能只比较 hash 或成员 ID。
2. 作者读取固定 published baseline、EditCursor/作者 root 身份及生命周期；Saved 读取固定
   被选择的 AssetRevision 和其不可变实际表示。明确选择 ConfirmedAuthor 或 SavedPublished，
   不在读取中途降级、混合或切换 latest。
3. 逻辑语义 ImageId/commitment、Saved 表示 anchor、物理对象定位各有职责。相同语义 ImageId
   可以有不同物理表示，不能由最新表示倒推历史 Saved bytes。物理压缩/未来 pack 不改变逻辑摘要。
4. 原 Principal/Session 来源、当前授权验证规则、预算、取消世代和作业生命周期。作者旧 root
   仍可自洽观察，但不作为 prepare/apply 的当前前值或当前写凭证。

### Author、Saved 与外部 raw

ADR-0036 批准：已注册作者文档先经领域验证及 canonical 编码，再生成新 Saved revision 和摘要；
不得做通用 JSON 清洗，不改 ID、数组/声明顺序、文本、显式/缺省语义或应保留的浮点区别。
外部源先核原 hash/身份/权限/预算/映射；源文件原件不被覆盖，图片/音频/字体等二进制保留原字节。
需要永久保留作者源排版时另存 source 资源/来源记录。

P3-R2 必须让冻结 N 的 Saved revision 绑定其 canonical 不可变表示；读取时精确匹配该 anchor。
它不要求 Saved 等于外部 raw，也不要求等于保存期间已继续编辑的当前 M。相同 Image 的重新
表示、两个真实恢复 checkpoint、跨 Save 的 Undo/Redo/UndoSave/Preserve 与冷开，均不得使
已选 Saved anchor 漂移。当前 `SavedOwner`/Image 关联不能独自证明这个前置已验收。

P4 在**同一 Saved anchor 语义**上扩展不可变 chunk manifest；此处不冻结其字段、对象 role、
页大小、哈希布局或 ABI。完整正文 API 继续返回承诺的实际完整正文，不把 descriptor/manifest
JSON 标成 `.bp/.eui` 正文。若增加 canonical 导出、封闭包导出或 root/page API，产品动作和
返回类型须明确；不能借“canonical”重新解释已经生成的历史 revision。

## 3. 权限与一致性

句柄取得、每次页/字段/依赖读取及缓存命中均经原 Port 执行适用的 `project.view`、`asset.view`
与完整来源检查；后续读取不得因旧句柄、已解码 DTO、缓存命中而跳过撤权。当前 author lease
已逐次复核其 Principal/Session 生命周期与两项 view；其它端口按原正式授权接缝演进。
读取不授予运行、导出或写入权限，具体动作继续走原用例授权。

作业期间来源变化可按两种明确模式处理：继续读取已被有效保护和授权的精确旧 root；或因当前
基线约束返回 Conflict。模式由端口合同决定，不能返回混合 root 的成功结果。缺页、错 owner、
摘要/长度错误、未知 schema/version 或授权不足明确失败，不回退到 Content/latest/另一 codec。
绑定来源的不可变只读重试可复用原 retry 能力；重新选择 latest 是新作业，不是同请求重试。

查询分页必须带精确 source 约束；截断的展示页不得冒充完整领域 references、语义 Diff 或
保存/运行依赖闭包。查询预算耗尽明确返回继续读取方式或错误，不能静默成功并漏掉后半关系。
迟到的作者 Applied 回执仍沿原接受/结果协议消费；读取失败不得重发已接受作者 Command。

## 4. 预算、取消与完整物化

局部热读（可见图/节点/字段）与 Run/Publish/整源导出等全源冷作业独立计费。Full 阶段可经
显式有界 materializer 满足需要完整 DTO 的消费者，如实登记线性 CPU、I/O 与内存成本；
它不能计作 P4 局部读取通过，更不能由 Inspector 普通确认隐式触发整源冻结。

一个作业的累计预算至少覆盖：逻辑输入/解码字节、实际获取字节、页/对象数、依赖数/深度、
正文/索引/大值、驻留及临时峰值、解压上界与同步 CPU 批次。限额由能力 profile/原预算策略
决定，本文不凭空抬高现有上限。每页限额不能重置累计限额；共享对象的物理去重与每个 owner/pin
的身份/授权/闭包验证分开，不能去重后漏掉 owner、长度声明或 declared new_objects 费用。

缓存命中仍计逻辑请求与输出/持有成本，物理 I/O 命中单独记录。完整 materialize 即便命中已编码
缓存，也保留完整请求计数。Native read_range 与 IDB 取完整 value 再切片分别报告实际成本；
协议只返回 128 KiB 不能证明后端只读 128 KiB。IDB 独立 page key 是优先验证路径，事务完成
不冒充 fsync。OPFS/pack 依据瓶颈另立优化，Worker 依据同步 CPU/主线程门决定；spawn_local
本身不证明 CPU 已离开主线程。

异步读取在开始、I/O/解码批次、依赖扩展和结果交付前检查 OperationContext 的取消/超时。
超限在扩大分配/解压/图展开前拒绝。同步无取消点的现有 materializer 须受单次上限约束，
不能仅给它包 async 就声称可中断。选择变化、撤权、关闭、替换任务取消旧世代；迟到结果
只可回收其资源，不能覆盖新 source 的视图。只读取消不改作者、历史或 Saved；导入/发布
若已进入持久阶段，保留原 plan/CID 并按原状态机确认 Unknown，取消不能抹除未决事实。

## 5. Reader 生命周期与 P5 接缝

当前 author lease 强持 RAM 中精确 body，弱持 Session 生命周期；关闭/重开、恢复安装、discard
等正式生命周期替换后，旧凭证失效。Arc 存活不等于磁盘页受保护，writer lease/Web Locks
防多 writer 也不等于 reader pin。不得用路径、裸 Content 或不带 source 的长期 Vec 引用
替代根协议；已复制的不可变输出若继续被使用，也须明确其作业、权限和保留规则。

P4 消费者要声明其实际持有的根和生命周期：Editor/CLI 查询、Run 冻结/编译、Publish、导出、
缩略图/媒体准备，以及依赖闭包中的旧 Saved pin。未来持久 reader 需在根交付前完成保护登记，
在作业最后一次使用后释放；失败、取消、进程退出与 Tab 生命周期都有可观察状态。
跨进程/Tab 注册 wire、维护 fence、续约/回收细节由 P5-B 冻结，不能用 TTL 或窗口关闭猜测排他。

P3 已定义的 current/history/Saved/Unknown/SaveFlight/import 等保护根继续有效。P4 可在对象
只增不删的条件下实现 reader 接线并记录缺口；这不等于 P5 GC reader 保护已通过。
真正删除必须等 P5 覆盖全部 reader、原发布屏障、根代际复核及失败恢复后按具体保留计划执行。
本文不授权删除、压实或替换用户项目。

## 6. Chunked 的共同语义与退出门

Full/Delta 与未来 Chunked 共用上述 source、Saved anchor、授权、预算、取消与生命周期语义，
不共用未经批准的 wire 假设。领域按稳定 ID/树边界决定页、页间引用与大值表示；Project 继续
拥有唯一 Command/Transaction、完整 Diff、Undo/Redo、保存 tail 和恢复，不新增第二 authority。

未知来源必须经过完整适用不变量验证；页中自报 count/hash/validated 或本地路径不能成为可信
快开的证明。若复用先前验证结论，须绑定精确根/codec/验证规则与信任来源；不能跳过未验证
依赖让 scope 可编辑。陌生根完整验证、已验证根按需读取、可取消只读浏览壳分别验收。

P4 实施之前须复核 P3-R1/R2/R3 基线、特别是 canonical Saved anchor/两个真实恢复 checkpoint，
以及 P3-R4 在当前合法规模下的正常项目/领域/依赖操作。P4-B 扩展分页与容量，不负责首次解除
两 owner/无依赖等首片限制；P3-core 受限候选不能代替 normal-project 通过。
P4-A/B/C/D 仍须用同一候选完成 Native 与真实 Chrome/IDB、局部编辑读写、精确旧 Saved/旧 root、
保存重开、全部必要消费者及越限前拒绝；本文与消费者清单仅是可并行的文档前置。
