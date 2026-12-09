# ADR-0035：项目存储采用新的单一格式基线

- 状态：Accepted（兼容范围由用户于 2026-10-26 明确调整；具体新布局仍按阶段实现与验证）
- 日期：2026-10-26
- 依据：用户明确“后续开发，可以不考虑兼容原有项目的格式，项目文件格式，可以完全重新定制”
- 部分替代：[ADR-0034](0034-large-document-roots-and-chunk-storage.md)中的旧项目兼容读取、
  旧恢复转换、双版本能力升级和兼容迁移退出要求；其作者权威、共享根、预算与故障保护不变。

> **现行范围：** 本决策的历史兼容取舍不等于所有后续容器永远使用版本 1，也不禁止另行批准的
> 显式离线工具。现在正式文档工程为 `cell-document-project` v3；普通打开不迁移，独立 Native
> v2 → v3 路径见[格式基线](../architecture/format-baseline.md)。

## 2026-11-06 补充：全部文档格式重置为 1.0

用户已确认项目容器、领域作者文档及其关联持久化格式统一重置为 **1.0**，wire 保留
整数 `1`。此决策覆盖下文 2026-10-30“版本数字不机械统一”的旧约定；各领域仍拥有
自己的 schema、当前完整结构与校验职责，数字相同不合并 codec、不替代身份校验。

Reference、SemanticDiff、UI runtime、Blueprint descriptor／NodeInsert／working schema
以及 WAL header／magic 同步采用新基线；当前映射见[格式基线](../architecture/format-baseline.md)。
用户进一步明确，以当前完整格式作为初始 1.0；旧格式兼容 reader、迁移计划／执行／
查询／恢复、capability 协商、升级回退 API 与实现全部移除，不保留退役 API 壳。
旧项目和未引用的旧迁移材料不作当前 reader 输入，也不自动改写或删除。原有作者权威、
权限、预算、完整 Diff、保存与恢复不变量继续适用。
本次验证单独记录于[重置记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/document-format-reset-2026-11-06.md)，
旧阶段收据不继承为新候选的通过证明。以下原决策文字保留其历史上下文。

## 背景

P1–P3 先前沿旧 manifest／Head、完整恢复记录与独立对象 codec 逐步演进，要求旧程序拒绝、
显式迁移及半态修复。用户现已取消保留旧项目格式的要求。继续为未启用的新历史、引用类型
和保存上下文维持多套兼容路径，会增加接线成本，不能替代新格式的实际编辑、保存和恢复。

已有共享历史根、严格 codec、prefix reader、对象去重 IO 与测试成果可以复用；其尚未接线
的协议布局可以直接调整或替换，不为保留此前原型 wire 而制造新的平行作者模型。

## 决策

1. 为后续项目创建、打开、保存与恢复设计一个新的单一格式基线。manifest／Head、对象
   引用、Entry／effect、sequence root、WAL、checkpoint 与结果索引统一设计，只支持
   所声明的新版本；未知格式或版本明确拒绝，不静默按另一布局重试。
2. 本轮不要求读取旧项目、不编写旧 history／recovery 转换器，也不保留新旧双 writer、
   required-capabilities 升级握手或兼容迁移／回退支线。旧 P1 程序实际拒绝新格式不再是
   交付门。新格式自身的完整身份、必填字段、源绑定与未知字段／版本拒绝仍须验证。
3. 沿用唯一 ProjectSession／Project Command。GUI、CLI、Agent 和 Native／Web 共享
   作者、Draft／确认、事务、Undo／Redo、保存与恢复规则，平台差异仍在窄 Storage／Host
   边界。不另建编辑器保存路径、第二历史或作者 revision 服务。
4. 明确 saved interpretation 与物理发布事实，保留已确认正文、原命令身份和实际接受 tail。
   新 Head 发布、checkpoint、日志覆盖与对象保留遵守相同提交／重开不变量。错误与
   Unknown 不丢保护根、不盲重试；迟到 Applied 仍须消费。
5. Native 和 Web 的实际确认能力分别记录，不用 IndexedDB 事务完成冒充磁盘 fsync。
   完整 Diff、身份、权限、资源预算、故障恢复及真实运行仍是退出门；取消兼容不取消安全性。
6. 领域作者模型若没有变更必要，可继续使用其现有 codec，但 canonical wire schema、
   working representation schema、作者 revision 和发布 generation 不能混同。新项目格式
   不以声明字段伪造 domain／typed-state 验证。
7. 预览优化继续暂停。正式大容量的开放仍按其单独阶段验证；格式重定制不自动提高容量。

## 数据与实施边界

2026-10-30 用户进一步明确：“文档格式归一，不做旧文档格式兼容”。该范围覆盖项目
容器及领域作者文档：每个可运行候选只接受一套明确的当前格式组合，不保留旧作者
codec、自动迁移或新旧双写。不同领域仍由各自 schema 定义，版本数字不机械统一。
具体替换映射、Saved 表示及阶段 QA 重建边界见
[700 节点编辑与存储设计](../architecture/blueprint-storage-700-design.md#5-文档格式归一与持久页)。
本补充确认兼容政策，不把尚未实现的页格式或版本号写成当前产品能力。

验收使用任务目录内的新建项目。原课件、旧 QA 数据和 r11 等原始材料不自动迁移、删除或
改写；新 reader 不支持旧容器时返回明确错误，不覆盖原目录创建空项目。

先冻结新格式布局、权威根与有限字段表，再按可运行纵切面实现：正式创建新项目、Command
编辑、引用 WAL／保存和重开，随后补齐故障与所有必要消费者。实现、测试、真实 Native／
Web、文档与独立提交继续分阶段交付。此前历史计划中的兼容工作仅用于追溯，不再阻挡本轮。

本 ADR 只批准兼容范围和单基线策略，不把尚未实现的新 reader、writer 或恢复链写成当前
产品事实。当前代码／格式事实与阶段进度仍见[格式基线](../architecture/format-baseline.md)
及[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

新布局、无环对象图、单 Head 发布与预算设计见
[项目引用状态格式](../architecture/project-reference-state-format.md)。该设计已审查，实际读写纵切片
仍在实现；未由设计文档冒称运行通过。

作者canonical入库、精确Saved表示与热冷职责的后续批准见
[ADR-0036](0036-canonical-author-documents-and-staged-persistence.md)。
