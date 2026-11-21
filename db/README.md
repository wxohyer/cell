# db

`db` 拥有 Cell 的资源目录、内容寻址版本、工程容器模型、权限与可逆历史内核。
项目编排由 `cell_project` 负责，领域正文由各领域 Adapter 校验。

## 当前格式

正在接入的文档分区格式使用独立的 `cell-document-project/1` 引导标识。`DocumentStorageBootstrap` 严格解码规范入口，`DocumentStorageRecordRef` 在读段之前检查长度和 64 位偏移。两种引导入口分别验证自身身份。桌面默认格式的切换须通过[首编验收](../docs/architecture/document-scoped-project-storage.md)。

当前单一新格式以 canonical `ProjectBootstrap` 标识项目，只持久保存 `format`、`version`
和完整 `project` 身份，bootstrap 读取上限为64KiB。项目设置、Catalog、历史和作者状态
由Project在同一已验证HEAD下加载，不把bootstrap扩充为第二份作者或设置权威。
新格式与旧格式兼容安排以[ADR-0035](../docs/adr/0035-single-project-format-baseline.md)为准。

`ProjectWorkspace`提供目录拓扑与项目身份视图；其`open`合成的`ProjectManifest`不承诺
保留创建参数的name/time/extensions。正式Session暴露的实际设置由Project加载。
P1阶段的v2能力信封是历史合同，不能作为当前Manifest/Bootstrap读入口的支持声明；
当前入口拒绝旧版本、未知身份、非canonical字节及超限bootstrap。资源修订、Blob ID、
Checkpoint和事务generation继续使用各自语义，db不自动迁移或另建发布权威。

项目设置 `raytracing_enabled` 默认为 false；旧 Manifest 与 Catalog metadata 缺少字段时按关闭读取。
该布尔值由 ProjectSettings 及其 metadata/manifest 映射承载，随原项目设置事务持久化。

## 公共入口

- `ProjectWorkspace` / `ProjectLayout` / `ProjectManifest`：创建、只读解析和校验 `.cell` 目录。
- `ProjectWorkspace::open_with_manifest_reader`：同一拓扑、格式与 Manifest 校验可接受调用方
  的原始字节 reader；不另建项目正文或权限规则，不沿用 settings 读取路径的大小门。
  reader 的原始缓冲准入不代表 Serde、extensions 或校验临时图的完整内存预算。
- `ResourceRepository` / `ResourceCatalog` / `validate_catalog`：元数据目录、退休身份、不可变版本与检查点。
- `ProjectId` / `AssetId` / `AssetRevisionId` / `BlobId`：持久身份及 SHA-256 内容寻址。
- `AuthorizedResourceRepository` / `ResourceCapability`：统一读取权限与审计。
- `ReversibleOperation` / `ChangeSet` / `OperationHistory`：有预算的可逆操作历史。

P3.1a 的 `OperationHistory` 内存存储采用不可变共享根；clone／capture 不枚举历史，
备份读取通过显式有序借用视图。操作须满足稳定计费与 clone 语义状态隔离合同；它不是
驻留内存或完整对象闭包计费，也不改变当前持久历史 codec。接受前来源与故障边界见
[共享内存历史根](../project/docs/shared-history-roots.md)，实际验收状态见
[P2／P3 记录](../docs/development/large-document-p2-p3-progress.md)。

R1c增加 `HistoryNodeView::lease()` / `HistoryNodeLease`，让异步历史投影拥有单个不可变
节点。捕获、clone及count/charge/height读取均不枚举子树；`parts()`仍是借用，调用方
显式取得子节点lease并对遍历计费。weak节点身份只用于进程内缓存，不代表持久对象或
作者权限。历史精确闭包、预算、接受和发布仍由Project负责，见
[History续接合同](../project/docs/reference-wal-reservations.md#r1c接受前的可续接历史准入)。

新建 `.cell` 工作区在隐藏暂存目录完成 Manifest、当前 Catalog、Session 与 Head 直接发布，
再通过 ProjectStoreProvider 原子公开路径。仅 `ProjectWorkspace::create` 不代表已创建完整可打开项目。
`ResourceRepository` 未受管模式服务于受控初始资源暂存；受管写入统一由 ProjectSession 发布。
受管读取验证当前 Head 的受支持版本、必需能力和 Catalog 摘要；P1 的 v1 祖先仅由 Project 有界验证。
受管 Catalog 的 publication 私有 CAS 可为原始字节或 `CELLOBZ1` 有界 zlib 封装；
`publication_object_codec` 只处理物理字节，不改变 Blob ID 或逻辑长度。
ResourceRepository 打开受管目录先解封装再校验逻辑摘要（Catalog 限额 64 MiB）。
资源 CAS 保持原字节，不使用此 codec；Project 持有写者租约后编排无损精简，
详见 [Publication 对象精简](../project/README.md#publication-对象无损精简)。
旧程序不能读取新压缩对象，回退使用升级前完整备份。

## 多 Blob 与版本

每个 `AssetRevision.blobs` 角色唯一。`load_revision_blob` 按角色读取具体版本，先检查权限、
资产归属、metadata 和调用预算，读取后验证长度、SHA-256 与取消状态。
完整项目关系和作者正文由 Project/领域 Adapter 校验，db 不执行 Blueprint 或 UI。
在 aarch64 上启用 sha2 的硬件检测与软件回退；内容寻址字节仍使用 SHA-256。

`.cellpack` 当前打包与身份重映射由 `cell_project` 拥有；扩展名识别不代表 db 自行实现包导入。
第三方来源格式继续由正式导入器负责，新 Cell 输出采用当前基线。

## 验证与导航

```bash
cargo test --locked -p db
```

[文档与资源管理系统](../docs/architecture/document-resource-system.md) ·
[工程容器格式](../docs/architecture/project-container-format.md) ·
[ProjectSession](../project/README.md)
