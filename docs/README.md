# Cell 文档中心

这里存放跨 crate、需要团队共同维护的项目文档。模块内部的详细 API、配置和使用
说明放在对应 crate 的 `README.md` 或 `docs/` 中。

## 产品

- [愿景与目标](product/vision.md)
- [术语表](product/terminology.md)
- [CellEditor 总 PRD V0.1.0](product/cell-editor-prd-v0.1.0.md)
- [UI Editor PRD V0.1.0](product/ui-editor-prd-v0.1.0.md)
- [Blueprint Editor PRD V0.1.0](product/blueprint-editor-prd-v0.1.0.md)
- [3D Scene Editor PRD V0.1.0](product/scene-editor-prd-v0.1.0.md)
- [CellEditor PRD 待确认项](product/cell-editor-prd-open-questions-v0.1.0.md)
- [UI 产品规范](product/ui/README.md)

## 视觉设计

- [视觉设计工作区](../design/README.md)
- [视觉基础](../design/foundations/README.md)
- [组件视觉稿](../design/components/README.md)
- [Blueprint 编辑器视觉稿](../design/products/cell-blueprint/README.md)

## 架构

- [系统概览](architecture/overview.md)
- [模块边界](architecture/module-boundaries.md)
- [依赖规则](architecture/dependencies.md)
- [运行时控制系统](architecture/runtime-control.md)
- [统一 ID 系统](architecture/id-system.md)
- [统一权限系统](architecture/permission-system.md)
- [跨平台存储系统](architecture/storage-system.md)
- [文档与资源管理系统](architecture/document-resource-system.md)
- [工程容器格式](architecture/project-container-format.md)
- [受管项目状态格式 v2](architecture/project-state-format.md)
- [项目会话、单一 Explorer 与统一事务系统](architecture/project-session-explorer.md)
- [轻量 Scene、Prefab 与 3D 资源文档系统](architecture/scene-document-system.md)
- [图标资源注册与 EUI 准备边界（已采用）](adr/0025-icon-resources.md)
- [图标管理与二维图形系统（提案）](architecture/icon-and-graphics-system.md)
- [Cell 3D 资源、场景与运行体系（详细设计提案）](architecture/three-d-asset-system.md)
- [现代三维渲染、材质与高斯泼溅（详细设计提案）](architecture/three-d-rendering-system.md)
- [Cell Console 系统](architecture/console-system.md)
- [核心数据流](architecture/data-flow.md)
- [平台模型](architecture/platform-model.md)
- [UI 分层与组合控件边界](architecture/ui-layering.md)
- [Cell 语义系统](architecture/semantic-system.md)

## 开发

- [构建与测试](development/build-and-test.md)
- [桌面与 Web](development/desktop-and-web.md)
- [调试与现场证据](development/debugging.md)
- [性能基准测试](development/performance-benchmarking.md)
- [系统改进计划与实施方案（提案）](development/system-improvement-plan.md)
- [项目会话与 Explorer 实施计划](development/project-session-explorer-implementation-plan.md)
- [图标资源管理首期实施与验收方案](development/icon-resource-management-plan.md)
- [图标资源管理实际验证记录](development/icon-resource-management-validation.md)
- [图标产品接入与原生/Web 验收](development/icon-resource-management-followup.md)
- [可缩放 SVG 与二维图形下一阶段实施方案（提案）](development/canvas-svg-implementation-plan.md)
- [Cell 3D / 3D Tools 分阶段迁移与验收（提案）](development/three-d-implementation-plan.md)
- [三维系统源码审计（2026-09-08）](history/three-d-system-audit-2026-09-08.md)
- [图标、二维图形与三维资源总体路线（后续参考）](development/icon-and-graphics-implementation-plan.md)
- [文档维护规则](development/documentation-guide.md)

## 决策

- [架构决策记录](adr/README.md)

## 模块文档

- [Cell ID](../id/README.md)
- [Cell Semantics](../semantics/README.md)
- [Cell Permission](../permission/README.md)
- [Cell Project](../project/README.md)
- [Cell Core](../core/README.md)
- [Blueprint](../blueprint/README.md)
- [Database](../db/README.md)
- [Editor](../editor/README.md)
- [Input](../input/README.md)
- [Cell Icons](../icons/README.md)
- [EUI](../eui/README.md)
- [EUI Components](../eui_components/README.md)
- [Math](../math/README.md)
- [Render](../render/README.md)
- [Animation](../animation/README.md)
- [Performance](../perf/README.md)
- [Cell Blueprint 应用](../app/cell_blueprint/README.md)

阅读顺序建议：开发功能时先看系统概览，再进入目标模块 README；实现界面时同时
查看 UI 产品规范和对应视觉稿。只有需要理解历史决策时才阅读 ADR。
