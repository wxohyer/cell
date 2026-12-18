# UI 当前作者根与局部变更合同

> **历史归档契约。** 本文已迁入历史归档供设计追溯与旧基线对照，不作为当前现行接口或工程格式依据。现行核心约束见[顶层架构契约](../architecture/architecture-contract.md)及 `.agents/rules/` 下的专项架构契约。

- 状态：用户于 2026-11-06 批准实施。2026-11-18 完成课件交付，原定压力验收已取消。
- 功能基线：`89ccf10c98802bea67501414480fcc369b33a3aa`；实施起点包含
  `ac2763557` 和本任务已保留的工作树改动。
- 交付范围：通过正式命令从空项目新建课件，验证保存、独立进程冷重开和实际交互。
  通用能力以本地阶段提交交付，课件逻辑保留在作者数据中。

本合同落实[输入与命令](editor-interaction-command-contract.md)、
[存储类型独立](storage-type-independence-contract.md)和
[内存权威与持久化](project-memory-persistence-contract.md)三项强制边界。
参考的是 Blueprint 已通过的[完整长历史链路](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-cold-open-resident-accounting.md)，
其历史收据不能代替本次初始 1.0 候选的验收。

## 1. 唯一作者根

扩展现有 `UiOwningWorking`，不建立第二份文档、Session、Revision 或 History。
不可变 baseline 只保存完整来源；当前记录根是所有作者读写、物化和历史的唯一事实。

| 当前内容 | 统一所有权与组织 |
| --- | --- |
| 控件自身字段 | 按稳定 NodeId 的持久记录；名称、文本、visible、attributes、资源实例内容 |
| 父子关系 | 以 child NodeId 为稳定 placement key，包含 parent、完整 Slot 与公开槽信息 |
| 兄弟顺序 | 按稳定存活锚和退休成员组织，支持中间插入、移动、删除与确切恢复 |
| 文档字段 | 当前 root、title、stylesheet source、公开槽及其它已有作者字段 |
| 内嵌行为 | Blueprint Definition 当前子根；UI 拥有 host、slot、target 与外部来源合同 |
| 曲线 | 独立 SeriesId 记录及函数、端口、变量、控件消费者索引 |
| 派生材料 | 来源绑定的注册环境、样式、反向引用、记录统计与查询投影，可重建且不是作者权威 |

复用既有持久集合和 Blueprint 的稳定成员机制，不新增 UI 专用存储树。身份区分未知、
存活和退休；新命令不能复用退休身份，Undo 可恢复原对象。批量名称交换保留原子语义。
重挂按实际祖先检查环和深度，避免为变更 parent 重写所有后代的绝对深度。

## 2. 单一变更计划

所有已开放 UI 操作共同经过：原请求及完整 Ref 检查、输入预付、影响范围报价、费用准入、
同源 typed plan、完整不变量校验、局部 Delta 与双 Diff、COW 新根。GUI、CLI、Agent
共同使用 Project Command。连续 Draft 不安装作者状态，确认一次事务，取消零历史。

计划覆盖实际记录、稳定顺序、出生来源、退休对象和反向引用；不得把 LayoutDocument、
GraphData、完整 JSON 前后像或任意正文 setter 当作局部操作。正反 reducer 都核对完整
身份、当前旧值、顺序锚和关系闭包。冷原因仍使用原 CID、cursor、owner、revision 与
完整请求重新验证，不信载荷自报成功或自报费用。

一次切换的操作族包含属性及批量、创建／替换／删除、重挂／排序／布局、样式、行为
声明／事件／绑定／图、节点／Pin／wire，以及曲线。既有资源实例／公开槽／跨资源动作
按其真实能力接入原 Project 资源事务；未支持能力明确拒绝，不借普通局部合同放行。

嵌入 Blueprint 必须补齐 Definition 当前集合、结构变更和 Host 组合合同。独立 Program
的预算或结构能力不能只通过删除拒绝分支授给 Embedded。Widget、Slot、样式和曲线规则
归 UI/EUI，Definition、签名、节点和连线归 Blueprint；Core/Storage 不识别这些业务类别。

## 3. 验证与费用所有权

引用、签名、注册合同、样式和记录的数字统计从实际来源构建，绑定 owner、locator、
规则 epoch 和生命周期。报价本身只借用已付输入和缓存统计，不先复制全文、生成候选
或构造富 SemanticSnapshot。修改后只更新实际变化记录及其索引路径。

- Work：输入、来源、闭包查找、语义规则、签名展开、集合路径、实际编解码与比较。
- Stage：本次实际临时对象、记录与索引路径、局部验证、Diff、codec scratch，以及确实
  执行的样式／Builder 分配。缩短生命周期不等于减少累计 Stage。
- prepare Resident：真实返回的 Delta、完整双 Diff 和显式声明的其它留存。
- transition Resident：新根真正新增并保留的路径、payload、索引及来源缓存。
- root retained：整个当前根的独立受控保留上界，不作为每次新增分配重复收费。

原峰值必须在真实处理前锁定。错误、合法 None、no-op 和未证明路径沿明确的保守合同，
不能失败后退费或吞 Err。Core 的 Hot 双入口、ChangeSet shell、EntryProducer、回显深
副本及实际 Delta 所有权一起收口，不能只计裸结果。移动可替代的深 clone，收费匹配
真实执行。Native source、cause settlement、transition reuse 分别准入，不互相授信。

