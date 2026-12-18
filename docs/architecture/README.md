# Cell 架构导航

跨 crate 的约束与所有权在这里定义；具体 API、格式字节、构建和平台支持以源码、Cargo manifest、模块 README 与实际验收为准。通过一个阶段的测试，不等于后续格式、其他后端或 GUI 已通过。

## 联邦法典体系（按需查阅，拒绝全量灌输）

- **最高宪法**：[Cell 最高架构宪法](constitution.md)（8 条顶层公理、联邦四级法典分工与海关豁免权）。
- **结构边界**：[系统概览](overview.md)、[模块边界](module-boundaries.md)、[可执行依赖政策](dependencies.md)。
- **地域法（州法）**：局部开发只需查阅目标辖区目录下的 `AGENTS.md`（`project/`、`blueprint/`、`editor/`、`frontend/`、`eui/`、`render/`、`app/`），未触碰海关接口时无需跨州通读。
- **领域法（部门专门法）**：位于 [`.agents/rules/`](../../.agents/rules/)，按任务语义自动触发调阅：
  - [输入、草稿与统一命令法](../../.agents/rules/domain-input-command.md)
  - [内存权威、异步持久化与恢复法](../../.agents/rules/domain-memory-persistence.md)
  - [存储与具体类型解耦法](../../.agents/rules/domain-storage-decoupling.md)
  - [课件制作与引擎边界法](../../.agents/rules/domain-courseware.md)
  - [函数库与跨语言 Wasm 扩展法](../../.agents/rules/domain-wasm-library.md)
- **决策记录**：长期决策、用户授权和替代关系见 [ADR 索引](../adr/README.md)；设计获准与已经实现是不同状态。

## 从当前实现入手

| 主题 | 入口 |
| --- | --- |
| 可编辑工程、精确 Saved、回收 | [文档分区存储设计](document-scoped-project-storage.md)、[当前格式基线与机器登记](format-baseline.md)、[项目会话实现](../../project/README.md) |
| 工程与交换、发布的区别 | [工程容器](project-container-format.md)：可编辑的 `cell-document-project` v3、交换资源 `.cellpack`、运行包 `.cellapp` 各自独立 |
| 编辑器、自动化与平台 | [统一编辑器](../../app/cell_editor/README.md)、[CLI](../../app/cell_editor_cli/README.md)、[平台模型](platform-model.md) |
| 蓝图节点与编辑 | [蓝图工作流](../../app/cell_editor/docs/workbench-workflows.md#蓝图)、[Timeline](blueprint-timeline.md)、[蓝图前端](../../frontend/blueprint/README.md) |
| 资源与只读运行 | [运行器与发布设计](cell-player-and-release-design.md)、[独立运行器](../../app/cell/README.md) |
| EUI 与渲染 | [UI 分层](ui-layering.md)、[EUI](../../eui/README.md)、[渲染](../../render/README.md) |

## 查历史而不是查现行接口

- 原有的 10 份独立契约与阶段合同已统一封存至[历史索引](../history/README.md#已归档的早期契约与阶段合同)。
- [旧受管状态](project-state-format.md)、[旧 Reference](project-reference-state-format.md)、[Packed 封存对照](packed-project-format-design.md)保留各代布局与设计取舍。正式文档工程只读写当前布局，不提供旧数据转换。
- [大文档 P0–P6 设计](large-document-authoring-and-storage-design.md)、[600～700 节点设计](blueprint-storage-700-design.md)与[早期内存优先方案](editor-memory-first-authoring-proposal-2026-09-23.md)保留原授权、机制和证据。其阶段号、预算、旧 wire 与验收数字不构成当前能力表。

返回[文档中心](../README.md)。
