# 历史方案与验收

这里索引固定候选的设计、迁移和测试记录。它们用于追溯问题与复跑旧基线，不代表当前默认格式、平台能力或未完成事项。当前入口在[文档中心](../README.md)。

| 主题 | 从这里查找 |
| --- | --- |
| 项目存储代次与性能 | [大文档实施记录](../development/large-document-authoring-progress.md) · [600–700 节点专项](../development/blueprint-storage-700-progress.md) · [冷恢复性能对照](../development/blueprint-cold-open-performance.md) · [长历史冷恢复](../development/blueprint-cold-open-resident-accounting.md) |
| Editor 模块化、输入与作者流程 | [早期边界审查](../development/editor-boundary-adoption.md) · [模块化实施与分片证据](../development/cell-editor-modularization-progress-2026-09-26.md) · [内存优先编辑实施记录](../development/editor-memory-first-implementation.md) |
| CLI 与自动化 | [CLI 实施记录](../development/cell-editor-cli-progress.md) · [Agent 实施记录](../development/cell-editor-cli-agent-progress.md) |
| 蓝图函数库 | [阶段记录](../development/blueprint-function-library-progress.md) · [里程碑](../development/blueprint-function-library-milestones.md) |
| 渲染、课件与独立运行器 | [光追实施记录](../development/path-tracing-implementation-progress-2026-10-05.md) · [内燃机 3D 实施](../development/engine-courseware-3d-progress.md) · [运行器实施记录](../development/cell-player-implementation-progress.md) |
| 系统改进与审计 | [系统改进验收](../development/system-improvement-acceptance.md) · [项目可靠性审查](../development/cell-project-review-2026-09-07.md) · [早期三维源码审计](three-d-system-audit-2026-09-08.md) |

## 渲染与 Web 验收

- [首次完整应用与 Web 光追验收](../development/evidence/full-acceptance-closure-2026-10-11/README.md) · [调整大小与首次管线准备](../development/evidence/web-resize-cold-closure-2026-10-12/README.md) · [三材质生命周期](../development/evidence/web-material-lifecycle-2026-10-12/README.md)。各批次的观察器、配方、浏览器与采样范围以各自记录为准。
- [同 Promise 与单项 FIFO](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/web-shared-promise-queue-2026-10-12/README.md) · [多等待项 FIFO](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/web-multi-fifo-2026-10-12/README.md) · [取消与重启](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/web-fifo-cancel-2026-10-12/README.md)。这些测试验证指定渲染队列，不代表 GUI 支持配方并发。
- [原 Web 开发页随附的启动故障与发布体积记录](https://github.com/wxohyer/cell/blob/178e979e97aa16d751d0cb74b97fa5d7e04ca946/docs/development/web-startup-and-sites.md)保留当时的说明；现行命令见 [Web 指南](../development/web-startup-and-sites.md)。

## 已移出工作树的材料

- 原 `docs/evidence/` 在 `82fa3c29` 删除。必要的引用指向[删除前的固定快照](https://github.com/wxohyer/cell/tree/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence)。有本地历史时，也可通过 `git show 41343e6c11923e351eaba16f63021bcdcfe09c79:<仓库相对路径>` 查阅；LFS 工件仍取决于历史对象是否可用。
- 旧导航中的逐阶段链接可在[整理前的文档中心](https://github.com/wxohyer/cell/blob/178e979e/docs/README.md)查到，链接内提到的 `docs/evidence/` 路径使用上面的固定快照。当前架构与命令不从旧导航推断。
- 保存新记录时写清代码提交、目标平台、原始数据或其可访问出处、结论与未验项目，不把历史统计复制到活跃入口。