EUI 提供与真实构建同源的属性、Slot、孩子策略及验证依赖范围。局部验证不能伪造孩子、
丢弃 token 来源或绕开真实工厂规则。样式形状仅是总费用的一部分；级联、解析值、绑定、
Slot、工厂与子树访问须完整覆盖。未知回调没有免费局部信用；需完整有界验证时先准入
其真实范围，不得事后隐式全文兜底。样式等全局操作可以触及全部相关 UI，但不复制无关
内嵌 Blueprint。

## 4. 全部消费者共同切换

普通编辑不再经过完整 encode/decode、全文 JSON diff、重 prepare 和完整 reopen。
完整正文物化保留在首次冷打开、保存、导出、运行冻结和显式完整读取边界。当前视图、
Inspector、层级、画布与 Agent 查询消费同一 root lease；富合同和查询行按需投影。
Diff 完整描述实际持久变化，需要完整 NodeUpdated 时不得裁剪字段。未知变化退休旧租约，
从正式当前根刷新，不能只给旧视图推进 cursor。

保存捕获精确 N，后续 M 不回退。Accepted、RecoverySynced、Saved 分别报告。Undo/Redo
使用同一正反 reducer 与完整历史；正常关闭保护应持久范围，Unknown 只查询原任务。
冷恢复复用既有通用 Image／Entry／账本／Save／Checkpoint／Ready 协议，明确不可变 UI
环境后才能逐项 opt-in；最后的对象鲜读、HEAD、权限、规则和 fence 检查全部保留。

作品正文继续当前初始 1.0。内部组织不要求改变作者 JSON；受影响的历史 DTO 在实施中
一次明确并登记，实验稿不新增格式代际、旧格式 reader、迁移器或双写。

## 5. 批量实施与统一验收

先固定跨模块接口，再并行实现 UI 当前根、Blueprint Definition 子根、EUI 同源验证和
Core 费用生命周期，随后共同切换读写消费者与清理替代路径。开发期间允许必要编译和
局部回归；整体验收用同一冻结候选集中运行，失败按完整清单归类后批改，禁止围绕下一条
课件命令反复加补丁。

难点分析使用 GPT-6.2 Astra 高，编码使用 GPT-6.2 Sol 高，测试使用 GPT-6.2 Sol 轻量。

原定统一验收矩阵如下。用户于 2026-11-18 取消其中 600／700 控件与长历史压力验收，
本轮按课件和代码收尾的实际验证记录交付。

1. 600／700 控件均由正式逐控件 Command 创建，混合编辑保留完整历史，不 seed 正文、
   不额外插入 Save 或清历史绕门；覆盖属性、结构、顺序、Slot、样式与行为引用。
2. 独立进程恢复、续编与保存、1000 Undo、1000 Redo、最终保存和新 PID 冷重开；
   逐阶段核对确切作者／Saved、cursor、revision、dirty 和历史，不只检查退出码。
3. 小／大规模相同局部操作的费用与访问量对照，正反分配 oracle、完整 Diff 独立镜像，
   真实扩展注册类型与来源变化，逐轴准入拒绝及错误原子性。
4. UI 与大规模内嵌 Blueprint 混合、600／700 Blueprint 回归，以及完整课件数据形状。
5. GUI 与无窗口等价、Draft／取消／冲突、Native 和 wasm 编译；实际 GUI、Native 运行、
   浏览器与视觉分别有证据。格式、文档、依赖、fmt、diff 门同步完成。

Hot 为 64 MiB Stage／Resident、512 MiB Work。Cold 为 2 GiB Resident、8 GiB Stage、64 GiB Work，
有界 typed 作者根的留存上限与 Cold Resident 共用 2 GiB。不得按作品、控件名、节点模板或
函数库名单设置低费或持久化特例。
二次函数课件已先从空项目创建，成品的数学、交互、排版、保存重开和运行独立验收。
通用代码按依赖边界完成本地阶段提交。

## 6. 历史基线与阶段提交的补充批准

用户在本轮进一步明确选择统一新基线，废止旧 UI 历史表示，不做兼容。这一决定包含
此前已经提交的初始 1.0 UI structure effect、旧属性 Delta／富 Diff、PlotSafe 和无内部
schema 的 sparse 表示，不应把它们记成全部未发布的实验稿。原工程文件保留原字节，
不迁移、不试写，不用它们作为新项目导入源。

新历史分为两个语义 family，初始整数版本均为 `1`：

| 当前 family | 内容 |
| --- | --- |
| `cell.ui.authoring_effect` | owner／revision、原请求与 birth、typed plan（树、样式、曲线、行为） |
| `cell.ui.property_records` | owner 与确切字段 edits；原 Project cause 独立认证来源和完整双 Diff |

历史 reader 首次判定必须拒绝废止表示，不增加旧 cause 重演分支、迁移器、格式协商或
双写。作者正文与 Project 外层继续当前 1.0；旧工程可能有可解析的作者正文，不代表
其旧历史可以由新管线认证。所有最终保存／冷重开验收使用新基线正式命令新建项目。

用户还明确要求代码分阶段提交。阶段按真实依赖划分：共享集合与计量、通用 Core、
Blueprint 当前 Definition、EUI 验证、UI／App 消费者、统一验收证据。每个阶段必须有
独立可编译、可解释、可回退的边界及相应验证。若将来重新开展压力验收，600／700
控件与长历史门必须使用同一冻结候选。全部提交暂不推送远端。
