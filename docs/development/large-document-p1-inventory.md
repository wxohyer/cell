# P1 格式消费者与操作登记复核

状态：2026-10-24 r3 最终源码已冻结，格式与库存静态门通过；运行验收由独立 QA 负责。
当前冻结标签：`p1-source-freeze-20261024-r3`。r1/r2 历史证据保留。
基线 `ee81cc35`，分支 `codex/large-document-p1`。

依据：[P0 合同](../architecture/large-document-p0-contracts.md)、
[实施计划](large-document-authoring-implementation-plan.md)与
[P1 记录](large-document-p1-progress.md)。原 P0 JSON 为历史基线，保持原样。
本轮机器记录为 [consumers.json](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/large-document-p1/consumers.json) 和
[operations.json](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/large-document-p1/operations.json)。

## 入口闭包与格式归属

P0 的 32 类消费者全部保留，另登记 format-migration、format-product-entry、format-cli、
format-registry 四类 P1 边界。逐类记录正式源码入口；指纹已按上述冻结标签刷新，运行证据仍独立验收。

Manifest `format_version: 2` 与 Head `schema_version: 2` 同时携带精确的
`cell.project.ui-author-delta.v1` 必需能力。共享 validator 拒绝缺失、重复、未知能力，
managed preflight 比较两端版本与能力。普通 Native/Web 打开在租约前准入，租约后复核。
Head 发布继承 expected envelope；保存、设置与关闭路径不能重新构造 v1。
`ResourceRepository::open` 使用同一 Head capability validator，不再只认 schema 1。

Web 项目导入先校验完整 Manifest 与只读 Session，再逐文件复制已验证原字节到新数据库，
保留 v2 envelope。`cell-baseline-1-project-import-*` 是数据库命名，不构成持久格式降级。
单资源导入、复制、导出与运行编译仍使用现行完整 Content/Blob；P1 未引入分块正文。
Local CLI 经正式 Desktop Provider 只读打开，升级 CLI/GUI 经同一生命周期 Provider。

Catalog、作者正文、恢复外层与运行发行格式各有独立版本；不能把这些合法 schema 1 当作
项目 v2 丢失。新 UI effect 必须由项目必需能力保护后进入现有 history/recovery 容器；
这不意味着 WAL v2、HistoryRoot 或 P4 容量已实现。

## 操作与能力变化

`ui.property_set` 与 `ui.properties_set` 在 P0 声明集合已存在；P1 改变 owning-root/effect
执行及能力前置条件，没有因此新增操作名。仍须以当前运行 schema 对比完整声明集合，
不能沿用 P0 的 `runtime-exact-set-verified` 作为 P1 证据。

生命周期枚举从 Create/Import 增加 MigrateFormat/RecoverFormat；对应授权能力为
`project.lifecycle.migrate_format` 与 `project.lifecycle.recover_format_migration`。
计划/检查/结果查询是读取；apply/recover 必须保留原 command ID、封存计划、唯一租约和确定终态。
CLI format result 的 schema 1 与项目 envelope 2 是不同协议。

## 待集成与验证

主代理已授权本角色适配正式 format registry 与 checker。项目两个 envelope 的登记
精确允许 [1, 2]、默认写 1、v2 精确必需能力；其它格式不接受复制该 opt-in。新增
intent/proof、CLI result 与性能诊断信封；UI borrowed writer 仍归 cell.ui，PropertyBatch
作为受项目能力保护的嵌套 delta 登记。五项独立 Python policy 测试通过，含未知/重复/缺失
能力、未知版本、默认静默升级与其它格式 opt-in 负例。主代理授权后，独立修正已在 HEAD 存在的基线漏记：UI runtime 严格版本 2、
Plot binding 嵌套 DTO 与既有 serializer 用途；第三方 vendor 不属于 Cell 格式扫描。
完整 checker 候选通过：93 格式类、94 envelope/读取投影类型。原检查器 `--self-test`
通过：18 项 registry 负例、14 项生产过滤/offset 与 3 项坏源码拒绝、8+8 项 header/字段、
18 项 Python producer 作用域/字面量测试；另 5 项 P1 policy 与 1 项 binary constant 单测通过。
作用域文档 links/location/Mermaid 与 `git diff --check` 通过；完整 check_docs 由统一 QA owner
执行，因为其 package README 检查会调用 Cargo metadata。
已有 binary constant 单元测试的 release report owner 仍指向迁移前 app 文件，本轮改为
当前正式 owner publish/src/legacy_release.rs；它不改变生产版本。

