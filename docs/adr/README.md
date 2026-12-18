# 架构决策记录

ADR 用于记录影响多个模块、难以从代码直接看出原因的长期决定。

## 状态

- `Proposed`：等待评审。
- `Accepted`：已经采纳；不代表实施或验收已完成。个别格式或实现可被后续决策替代，见各 ADR 的范围说明。
- `Superseded`：已被后续决策替代，保留原授权与决策依据。
- `Rejected`：讨论过但未采用。

## 模板

```md
# ADR-NNNN：标题

- 状态：Proposed
- 日期：YYYY-MM-DD

## 背景

## 决策

## 后果

## 替代方案
```

## 已采纳决策

当前格式与强制开发契约从[架构导航](../architecture/README.md)和[顶层架构契约](../architecture/architecture-contract.md)进入，不用旧 ADR 的版本号推断现行 codec。早期 `ADR-0001` 至 `ADR-0054` 原文已移出工作树归档（链接指向清理前固定快照 `cbc8b55fb8d1`）；后续涉及修订顶层架构契约的重大长期决策继续在此新增。

- [ADR-0054：属性 Pin 的确认身份与同值求值](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0054-confirmed-property-pin-birth.md)

- [ADR-0053：启用状态的局部语义变化与严格 Diff 格式](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0053-enabled-state-semantic-diff.md)

- [ADR-0044：联合资源生命周期与稀疏 Saved](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0044-resource-lifecycle-and-sparse-saved.md)

- [ADR-0043：已有资产路径与逻辑保存选择](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0043-reference-asset-paths-and-saved-selection.md)

- [ADR-0042：纯目录删除记录与原路径恢复](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0042-folder-trash-bundle-and-restore.md)

- [ADR-0041：纯空目录子树改名、移动与默认目录策略](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0041-empty-folder-subtree-rename-and-move.md)

- [ADR-0040：目录三层持久根与正式创建命令](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0040-reference-project-folders-and-creation.md)

- [ADR-0039：正常项目分片、设置事务与有效能力](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0039-reference-project-settings-and-effective-capabilities.md)

- [ADR-0038：命令结果事实与详情分层](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0038-command-result-facts-and-details.md)

- [ADR-0001：工作区分层与依赖方向](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0001-workspace-layering.md)
- [ADR-0002：编辑器图与运行时图分离](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0002-editor-runtime-separation.md)
- [ADR-0003：桌面与 Web 共享核心逻辑](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0003-cross-platform-ui.md)
- [ADR-0004：cell_core 作为统一基础层](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0004-cell-core-foundation.md)
- [ADR-0005：独立权限基础模块](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0005-shared-permission-foundation.md)
- [ADR-0006：统一文档与资源存储](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0006-document-resource-storage.md)
- [ADR-0007：统一类型化 ID](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0007-unified-typed-id.md)
- [ADR-0008：存储与资源语义分层](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0008-storage-resource-separation.md)
- [ADR-0009：Console 作为 Control 前端](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0009-console-control-frontend.md)
- [ADR-0010：区分编辑工程、交换归档与发布包](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0010-project-container-formats.md)
- [ADR-0011：统一 EUI 输入、事件、图层与焦点内核](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0011-eui-runtime-foundations.md)
- [ADR-0012：EUI Kernel 2 采用破坏式核心迁移](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0012-eui-kernel-2-breaking-migration.md)
- [ADR-0013：EUI 统一字体资源系统](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0013-eui-font-resource-system.md)
- [ADR-0014：EUI Console 抽屉与宿主帧策略分层](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0014-eui-console-and-frame-policy.md)
- [ADR-0015：统一语义协议与领域语义适配](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0015-cell-semantic-system.md)
- [ADR-0016：EUI 平台能力矩阵与条件编译边界](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0016-eui-platform-capability-matrix.md)
- [ADR-0017：每项目单一会话、Explorer 与事务历史](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0017-project-session-single-explorer.md)
- [ADR-0018：Unity 风格轻量 Scene 文档与旧场景迁移边界](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0018-lightweight-scene-document.md)
- [ADR-0019：拆分项目会话端口并统一远程 Gateway 边界](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0019-project-session-ports-and-remote-gateway.md)
- [ADR-0020：EUI 有序事务与资源版本](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0020-eui-ordered-transactions-and-resource-versions.md)
- [ADR-0021：完整语义投影与可逆 Diff](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0021-complete-semantic-diffs.md)

- [0022：项目发布指针与资源生命周期](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0022-project-publication-and-resource-lifecycle.md)

- [ADR-0023：持久作者身份与项目迁移屏障](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0023-persistent-author-identities.md)
- [ADR-0024：Draft 对象引用](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0024-draft-object-references.md)
- [ADR-0025：图标资源注册、光栅缓存与 EUI 准备边界](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0025-icon-resources.md)

- [ADR-0026：CPU 二维绘制与 SVG 所有权](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0026-cpu-graphics.md)
- [ADR-0027：三维领域、来源工具与课件特效边界](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0027-three-d-domain-and-effects.md)

- [ADR-0028：EUI 父级 Slot 与精确排列兼容边界](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0028-eui-slot-layout.md)

- [ADR-0029：统一 Editor Input、Command 与作品权威边界](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0029-editor-input-command-authority.md)
- [ADR-0030：内存优先作者会话与延迟项目发布](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0030-memory-first-editor-authoring.md)
- [ADR-0031：函数库声明业务错误的显式调用点捕获](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0031-library-business-error-capture.md)
- [ADR-0032：共享应用运行层与独立发布运行包](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0032-cell-player-and-runtime-package.md)
- [ADR-0033：按需字体轮廓、统一 Shaping 与灰度字形图集](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0033-demand-driven-font-shaping-and-raster.md)

- [ADR-0034：大文档作者根、分块发布与受预算历史](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0034-large-document-roots-and-chunk-storage.md)
- [ADR-0035：项目存储采用新的单一格式基线](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0035-single-project-format-baseline.md)

- [ADR-0036：作者文档规范入库、精确 Saved 与分阶段持久投影](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0036-canonical-author-documents-and-staged-persistence.md)

- [ADR-0037：工程创建按原 plan 正式恢复](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0037-original-creation-recovery.md)

- [ADR-0045：普通蓝图节点编辑的可逆结构增量](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0045-blueprint-node-topology-edits.md)

- [ADR-0046：普通蓝图连线编辑的可逆结构增量](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0046-blueprint-wire-topology-edits.md)

- [ADR-0047：蓝图界面能力投影与节点搜索租约](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0047-blueprint-ui-availability-and-search.md)

- [ADR-0048：普通蓝图节点属性的统一确认与可逆增量](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0048-blueprint-node-properties.md)

- [ADR-0050：普通资源创建与基础编辑复用现有项目权威](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0050-resource-creation-basic-editing.md)

## 历史格式与已替代方案

- [ADR-0051：有界完整领域候选与单一 Reference v3 基线](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0051-bounded-domain-full-candidates.md)（保留候选规则与批准记录；Reference v3 已被取代）
- [ADR-0052：普通独立蓝图受限属性的历史分支方案](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0052-restricted-blueprint-properties.md)（当前范围见 [ADR-0048](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0048-blueprint-node-properties.md)）
