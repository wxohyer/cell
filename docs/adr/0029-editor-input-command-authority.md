# ADR-0029：统一 Editor Input、Command 与作品权威边界

- 状态：Accepted；约束立即生效，存量代码按里程碑收敛
- 日期：2026-09-10
- 权威契约：[Editor 输入、命令与作品权威](../architecture/editor-interaction-command-contract.md)
- 现状与后续：[边界收敛记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-boundary-adoption.md)

## 背景

现有系统已具备 InputManager、EUI 路由、项目 Command、领域 Adapter、prepared 编辑和跨平台
Session，但仅隔离 WindowEvent 并不能阻止上层解释鼠标键位。连续编辑还可能被误写成每帧修改
作者状态、最后合并历史；GUI 与自动化也可能在同名功能下拥有不同的写入路径。

用户明确要求所有编辑器统一这四条边界，并以架构文档约束后续开发。

## 决策

1. 人机输入先经过统一 Input 逻辑边界；编辑器用例只接收设备无关意图。归一化事件不等于意图。
   输入核心保持通用，复杂命中与手势适配放在窄边界，不向 input 引入领域或 UI 依赖。
2. 所有作品修改，包括已确认但未保存的修改，均通过统一 Project Command 执行。GUI、Agent、CLI
   共享同一领域能力和权限/事务路径；项目生命周期写也纳入同一命令合同，不以 Provider 作为例外。
   自动化不需要伪造设备事件，不设 GUI 独占的作品写入能力。
3. 连续交互使用 Interaction Draft；确认一次形成一个逻辑 Command 和原子 Transaction。
   merge_key 不能替代此合同。取消只丢弃未发布候选，已 Applied 的结果必须保留并正确消费。
4. Project/Document 是唯一作品权威。Domain Adapter 提供领域规则和候选，Project Core 统一
   版本、授权、发布、历史与恢复，Storage Port 屏蔽平台。编辑器只拥有视图状态和临时 Draft。

Project Core 指现有 cell_project 与 db 的职责组合，不新增同名 crate，不扩大 cell_core。
ProjectWorkingCopy 是会话托管的权威作者状态，与未确认的 Interaction Draft 分开。
用户偏好、缓存和纯视图导航保留各自明确的所有权，但不得藏入作品数据形成旁路。

## 与既有决策的关系

本决定强化 [ADR-0002](0002-editor-runtime-separation.md)、[ADR-0008](0008-storage-resource-separation.md)、
[ADR-0015](0015-cell-semantic-system.md)、[ADR-0017](0017-project-session-single-explorer.md)、
[ADR-0019](0019-project-session-ports-and-remote-gateway.md)和
[ADR-0020](0020-eui-ordered-transactions-and-resource-versions.md)，不推翻它们的模块职责。
将旧文档中“编辑器拥有可视图”收紧为领域模型/编译职责与视图状态，不能解释为项目外的持久权威；
将“连续拖动合并历史”收紧为 Draft 确认后单次提交。现有 API 是否已迁移须单独报告。

## 后果与验收

- 新编辑能力需同时提供语义输入映射、无窗口 Command 入口和状态所有权说明。
- 现有 Scene 中携带 PointerButton、PrimaryDrag 或聚合指针状态的上层路径需迁移，不能仅改名。
- GUI 与无窗口执行须比较结果、Diff、权限、Undo/Redo、保存重开；连续交互和异步失效须有回归。
- 原生/Web 差异留在适配器；不支持的能力明确拒绝，不以平台专用写入绕开统一合同。
- 本次是架构与开发约定更新，不执行全库输入迁移、不更换数据格式，也不声称新检查器已经实现。

## 被否决的替代方案

- 只禁止 WindowEvent：归一化键鼠事件仍可能泄漏到编辑器用例。
- GUI 直接改文档、之后补历史：Agent/CLI 无法复用，失败和取消会污染权威状态。
- 每帧提交再合并 Undo：历史条数相同，版本、观察者和恢复语义却已经不同。
- 每个编辑器维护正文、历史与保存器：跨编辑器、异步完成和重开时无法保持唯一权威。
- 将所有职责搬进 input 或 cell_core：会制造反向依赖和领域耦合，不能靠一个大模块取得统一。