本角色未运行 Cargo、应用、浏览器或 CUA，不声称 Native/Web 迁移、旧 P0 writer 拒绝、
普通属性、Undo/Redo、保存重开或 CLI 实际通过。对应结果由独立 QA owner 提供。
本轮未发现已确认的导入/保存/关闭后静默退回 v1；这只是当前源码结论，不能代替执行测试。
最终需要核对迁移半态、故障矩阵、v2 导入后重开与资源读取、发布运行、CLI metadata 和
当前 runtime schema 精确集合，并在最终冻结后刷新指纹与状态。

## 迁移领域闭包补审（源码冻结后复核）

新增 `migration-domain-validation` 消费者，闭包包括
`ProjectMigrationDomainRegistry`、`ProjectMigrationSourceValidation`、
`ProjectDomainAdapter::validate_persisted_delta` 和共享 `product_domains` 工厂。
Session 与已关闭项目的迁移 Provider 由同一产品工厂装配；CLI、GUI 生命周期入口复用此注册。
迁移校验从 before Head 取得原必需能力，不能用 after v2 能力追认 before 中非法的新 delta。
保存/当前文档、retained Undo/Redo、有效 recovery operations/history entry/history seed
均在预算内核查；帧先经正式 `materialize` 解出 object payload 再交给领域校验。
过期 recovery epoch 保留为诊断材料，不冒充可执行的当前恢复来源。

`PlotSafeBlueprintEffect` 已登记为 owning UI 内的嵌套 delta：精确
`cell.ui.plot-safe-blueprint-effect.v1` 判别、严格字段、外层和内层 Asset/Target 相同、
64 KiB effect 预算及 `cell.project.ui-author-delta.v1` 能力门。它没有独立 schema_version，
不添加虚构 wire 字段。收口预检确认 Program/Library/UI/Scene/Prefab 五类正式 Adapter 的 persisted-delta hooks
均委托对应严格 owning helper；未知 codec 的默认 Unsupported 继续 fail-closed。
这只是源码结论，含旧 delta 项目可升级的运行结果仍由 QA 确认。
`product_domains` 同时返回十类正式 Adapter 与显式原始资源 opaque-kind 白名单
（Image/Audio/Font/Binary/gaussian-splat）；其它 Custom 类型不能被推断为 opaque。
Blueprint 局部 `exact_json_eq` 与 frontend `property_image_matches` 的嵌套 JSON wire 比较
已登记用途：保留 signed zero 区分，不构成完整文档 export 或作者状态权威。

当前消费者总数为 37（32 个 P0 边界与 5 个 P1 新边界）。主代理与 QA 确认
`p1-source-freeze-20261024-r2` 后，P1 两份 JSON 的 source_closure 已统一刷新；
默认复核确认源码闭包相符，P0 历史 JSON 保持不变。

### 当时的冻结步骤

