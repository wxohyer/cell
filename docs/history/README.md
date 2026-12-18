# 历史方案与验收

这里索引固定候选的设计、迁移和测试记录。它们用于追溯问题与复跑旧基线，不代表当前默认格式、平台能力或未完成事项。当前入口在[文档中心](../README.md)。

| 主题 | 从这里查找 |
| --- | --- |
| 项目存储代次与性能 | [大文档实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-authoring-progress.md) · [600–700 节点专项](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md) · [冷恢复性能对照](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-cold-open-performance.md) · [长历史冷恢复](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-cold-open-resident-accounting.md) |
| Editor 模块化、输入与作者流程 | [早期边界审查](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-boundary-adoption.md) · [模块化实施与分片证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-modularization-progress-2026-09-26.md) · [内存优先编辑实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-memory-first-implementation.md) |
| CLI 与自动化 | [CLI 实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-progress.md) · [Agent 实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-agent-progress.md) |
| 蓝图函数库 | [阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md) · [里程碑](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-milestones.md) |
| 渲染、课件与独立运行器 | [光追实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-implementation-progress-2026-10-05.md) · [内燃机 3D 实施](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/engine-courseware-3d-progress.md) · [运行器实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md) |
| 系统改进与审计 | [系统改进验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/system-improvement-acceptance.md) · [项目可靠性审查](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-project-review-2026-09-07.md) · [早期三维源码审计](three-d-system-audit-2026-09-08.md) |

## 已归档的早期契约与阶段合同

以下原有契约原稿已由[顶层架构契约](../architecture/architecture-contract.md)及 `.agents/rules/` 下的跨模块专项契约提纯替代，归档于此供演进追溯、测试向量核对与旧代设计对照：

- **原三大通用契约原稿**：[输入、命令与作品权威契约](editor-interaction-command-contract.md) · [项目内存权威、异步持久化与可靠恢复契约](project-memory-persistence-contract.md) · [存储与具体类型解耦契约](storage-type-independence-contract.md)
- **函数库与跨语言 Wasm 详规及提案**：[蓝图函数库 M0–M3 契约 v1](blueprint-function-library-contract-v1.md) · [蓝图对象与跨语言 Wasm 契约提案](blueprint-object-wasm-contract-proposal.md)
- **旧代存储与领域阶段合同**：[大文档 P0 冻结合同](large-document-p0-contracts.md) · [文档根读取合同（P4 前置）](document-root-read-contract.md) · [项目对象生存期合同（P5 前置）](project-object-liveness-contract.md) · [UI 当前作者根与局部变更合同](ui-local-authoring-contract.md) · [M7 内嵌蓝图资源复用与类型合同](embedded-blueprint-reuse-contract-2026-09-29.md)

## 渲染与 Web 验收

- [首次完整应用与 Web 光追验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/full-acceptance-closure-2026-10-11/README.md) · [调整大小与首次管线准备](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/web-resize-cold-closure-2026-10-12/README.md) · [三材质生命周期](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/web-material-lifecycle-2026-10-12/README.md)。各批次的观察器、配方、浏览器与采样范围以各自记录为准。
- [同 Promise 与单项 FIFO](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/web-shared-promise-queue-2026-10-12/README.md) · [多等待项 FIFO](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/web-multi-fifo-2026-10-12/README.md) · [取消与重启](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/web-fifo-cancel-2026-10-12/README.md)。这些测试验证指定渲染队列，不代表 GUI 支持配方并发。
- [原 Web 开发页随附的启动故障与发布体积记录](https://github.com/wxohyer/cell/blob/178e979e97aa16d751d0cb74b97fa5d7e04ca946/docs/development/web-startup-and-sites.md)保留当时的说明；现行命令见 [Web 指南](../development/desktop-and-web.md#web-与静态导出)。

## 已移出工作树的材料

- 早先的 `docs/development/` 草案、逐阶段日志与运行证据已移出工作树；引用指向[清理前的固定快照](https://github.com/wxohyer/cell/tree/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development)。现行开发指南只保留[构建验证](../development/build-and-test.md)、[平台入口](../development/desktop-and-web.md)、[调试性能](../development/debugging-and-performance.md)与[维护规则](../development/documentation-guide.md)，不沿用历史命令作为现状。

- 原 `docs/evidence/` 在 `82fa3c29` 删除。必要的引用指向[删除前的固定快照](https://github.com/wxohyer/cell/tree/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence)。有本地历史时，也可通过 `git show 41343e6c11923e351eaba16f63021bcdcfe09c79:<仓库相对路径>` 查阅；LFS 工件仍取决于历史对象是否可用。
- 旧导航中的逐阶段链接可在[整理前的文档中心](https://github.com/wxohyer/cell/blob/178e979e/docs/README.md)查到，链接内提到的 `docs/evidence/` 路径使用上面的固定快照。当前架构与命令不从旧导航推断。
- 保存新记录时写清代码提交、目标平台、原始数据或其可访问出处、结论与未验项目，不把历史统计复制到活跃入口。
