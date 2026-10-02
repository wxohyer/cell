# 当前蓝图变量作者入口

2026-10-02。本文记录 P4 变量面板的范围与现有作者模型的对应关系；作品权威规则仍以[Editor 输入、Command 与作品权威契约](editor-interaction-command-contract.md)为准。

## 作用域与默认值

| 面板类别 | 正式声明 | 作用域 | 作者默认值 |
| --- | --- | --- | --- |
| 实例变量 | `BlueprintDefinition.variables` | 当前定义的实例；每个实例持有自己的值 | 声明中的 `VariableDeclaration.default` |
| 图局部变量 | `BlueprintGraph.locals` | 当前图 | 声明中的 `LocalVariableDeclaration.default` |
| 函数参数 | `BlueprintDefinition.interfaces` 的函数输入、输出端口 | 函数调用签名 | 无；输入由调用处提供，输出由函数执行产生 |

函数端口模型 `PortDeclaration` 只有持久 ID、名称和类型。本阶段保留必需签名输入，不增加可选参数格式或作者默认值字段。面板允许按端口稳定引用编辑名称、类型及增删；连接重绑定仍由现有签名编辑路径判定，不能静默丢失连接。

## 写入与身份

“当前蓝图变量”和既有“蓝图声明与实例”表单复用 `BlueprintAuthorForm` 的 Draft 与声明请求。实例变量走 `behavior.variable_create/set/delete`，图局部变量走 `behavior.local_create/set/delete`，函数签名走 `behavior.function_create`、`behavior.interface_set/delete`。确认产生一次 `ApplySemanticAction` Project Command；取消只销毁 Draft。现有声明/端口 `SemanticRef` 保留持久 ID，新建对象由领域适配器分配 ID。Library 声明使用同一领域操作，经授权资产、文档修订和作者游标租约校验；当前蓝图页面只投影当前打开的 Blueprint 或 UI、Scene、Prefab 资源的 Logic 作者定义，不读取其他资产。

布尔、整数、数值、字符串、文本、名称、颜色与向量默认值可在当前表单直接编辑。数组、结构体、枚举复用 `SlotInspector` 的路径、容量、类型表、字段和枚举选项编辑器；它只提供声明 Draft 候选值，最终由上层确认映射原 `behavior.variable_set/local_set` 命令。类型变化与删除涉及节点、引脚或连接时，沿用领域命令的重绑定/拒绝结果，不由表单改写作者数据。

编辑既有声明时，类型选择先精确转换现有默认值：可表达的整数与数值、字符串/文本/名称之间保留值；不兼容或有精度损失的转换直接拒绝候选，保持原 Draft。新建声明才从所选类型生成默认值。领域命令同时转换实例覆盖值，并对 Get/Set 节点重新推导签名；保留原 Pin ID 和可兼容连线，不能兼容时返回 `NeedsRebind` 与受影响节点/连线数。公开 Property 端口需要显式同事务重绑。

## 验证边界

表单请求测试覆盖实例变量 ID、图局部变量默认值及无效数值；复杂数组默认值覆盖容量预算、正式 `variable_set`、取消与编解码重开。ProjectSession 回归覆盖该默认值编辑的 Undo/Redo 和保存重开。Library GUI 路径覆盖变量命令入口；仍须在实际应用中检查可见布局、连接受影响时的拒绝及错误提示。
