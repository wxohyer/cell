# 可选光追基础版收尾执行记录

日期：2026-10-12。用户已批准按[收尾计划](path-tracing-closeout-plan-2026-10-12.md)执行C0–C5。
发布范围为“可选光追核心与RenderRecipe出图基础版”。原RT0–RT9后续需求、原门和Missing保持，
不扩展本批到新材质、完整Parser/Catalog、批量或Bake。

| 批次 | 当前状态 | 证据／下一步 |
| --- | --- | --- |
| C0 当前改动收束 | 已完成，`e2fb532c`提交 | [Project读取准入](evidence/pathtrace-project-read-admission-2026-10-12/README.md)；16源中15逐SHA相同，1个pub-use顺序格式修正单列 |
| C1 feature与Host | 已完成当前范围 | feature-off新作者保存重开；feature-on默认Raster、38SPP暂停、最小化46→64、resize、取消/重启/正常关闭；设备丢失仅CPU模拟 |
| C2 当前材质作者链 | 提示与作者链通过，Mask视觉待修 | Native/Web新字段、引用、Undo/Redo、Save/reopen已验；最后发现原cutout在Raster中全裁剪，保留原素材和门限定位 |
| C3 正式出图 | 已完成当前范围 | 当前Metal原512²260SPP，Off PNG/EXR、OIDN EXR及2种缺库拒绝；GUI原128²64SPP实际完成 |
| C4 冻结候选验收 | 自动门通过，最终退出待C2 | 候选03Native/Web构建、环境/fmt/docs/依赖及完整两组作者CPU通过；Mask修复后只复跑受影响门 |
| C5 分支交付 | 待完成 | Mask视觉阻断清零后封存最终候选、提交与清洁工作树；原RT0–RT9后续项保持 |

## C0

基线为计划提交`23a34645`上的V06a2.1工作树。原实现、测试及运行记录已存在；本轮复核其
来源与实际终态，未重复GPU矩阵。源码Owner独立审查无未解决阻断，所有限制继续显式记录。
全库fmt发现`project/src/lib.rs`相邻pub-use块排序问题，只按rustfmt移动完整两块；没有导出或算法变化。
验证命令、结果、原件索引见上述证据页。本轮生成物统一在
`/Volumes/App/codex/Cell-raytrace-qa/closeout-c0-c5-2026-10-12`。

C0最终源码与既有运行证据匹配，独立复核通过；fmt/文档/依赖检查通过。

本记录只按完成证据更新状态，编译不替代运行，当前批次通过不关闭原整阶段。

## C1–C4 已完成证据（更新至2026-10-13）

见[收尾验收](evidence/pathtrace-closeout-2026-10-12/README.md)。Native与Web真实输入均由Root
通过电脑工具执行；初期新App访问拒绝已经解除。Native候选03两包固定，同源Web普通Trunk构建已运行。

修正成功状态缺少实时近似说明、feature-off提示不明确、长文被固定区域裁剪的问题。
实际Native还发现配方未保存依赖错误被同帧候选说明覆盖；保留保存版消费门限，只修错误反馈，
最终Native/Web均复验错误可见、Save恢复。

Native feature-off高级材质两个参数与配方相机XY完成Draft/Cancel/Apply/Undo/Redo/Save/重开。
feature-on原SSS在38/64暂停，恢复并最小化后46→64，改尺寸保留完成帧，取消后重启再正常退出。
正式GLB导入的普通Texture精确pin与UV修改，取消、撤销重做、保存和重开字段已确认，持久binding ID不变。
Web三材质原配方完成64SPP；最终候选新材质R=.75、roughness=.45与Recipe X=3.125完成编辑及重开。
正式资源包在保存与重开后完全同字节，10资产只有上述3字段改变，对象payload SHA全部正确。

原镜面3e−7、历史零ULP、SSS门与参考保持。本批尚无积分器、shader或参考变化，按组件复用原门；
不把当前UI画面当新的raw数值质量比较。

## 当前唯一新增视觉阻断

原`cutout.glb`导入后的Mask .6材质在默认球体与原导入模型均只见地面；旋转无恢复。
临时cutoff0 Draft出现绿色几何、.5仍消失，随后已取消，原作者.6未改。
CPU核对纹理alpha为棋盘0/255、完整UV和合法精确pin，尚未定位运行原因，不能宣布视觉通过。
继续有限Raster采样/绑定定位，不扩大材质算法或改质量门。该问题不阻止独立已通过的UI反馈版本提交，
但阻止C2/C4/C5整体关闭。

正式平台边界：本轮Web为Codex内置浏览器，Chrome扩展在中断后不可用；原Chrome证据只按未改组件复用。
未做物理硬件device loss、完整RSS/SDK内存或GUI实时撤权实验；各自保持已声明的有限范围。
