# ADR-0048：普通蓝图节点属性的统一确认与可逆增量

- 状态：Accepted，用户于 2026-10-29 批准第四版节点属性编辑，测试后提交。
- 基线：`cb2e7972d814e72ac4062668597237dde5d278e8`。
- 范围：默认 Reference 项目的普通独立 Inline Blueprint，常量与节点参数。
- 实现及实际验收结果见[第四版交付记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-node-properties-v4.md)。

## 决策

沿用 Inspector 的正式字段 schema、TextInput／Checkbox／Select、字段租约及本地
Draft。连续文字输入不修改作者状态；确认才形成 `BlueprintEditKind::SetProperty`，
通过原 `blueprint.property_set` Project Command，由领域 Adapter 校验并执行。
位置字段仍使用移动命令。GUI 与无窗口调用共享相同权限、来源、参数与事务规则。
ProjectSession 继续独占作者正文、Undo/Redo、Revision、保存与恢复权威。

不改变引脚的字段优先复用现有稀疏 NodeDelta，保留实际字段前后像与完整语义 Diff。
普通浮点字段以精确持久值比较，不能把 `+0.0` 与 `-0.0` 的修改吞作空操作。
无变化只在完整验证目标、字段、当前基线和权限后返回零作者历史。

改变引脚数量或类型的参数复用已有有界 TopologyDelta，增加明确的属性操作分支，
冻结完整语义请求。新 Pin 由原确认请求确定性派生，保留未受影响 Pin 的身份；
不能在准备、确认、重放时分别随机生成身份。冷验证使用相同领域 reducer 从前像
重算合法后像，核对实际节点、引脚、连线和展示变化，不能接受任意图前后像。
Undo 恢复精确旧值、原 Pin、连线顺序和被同事务清理的展示数据。

## 范围与兼容

沿用现有正文 schema 和字段含义，不引入正文迁移；旧字段、移动、节点和连线
增量继续按原格式解释。结构属性操作保持 4 MiB Delta、8 MiB 正反 Diff 预算，
不宣称完成大图结构编辑的局部性能优化。

选项必须来自当前 owning Definition 及实际 Host 签名，不能按显示名称或裸 UUID
猜测引用。函数入口／返回由声明管理，不能借节点参数命令修改接口或其它声明。
独立 Library 资产、Shared、UI／Scene 内嵌行为及图组织等操作不因本版扩大持久
producer。统一属性入口保留已有合法 LibraryCall 的输入／参数覆盖及对象绑定规则；
这不开放创建、升级或切换错误模式等其它函数库操作。最终支持的字段和平台门以
第四版交付记录中的实际结果为准。

## 验证要求

默认生产 Provider 验证常量、普通参数、动态参数、GUI 与无窗口命令等价，核对
输入 Draft 零写入、确认一次事务、取消、无变化、非法值、过期租约和只读拒绝。
撤销重做和保存冷重开必须比对精确作者图与身份，冷开后继续编辑并再次保存。
来源切换和迟到回执沿原 ProjectSession 结果消费，失败保留此前成功修改。
Native 实际字段操作与视觉、自动回归、Web 编译和浏览器验收分别记录。
