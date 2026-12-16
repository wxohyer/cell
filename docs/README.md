# Cell 文档中心

从任务出发选择入口。跨模块边界在这里维护；具体用法以模块文档为准。带日期的实施和验收只证明当时的候选，不是当前功能清单。

## 使用与开发

| 我想…… | 从这里开始 |
| --- | --- |
| 启动或打包应用 | [快速开始](../README.md#快速开始) · [桌面与 Web](development/desktop-and-web.md) |
| 编辑、运行或用命令操作作品 | [Cell Editor](../app/cell_editor/README.md) · [CLI](../app/cell_editor_cli/README.md) · [Cell 运行器](../app/cell/README.md) |
| 使用控制流或 Timeline | [蓝图工作流](../app/cell_editor/docs/workbench-workflows.md#蓝图) · [Timeline 取样和编辑](architecture/blueprint-timeline.md) |
| 规划特效编辑器 | [资源树、路径动画与四冲程演示实施计划](product/effect-editor-implementation-plan.md) |
| 使用特效蓝图 | [首版验收](architecture/fx-blueprint-first-pass.md) · [特效蓝图设计](architecture/fx-blueprint-design.md) |
| 接入 Blueprint 函数库 | [导入与使用](../app/cell_editor/docs/blueprint-function-library-quickstart.md) · [SDK](../blueprint_function/README.md) |
| 验证修改 | [构建与验证](development/build-and-test.md) · [调试与性能](development/debugging-and-performance.md) |
| 更新文档 | [文档维护规则](development/documentation-guide.md) |

## 架构与实现

- [架构导航](architecture/README.md)：分层、项目格式、输入、运行与渲染。
- [输入、Command 与作品权威](architecture/editor-interaction-command-contract.md)、[项目内存权威与恢复](architecture/project-memory-persistence-contract.md)、[存储与具体类型解耦](architecture/storage-type-independence-contract.md)是强制契约；不等同于所有既有实现已通过验收。
- [架构决策记录](adr/README.md)说明为什么做出决策；[历史索引](history/README.md)提供旧方案、阶段记录和证据的查找入口。

| 模块 | 入口 |
| --- | --- |
| 项目、字节存储、数据 | [Project](../project/README.md) · [Storage](../storage/README.md) · [DB](../db/README.md) · [格式登记](architecture/format-baseline.md) |
| 作者领域 | [Blueprint](../editor/blueprint/README.md) · [UI](../editor/ui/README.md) · [Scene / Prefab](../editor/scene/README.md) |
| 执行与发布 | [Blueprint 执行](../blueprint/README.md) · [Runtime](../runtime/README.md) · [Player](../player/README.md) · [Publish](../publish/README.md) · [Release](../release/README.md) |
| 界面与图形 | [Input](../input/README.md) · [EUI](../eui/README.md) · [组合控件](../eui_components/README.md) · [平台 Host](../eui_winit/README.md) · [Graphics](../graphics/README.md) · [Render](../render/README.md) · [3D](../three_d/README.md) |
| 基础契约 | [ID](../id/README.md) · [语义](../semantics/README.md) · [权限](../permission/README.md) · [Core](../core/README.md) |

## 产品与设计

- [愿景](product/vision.md) · [术语](product/terminology.md) · [Cell Editor PRD](product/cell-editor-prd-v0.1.0.md)。
- [Blueprint PRD](product/blueprint-editor-prd-v0.1.0.md) · [UI PRD](product/ui-editor-prd-v0.1.0.md) · [Scene PRD](product/scene-editor-prd-v0.1.0.md)。产品文档说明目标，不作为实现状态或 API 参考。
- [UI 产品规范](product/ui/README.md)约定行为；[视觉设计工作区](../design/README.md)保留视觉稿和评审，按稿件状态使用。
