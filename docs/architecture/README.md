# Cell 架构导航

跨 crate 的约束与所有权在这里定义；具体 API、格式字节、构建和平台支持以源码、Cargo manifest、
模块 README 与实际验收为准。通过一个阶段的测试，不等于后续格式、其他后端或 GUI 已通过。

## 规范与决策

- [系统概览](overview.md)、[模块边界](module-boundaries.md)、[可执行依赖政策](dependencies.md)。
- 修改作品或接入 Editor 前读[输入、Command 与作品权威契约](editor-interaction-command-contract.md)：统一意图、Draft、命令和项目权威。
- 涉及历史、保存、回显或恢复时，同时遵守[项目内存权威、异步持久化与可靠恢复契约](project-memory-persistence-contract.md)和[存储与具体类型解耦契约](storage-type-independence-contract.md)。
- 长期决策、用户授权和替代关系见 [ADR 索引](../adr/README.md)；设计获准与已经实现是不同状态。

待评审的[蓝图对象与跨语言 Wasm 契约](blueprint-object-wasm-contract-proposal.md)说明 Rust 声明、静态发现、对象调用和事件如何接入现有函数库。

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

- [旧受管状态](project-state-format.md)、[旧 Reference](project-reference-state-format.md)、[Packed 封存对照](packed-project-format-design.md)保留各代布局与设计取舍。正式打开不尝试这些旧布局；文档工程 v2 → v3 的 Native 离线转换 API 是独立边界，本分支不含 CLI 示例。
- [大文档 P0–P6 设计](large-document-authoring-and-storage-design.md)、[600～700 节点设计](blueprint-storage-700-design.md)与[早期内存优先方案](editor-memory-first-authoring-proposal-2026-09-23.md)保留原授权、机制和证据。其阶段号、预算、旧 wire 与验收数字不构成当前能力表。

返回[文档中心](../README.md)。
