# 可选光追基础版收尾执行记录

日期：2026-10-12。用户已批准按[收尾计划](path-tracing-closeout-plan-2026-10-12.md)执行C0–C5。
发布范围为“可选光追核心与RenderRecipe出图基础版”。原RT0–RT9后续需求、原门和Missing保持，
不扩展本批到新材质、完整Parser/Catalog、批量或Bake。

| 批次 | 当前状态 | 证据／下一步 |
| --- | --- | --- |
| C0 当前改动收束 | 已完成，本批提交 | [Project读取准入](evidence/pathtrace-project-read-admission-2026-10-12/README.md)；16源中15逐SHA相同，1个pub-use顺序格式修正单列 |
| C1 feature与Host | 进行中 | 复用有效编译／GPU结果，补默认/feature-on实际运行与缺失Host检查 |
| C2 当前材质作者链 | 待完成 | 固定项目做Native/Web多字段＋引用、Draft/Apply/Undo/Save/reopen与明确能力反馈 |
| C3 正式出图 | 待完成 | Recipe GUI与单Recipe CLI、PNG/EXR、OIDN/缺库、取消/恢复 |
| C4 冻结候选验收 | 待完成 | 一次最终候选；仅受影响证据失效，原镜面/历史/SSS门保持 |
| C5 分支交付 | 待完成 | 支持表/README/限制一致，本版阻断清零、工作树清洁 |

## C0

基线为计划提交`23a34645`上的V06a2.1工作树。原实现、测试及运行记录已存在；本轮复核其
来源与实际终态，未重复GPU矩阵。源码Owner独立审查无未解决阻断，所有限制继续显式记录。
全库fmt发现`project/src/lib.rs`相邻pub-use块排序问题，只按rustfmt移动完整两块；没有导出或算法变化。
验证命令、结果、原件索引见上述证据页。本轮生成物统一在
`/Volumes/App/codex/Cell-raytrace-qa/closeout-c0-c5-2026-10-12`。

C0最终源码与既有运行证据匹配，独立复核通过；fmt/文档/依赖检查通过。

本记录只按完成证据更新状态，编译不替代运行，当前批次通过不关闭原整阶段。
