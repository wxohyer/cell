---
name: domain-input-command
trigger: model_decision
description: >-
  输入分层、嵌套 UI 焦点租约、Interaction Draft 生命周期与统一 Project Command 专项架构契约。
  仅在新增或修改编辑器交互输入、焦点/IME 路由、连续拖拽/调参草稿、语义操作 Command、
  前端/CLI/Agent 写入对等或跨异步生命周期命令时读取；纯渲染、纯算法或无交互局部展示无需读取。
---

# 专项架构契约：输入边界、草稿隔离与统一命令

> 顶层契约：[Cell 顶层架构契约](../../docs/architecture/architecture-contract.md)（原则 2、原则 3）。

## 1. 输入三层隔离（严禁混用）

| 层次 | 允许包含的信息 | 合法消费者 |
| --- | --- | --- |
| **平台/设备事件** | `WindowEvent`、DOM Event、物理键码、物理像素、原生拖放句柄 | 登记的平台 Host / Input Adapter |
| **归一化输入** | 有序 `UiInputFrame`、逻辑坐标、指针按钮、键盘/IME 条目、捕获与焦点事件 | `input` 核心、EUI 通用路由与基础控件、**窄编辑器输入适配器** |
| **设备无关意图** | `SelectTarget`、`OrbitView`、`Begin/Update/CommitTransform`、`CancelInteraction` 等语义操作 | 编辑器交互处理器与领域用例 |

- **单向职责**：`input` 核心不依赖 EUI、Editor 或 Project；窄输入适配器可结合只读布局、相机与命中结果将设备动作解释为语义意图，但**只报告意图，绝不直接改 Document 或写存储**。
- **禁区**：不得把整个 `app` 或 Controller 标为输入豁免区；上层用例不得判断“左键平移/右键旋转”或用 `pointer_down` 聚合状态猜测提交时机；工具栏、快捷键、菜单、触控的同一意图必须汇入同一处理器；同一帧保持 `Begin → Update → End` 顺序且消费后不再向下穿透。

## 2. 嵌套运行 UI 的焦点与平台租约

- 运行 UI 保有独立实例与资源子界面 Owner；公开 Slot 内容保持调用方 Owner；物理场景代理只投影布局与绘制，不复制第二份作者树或调用方 VM。
- `Tab / Shift+Tab` 归一为 `UiFocusNavigation`：先派发给当前焦点 Widget，未消费时按真实区域顺序与 `UiScene` 的 active focus order 推进（跳过隐藏/禁用/关闭节点并遵守 modal scope），不用作者节点顺序代替实际焦点环。
- 跨视图切焦点必须先真实 `blur`、退役捕获与编辑租约，再接新输入。IME 与剪贴板来源须携带有效叶节点的完整 `Run/Owner/挂载/driver/view/focus` 身份；无焦点子视图滚轮/指针不抢键盘焦点；重绘刷新不得清空同批次的 IME preedit 或文本提交回执。

## 3. Interaction Draft 生命周期

1. **Begin**：从授权 Snapshot 建立 Draft，绑定完整身份（`ProjectId`、`AssetId`、目标引用、`ProjectRevision`、作者文档 revision 与交互 generation），冻结确认基线。
2. **Update**：只更新 Draft 与可重建预览覆盖；权威正文、`dirty`、作品版本、Undo/Redo **零变化**。事件合并不得丢失结束坐标或取消边沿。
3. **Commit**：重验目标、基线、权限与交互有效性；确有变化才构造**一次**逻辑 Command 进入原子 Transaction（`prepare` + `apply` 合为一次作者修改）。文字/IME 输入必须定义明确分段或确认边界，不把整次打开当无限 Draft。
4. **Cancel / Invalidate**：`Esc`、失焦、切文档/目标、撤权或基线失效时直接丢弃 Draft，不发反向补偿命令；无变化交互零历史。
5. **`merge_key` 限制**：仅用于有明确产品语义的相邻离散已确认命令压缩，**严禁代替 Draft**，严禁跨目标、权限、冲突或失败边界合并。

## 4. Command 合同与已发出请求处置

- **统一收敛**：领域编辑经 `ProjectSessionCommandPort`（`execute_command` 或 `prepare_command / apply_prepared`）与 `ProjectDomainAdapter` 收敛；项目创建/删除/导入等生命周期写同样经类型化命令与单一生命周期处理器完成，不设 GUI 私有后门。
- **保留并发基线**：基于 Snapshot / Draft 构造的命令必须携带原读取基线，**严禁提交时静默替换为最新 Revision 绕过冲突检测**；不接受外部自报 Principal 充当已认证身份。
- **发出后不丢回执**：不得通过直接 `drop` 写 future 伪装取消。切文档后到达的成功结果必须由原项目会话消费其历史与状态（但不覆盖新文档的选区/视图）；结果 `Unknown` 时先按原请求核实或恢复，不盲目重发非幂等命令。

## 5. 专项验收清单

新增或重构作品交互/命令时，必须验证：
1. **无窗口等价**：同基线、同权限、同参数下，GUI 与纯无窗口 Command 的结果、完整语义 Diff、错误码与 Undo/Redo 一致。
2. **Draft 纯洁性**：高频 Update 期间权威版本与历史不变；确认仅 1 笔事务；取消为 0。
3. **并发与乱序**：旧基线冲突被拒绝、切目标/撤权不改错对象、迟到回执不丢失。
