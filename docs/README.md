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
- [课件特效系统产品设计（已批准）](product/courseware-effects-prd.md)
- [课件特效系统评审入口与阶段（已批准）](product/courseware-effects-review.md)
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
- [CPU 二维绘制与共享 SVG 边界（已采用）](adr/0026-cpu-graphics.md)
- [图标管理与二维图形系统（总体提案）](architecture/icon-and-graphics-system.md)
- [Cell 3D 资源、场景与运行体系（详细设计提案）](architecture/three-d-asset-system.md)
- [现代三维渲染、材质与高斯泼溅（详细设计提案）](architecture/three-d-rendering-system.md)
- [课件特效系统精简架构（已实施）](architecture/courseware-effects-system.md)
- [Effect v1 文件与第三方交换规格（草案）](architecture/courseware-effect-format-v1.md)
- [课件特效、气流、火焰与流体系统（早期总体提案，后续参考）](architecture/three-d-effects-system.md)
- [Cell Console 系统](architecture/console-system.md)
- [Editor 输入、Command 与作品权威（强制契约）](architecture/editor-interaction-command-contract.md)
- [三编辑器单属性事务局部化设计（待评审）](architecture/editor-property-transaction-refactor.md)
- [三编辑器内存优先编辑与延迟发布（已批准，施工中）](architecture/editor-memory-first-authoring-proposal-2026-09-23.md)
- [Cell Editor 功能模块、声明式界面与共享资源重构方案（第三版，已批准）](architecture/cell-editor-refactor-plan-2026-09-24.md)
- [核心数据流](architecture/data-flow.md)
- [平台模型](architecture/platform-model.md)
- [UI 分层与组合控件边界](architecture/ui-layering.md)
- [EUI 统一布局契约与编辑器接入详细设计（提案）](architecture/eui-layout-system.md)
- [Cell 语义系统](architecture/semantic-system.md)

## 开发

- [渲染整合源码审计（2026-09-15）](development/render-pipeline-audit-2026-09-15.md)
- [渲染框架整合与场景运行实施计划（已批准）](development/render-pipeline-integration-plan.md)
- [渲染框架整合施工与验证记录](development/render-pipeline-integration-progress.md)

- [内燃机特效参考图重设计与样板验证](development/engine-effects-reference-redesign.md)

