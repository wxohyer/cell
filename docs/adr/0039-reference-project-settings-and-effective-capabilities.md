# ADR-0039：正常项目分片、设置事务与有效能力

- 状态：Accepted，接续用户于2026-10-28授权的P3-R4矩阵核对和分阶段推进。
- 日期：2026-10-28
- 首片：R4A设置事务与统一有效能力；GUI、属性面板、渲染验收后置，Preview暂停。

## 背景与范围

正式Provider已默认reference格式，旧Command/Adapter存在并不代表新格式可执行。
逐项矩阵见[能力矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p3-r4-capability-matrix.md)。保留
已有Delta快路径，逐片接新producer、保存和冷恢复，不退回legacy，也不另建作者/历史。

R4A先开放name、author、description、version、raytracing_enabled五个非引用字段，
main/icon必须保持原值。目录尚无显式持久根，资产生命周期/完整领域候选/多owner和
依赖后续分别推进，不借删除限制或扩大白名单宣称正常项目完整支持。

## 设置的三层事实

Author是当前已确认作者设置；SelectedSaved是可被UndoSave/RedoSave改变的逻辑选择；
Published是实际PublishedCommit。三层均有明确source/ref/token查询，旧Manifest缓存
只作稳定身份/投影，不能反写或替代作者事实。CLI的saved设置映射SelectedSaved，
Published必须显式请求，不将“已保存”混成单一当前值。

Settings effect绑定原request、before/after Catalog及Settings、完整正反Diff、权限和
逻辑History ID。Undo/Redo在当前Catalog应用原metadata操作，不回滚后来追加的
Revision。Saved选择变化公开为SettingsSavedSelectionChanged，而不是作者设置变化。

metadata-only Save即使owner K为空也须真正发布。冻结N与接受后tail M独立：物理保存N，
作者保M，逻辑Saved由明确选择决定。SaveSettings冻结N尚有dirty owner时，不得把其
设置保存目标expected冒充全项目Saved前缀；前缀、scope来源与fully-published分别表达。
无变化验证仍遵既有Validated合同，不伪造Applied或新持久CID事实。

## 持久映射与冷验证

扩展原StateRoot/Effect/SaveCompletion/SavedSelection，不建平行设置文件或存储引擎。
旧合法标量对象的None按旧“没有设置编辑”的语义解释，新writer显式Some，WAL/CP及
proof不能丢Some来抹逻辑选择。旧reader遇新字段/effect必须在安装前拒绝，不承诺反向
兼容，不全局提升所有对象VERSION。

冷开从原cause重建设置端点，核对完整Catalog/Settings、Diff、权限、身份和预算；普通
Domain帧仍保metadata不变校验，不能全局放宽。Save proof独立验证冻结N、tail M、设置
时间证据、实际物理N和当前逻辑选择。历史/WAL/声明闭包及新ref计费不能跳过。
原计数承诺仍只负责预算，facts/CAS/ordinal是原身份，不新造semantic fingerprint。

## 有效能力与统一入口

Core在原project/PR/cursor/asset来源和当前Principal下区分implemented、authorized、
supported及原因；Host只进一步叠委托grant与动态准入。离线recognized类型不是当前
supported命令，Busy/Unsupported不回落静态可写。canonical schema fingerprint保持原义，
producer限制作为独立metadata；normal_project_ready在矩阵未闭合前保持false。

CLI/Headless/Agent经同ProjectSessionPort执行与查询，没有GUI独占writer。每片均需
定向测试、Native真实文件、必要真实IDB及CLI无界面实际运行后同步文档独立提交；
源码、编译和运行证据分开，未变证据复用。R4A完成不代表整个R4或P3完成。