以下是历史执行过程。[旧检查器及配套 JSON](https://github.com/wxohyer/cell/tree/41343e6c11923e351eaba16f63021bcdcfe09c79)不再随当前工作树维护，源指纹只适用于原冻结候选。

1. 主代理确认生产源码冻结，先由本角色复核 Adapter hooks 与正式 registry 的源码边界。
2. 执行 `python3 scripts/check_format_baseline.py --check`。若有变化，逐项人工审查并登记；
   不生成 serializer 白名单。运行 `--self-test` 与 `test_format_*.py` 独立静态测试。
3. 显式执行 `python3 scripts/check_large_document_p1_inventory.py --refresh-frozen FREEZE_LABEL`，
   再无参数运行检查。脚本只更新 P1 source_closure，记录 Head 与冻结标签，拒绝 P0 JSON 改动；
   不修改正式 registry，不运行 Cargo，不改变 runtime QA 状态。
4. 由唯一 QA owner 完成完整 check_docs、编译与实际运行门；本角色复核证据、文档链接和
   `git diff --check`，最后标明冻结后是否又有源码变更。

## 正式冻结静态结果

`p1-source-freeze-20261024-r2` 已执行显式指纹刷新及默认库存检查。
正式 format `--check` 通过（93 格式类、94 envelope/codec header 类型），
6 项 format Python 单测通过，作用域文档检查与 `git diff --check` 通过。
本角色未运行 Cargo、Native/Web 应用或 CUA；QA 可据此开始正式构建和运行验收，
这里不提前标记任何 runtime 门通过。日志均保留于
`/Volumes/App/codex/cell-large-document-p1/inventory/`，分别为
`freeze-refresh-r2.log`、`freeze-check-r2.log`、`format-check-r2.log`、`format-policy-r2.log`。
此前 r1 同名日志完整保留。

### r2 pending 投影边界

`BlueprintPendingLocalProjection`、`defer_blueprint_local_projection` 与
`poll_blueprint_local_projection` 已补入现有 editor-projections 消费者。此槽位只持有已接受
结果、确切 Session/binding/view/cursor 来源和重试时间；重试仅做读取与局部投影安装，
陈旧来源退休，不重发 Command。它没有持久编码或新增 schema，不需要新格式家族。
本角色核对源码范围和登记；Native/Web 运行通过仍由独立 QA 证据确认。


### r3 迁移屏障最终冻结复核

新 active guard 为 `.cell/publication/journal/<CID>.json`，不可变 attempt 意图复用同一
`MigrationJournalV2` schema 2，闭合 kind `ui_author_delta_migration`；终态单独登记
`TerminalIndex` schema 1，闭合 kind `ui_author_delta_migration_terminal`。
普通 publication `Journal` 保持 schema 1；头部 Header 只是窄 dispatch 读取投影。
终态索引绑定 command_id、intent_hash、proof_hash、direction；普通打开仍拒绝未清理 guard，
显式恢复候选只能排除已验证精确 CID 与原始字节 digest。旧私有 intent 路径 fail-closed。
Desktop 删除实际父目录同步纳入既有 storage 源码闭包。以上不构成 P3 WAL 或通用 Journal 升级。

当前静态登记为 94 格式类、96 envelope/codec header；P1 policy 增至 7 项，包含
Journal/TerminalIndex/Proof 不得继承 schema 2 与窄 migration journal 不得接受 1/3/布尔版本。
运行语义负例由独立 QA 执行，Python policy 只检查登记边界。


生产 owner 与协调者确认 `p1-source-freeze-20261024-r3` 后，已显式刷新 P1 两份 JSON
源码指纹；默认库存核对通过。consumers 闭包为 95 个文件，operations 闭包为 19 个文件；
消费者仍为 37 类，正式 Adapter 为 10 类，新增作者操作 ID 为 0。新增 `Storage::flush_parent` / `AsyncStorage::flush_parent_async`
为 plain-byte 虚拟路径耐久确认 Port，未知 backend 默认 Unsupported，首次 guard 前 probe；
Desktop 父目录同步、Memory 与 Web/WebHybrid 事务确认、BorrowedStorage 转发和 Web 回归源码
均进入闭包。这没有新增作者操作或改变领域格式。当前格式登记仍为 94 类、96 header。

最终静态日志位于 `/Volumes/App/codex/cell-large-document-p1/inventory/`：
`freeze-refresh-r3-final.log`、`freeze-check-r3-final.log`、`format-check-r3-final.log`、
`format-policy-r3-final.log`、`docs-check-r3-final.log` 与 `diff-check-r3-final.log`。
此前 r3 准备版与 r1/r2 日志保留。正式编译、测试、Native/Web 与视觉验收由独立 QA 提供；
本角色的库存冻结不把这些运行门记为通过。

## 可选读取规模扩展登记

新增 `read-scale-qa` 消费者，登记正式 Provider/Session fixture、无窗口 Command A、
标准 Inspector B、正常 UI 完成端点和共享分配诊断。机器记录仍位于上述 P1
`consumers.json`，没有另建 `docs/development/large-document-p1-inventory.json`。
新增四个 QA schema 1 信封及 `cell_editor -> cell_perf` 可选组合依赖理由；它们不修改
P0 历史登记，不改变作者格式或容量。新增源码项已按本轮冻结标签刷新实际 SHA-256；旧 r3 指纹不冒充本轮源码或运行验收。

读取实验脚本的真实 `.plan` / `.summary` 版本 1 producer 与精确 AST 检查也纳入
`read-scale-qa` 闭包；其 config/report 为已有 QA family 的调用，不重复登记虚拟格式。


### 读取扩展 r1 静态源码冻结

读取扩展实现于 `read-scale-source-freeze-20261024-r1` 冻结；P1 consumers/operations
现有完整 source closure 已刷新实际 SHA-256，原 P0 JSON 保持不变。
`read-scale-qa` 覆盖最终诊断端点、controller、诊断/分配回归、Native/Web driver、
Python plan/aggregate、精确格式 checker 与 optional 依赖声明。该节记录读取扩展首次冻结，本轮最终状态以文末热点冻结节为准；格式与源码一致不替代独立编译、测试、运行和视觉门。

### UI 分配热点诊断源码冻结

`read-scale-qa` 另纳入可选 App/perf allocation diagnostics、阶段与采样回归、
Preview document 和 Hierarchy 同步测点。它们只观测原正式路径；阶段与 stack DTO
归原 Report，`hotspot_plan` 归原 PLAN。最终来源冻结于
`ui-alloc-hotspots-source-freeze-20261024-r1`，对应源码 HEAD
`d613062158f9dfc97f49e78866dc3b43f55a6a11`，审查列出的八项源 SHA-256 均与实文件一致。
消费者/操作现有完整闭包均刷新实际指纹，原 P0 不变。静态一致性与源码审查不代表
运行分配归因、采样资格、Native/Web 或视觉验收已经完成。

本轮最终窄修冻结为 `ui-alloc-hotspots-source-freeze-20261024-r2`：源码基线 HEAD 仍为
`d613062158f9dfc97f49e78866dc3b43f55a6a11`；其后的工作树修正仅将 UI driver
改为等待首个真实 GPU frame 的 DPR 观测并有界超时。该文件 SHA-256 为
`cb2387b22817669c880ca1049e83adac52572c31db07117638c7f4f55e852526`，已通过窄源码审查；
r1 审查另外七项源指纹未变。完整 P1 闭包已刷新并核对，不将基线提交身份等同于修后文件身份。

后续诊断预算窄修冻结为 `ui-alloc-hotspots-source-freeze-20261024-r3`：基线 HEAD 仍为
`d613062158f9dfc97f49e78866dc3b43f55a6a11`，保留上述 UI driver 修正，另将
App allocation diagnostics 的调用栈预算调整为 128 frames / Web 65536 UTF-16 units，
该模块 SHA-256 为 `4e38f278f4e9e70ee105edc64eef7d8ec825446aada13f42d2d393792c695d2a`。
两项工作树差异均经窄审，其余六项 r1 源指纹不变。采样规则与作者输入预算不变；
完整 P1 闭包已刷新，旧轮次失败/截断证据保留，静态通过不代替新预算的运行完整性验收。