- [构建与测试](development/build-and-test.md)
- [验证矩阵与平台验收入口](development/validation-matrix.md)
- [Editor 边界收敛记录与待办里程碑](development/editor-boundary-adoption.md)
- [编辑器平移惯性与缓动](development/editor-pan-inertia.md)
- [2026-09-07 项目结构与可靠性审查（问题与建议，非修复完成声明）](development/cell-project-review-2026-09-07.md)
- [桌面与 Web](development/desktop-and-web.md)
- [调试与现场证据](development/debugging.md)
- [性能基准测试](development/performance-benchmarking.md)
- [三编辑器事务 Release 实测（2026-09-19）](development/three-editor-release-audit-2026-09-19.md)
- [三编辑器单属性亚毫秒重构实施计划（待评审）](development/three-editor-property-refactor-plan-2026-09-19.md)
- [三编辑器跨平台能力矩阵（R6）](development/three-editor-platform-capability-matrix-2026-09-19.md)
- [三编辑器单属性重构性能对比（2026-09-19）](development/three-editor-property-refactor-performance-2026-09-19.md)
- [单属性重构纠正记录](development/property-refactor-correction.md)
- [macOS 蓝图属性回弹与 Head 基线修复](development/mac-blueprint-property-head-conflict-2026-09-23.md)
- [内存优先编辑施工记录](development/editor-memory-first-implementation.md)
- [Cell Editor 模块化 M0 基线与阶段门禁](development/cell-editor-modularization-m0-baseline-2026-09-25.md)
- [Cell Editor 模块化 M1 目录与共用 UI](development/cell-editor-modularization-m1-2026-09-25.md)
- [Cell Editor 模块化 M2 共享 CPU/GPU 资源](development/cell-editor-modularization-m2-2026-09-25.md)
- [Cell Editor 模块化 M3 UI 前端视图](development/cell-editor-modularization-m3-ui-2026-09-25.md)
- [Cell Editor 模块化 M3 Blueprint 前端视图](development/cell-editor-modularization-m3-blueprint-2026-09-25.md)
- [Cell Editor 模块化 M3 Scene 前端视图](development/cell-editor-modularization-m3-scene-2026-09-25.md)
- [Cell Editor 模块化 M4 资源预览与持久缩略图](development/cell-editor-modularization-m4-2026-09-25.md)
- [Cell Editor 模块化 M5 Project Browser 前端](development/cell-editor-modularization-m5-browser-2026-09-25.md)
- [Cell Editor 模块化 M5 文档 Host 装配](development/cell-editor-modularization-m5-host-2026-09-25.md)
- [Cell Editor 模块边界与声明式界面缺口审查](development/cell-editor-modularization-gap-audit-2026-09-26.md)
- [Cell Editor 模块化与声明式界面补全实施计划](development/cell-editor-modularization-implementation-plan-2026-09-26.md)
- [Cell Editor 模块化补全 P0 当前运行基线](development/cell-editor-modularization-p0-2026-09-26.md)
- [Cell Editor 模块化补全 P1 静态模板与模块合同](development/cell-editor-modularization-p1-2026-09-26.md)
- [Cell Editor 模块化补全 P2 Scene 固定界面与所有权纵切](development/cell-editor-modularization-p2-scene-2026-09-26.md)
- [Web 蓝图局部编辑与提交响应方案（待评审）](architecture/web-blueprint-incremental-editing.md)
- [系统改进计划与实施方案（提案）](development/system-improvement-plan.md)
- [EUI 通用布局能力实施方案（提案）](development/eui-layout-implementation-plan.md)
- [项目会话与 Explorer 实施计划](development/project-session-explorer-implementation-plan.md)
- [图标资源管理首期实施与验收方案](development/icon-resource-management-plan.md)
- [图标资源管理实际验证记录](development/icon-resource-management-validation.md)
- [图标产品接入与原生/Web 验收](development/icon-resource-management-followup.md)
- [可缩放 SVG 实施与验收（G0–G4 已实施，待用户验收）](development/canvas-svg-implementation-plan.md)
- [Cell 3D / 3D Tools / 课件特效实施步骤（提案）](development/three-d-implementation-plan.md)
- [内燃机课件准备：3D 实施与 Mac 验收计划（已批准，8 步）](development/engine-courseware-3d-plan.md)
- [课件特效施工与验证记录](development/courseware-effects-implementation.md)
- [课件特效验收项目生成及播放说明](development/courseware-effects-acceptance.md)
- [内燃机课件 3D 实施与验收记录](development/engine-courseware-3d-progress.md)
- [三维与课件特效实施记录](development/three-d-implementation-progress.md)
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
- [Blueprint Editor](../editor/blueprint/README.md)
- [UI Editor 作者模型](../editor/ui/README.md)
- [Scene / Prefab 作者模型](../editor/scene/README.md)
- [Input](../input/README.md)
- [Cell Graphics](../graphics/README.md)
- [Cell Icons](../icons/README.md)
- [EUI](../eui/README.md)
- [EUI Components](../eui_components/README.md)
- [EUI Winit 平台宿主](../eui_winit/README.md)
- [Math](../math/README.md)
- [Render](../render/README.md)
- [Animation](../animation/README.md)
- [Performance](../perf/README.md)
- [Cell Editor 统一正式应用](../app/cell_editor/README.md)

阅读顺序建议：开发功能时先看系统概览，再进入目标模块 README；实现界面时同时
查看 UI 产品规范和对应视觉稿。Editor 输入与作品操作必须同时遵守[统一边界契约](architecture/editor-interaction-command-contract.md)。只有需要理解历史决策时才阅读 ADR。
实施计划与审查记录需结合页首状态、提交和验证范围阅读，不能把建议或历史目标当作当前已验收 API。
