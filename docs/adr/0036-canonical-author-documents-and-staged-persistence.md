# ADR-0036：作者文档规范入库、精确 Saved 与分阶段持久投影

- 状态：Accepted（用户于2026-10-26明确认可修订方案与作者文档统一规范编码入库；实现分阶段验收）
- 日期：2026-10-26
- 原依据：用户要求先收口P3热路径、保存和恢复，再完成UI属性面板按行更新；每阶段测试、实际运行、文档同步后独立提交。
- 2026-10-27范围调整：UI属性面板按行更新移出本次，后续统一规划界面刷新；以下canonical、Saved、唯一权威、预算及分阶段交付决策保持。
- 部分替代：[ADR-0034](0034-large-document-roots-and-chunk-storage.md)的后续排程与旧格式迁移安排；沿用[ADR-0035](0035-single-project-format-baseline.md)单一新格式策略。

## 决策

1. 已注册领域的作者文档在创建、导入、保存生成新Saved revision与内容摘要前，执行领域验证与canonical codec。资产/域内ID可先按正式Core规则分配；规范编码不重分配这些身份。
2. canonical由领域定义，保留数组/声明顺序、文本、显式/缺省语义与要求保留的浮点位区别；不采用通用JSON清洗。包和外部来源先验证原hash、身份、权限、预算与映射，再规范化目标候选。
3. 图片、音频、字体、模型原件及其它二进制资源保持原字节。外部源文件不被覆盖；需要保留原作者源字节时独立保存source资源/来源记录，不把其排版永久混入作者Saved事实。
4. Saved引用该revision的不可变实际表示，优先复用AssetRevision确切content记录。当前ImageId或ImageIndex只描述作者语义/当前表示，不能倒推历史Saved字节。P4以同一锚点扩展不可变chunk manifest。
5. 唯一ProjectSession、Command与OperationHistory继续有效。接受前授权、精确前值、完整Diff、Entry身份和可兑现预算必须成立；可派生CAS索引/StateRoot/WAL封装在原flush/save worker中逐步收敛。首步保持wire，不重跑作者或另建writer。
6. AcceptedInSession、RecoverySynced、Saved分开确认。后台失败保留已接受内容、pending事实、原票据与保护根；Unknown只确认原plan。no-op不推进作者cursor/history，必要CID事实仍有独立、有界成本。
7. 手动非空Save新增可撤销Save checkpoint但作者cursor不前进；Preserve不增加该条目。UndoSave/RedoSave不回退物理发布或其它owner。恢复checkpoint与Save历史checkpoint分别计数与验收。
8. P3的热路径、Saved/冷恢复、发布/结果以及正常项目能力先收口。UI按需字段投影与行级ACK依2026-10-27用户调整移出本次，保留设计供后续统一界面刷新规划；当前原CID/Draft/迟到回执的正确性仍有效。PreviewDocumentSync优化继续暂停。P4容量、P5真实删除、P6联合验收各自设门。

## 实施与验收

R1c完成History准入与普通冷恢复的阶段收口；R2a已在当前canonical Full Saved能力范围
实现实际规范入库和精确不可变content锚点，并以独立literal、外部原件不变、Saved锚
不漂移与两个真实恢复checkpoint/完整冷开验证。R2b已完成实际new_objects闭包计费与
latest Save proof，独立提交`4d0d85e5`；其它表示、正常项目及R3生命周期仍按阶段推进，
不把这些有限实现当作完整P3完成。
旧raw-512复现源码与历史红灯保留；其非canonical Saved与同Image不同raw正向前提已被
本决策替代，活动测试明确更名并采用新canonical invariant，不以ignore或修改预算凑过。

Main是后续唯一集成/验收线，private候选只读保留。每阶段冻结同一源码、检查实际测试名单与二进制，Native/Web/GUI证据按范围记录；测试、实际运行、文档完成后独立提交。常规可逆实现不再次索要批准；用户原项目的真实删除仍受具体保留计划约束。

设计与执行边界见[总体设计](../architecture/large-document-authoring-and-storage-design.md)、
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-implementation-plan.md)及
[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
