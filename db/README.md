# db

`db` 提供 Cell 的资源目录、持久身份、内容寻址版本、权限化读取与可逆历史原语。
`cell_project` 编排会话与发布，领域 Adapter 校验具体正文；`db` 不执行 Blueprint 或 UI。

## 两个独立的 Bootstrap 入口

| 入口 | 接受的格式 | 边界 |
| --- | --- | --- |
| [`DocumentStorageBootstrap`](src/document_storage.rs) | `cell-document-project` v3 | 当前编辑器及本地 CLI 的文档分区工程。只接受规范 JSON，最多 512 字节；拒绝 v1、v2 和 packed。`DocumentStorageRecordRef` 在读段前约束非零长度、有界范围和 64 位偏移。 |
| [`ProjectBootstrap` / `ProjectWorkspace`](src/project_layout.rs) | `cell-packed-project` v1 | 独立旧会话使用，不能读取 v3 文档。Bootstrap 最多 64 KiB，仅存格式、版本和工程身份；合成的 Manifest 不保留创建参数中的名称、时间和扩展，不替代会话设置。 |

`db` 不自动升级或在入口间回退。v2 → v3 的显式桌面离线流程由 [Project](../project/README.md#当前工程格式与兼容边界) 负责；
格式外壳的版本不等于领域正文或资源修订版本。单独创建 `ProjectWorkspace` 只准备目录拓扑，
不等于已发布完整可打开项目。`open_with_manifest_reader` 允许调用方提供原始字节 reader，
但原字节缓冲准入不覆盖解析器或校验临时对象的堆分配。

## 资源、版本与历史

- `ResourceRepository` / `ResourceCatalog` / `validate_catalog`：资源元数据、退休身份、不可变版本与检查点。
  受管模式的写入由 ProjectSession 发布。独立的受管 Catalog 读取在限额内解封装后核对逻辑摘要；
  私有 `CELLOBZ1` 不改变 Blob ID、原始逻辑长度或资源 CAS，见 [Publication 对象精简](../project/README.md#publication-对象无损精简)。
- `ProjectId` / `AssetId` / `AssetRevisionId` / `BlobId`：持久身份与 SHA-256 内容寻址；aarch64
  的硬件加速和软件回退产生相同内容摘要。资源版本的 `blobs` 角色唯一，`load_revision_blob`
  按角色读取前核对权限、资产归属和读取预算，读取后核对长度、摘要与取消状态。
- `AuthorizedResourceRepository` / `ResourceCapability`：统一授权读取和审计。
- `ReversibleOperation` / `ChangeSet` / `OperationHistory`：有预算的可逆操作和不可变共享历史根。
  clone/capture 不枚举历史，`HistoryNodeView::lease()` 拥有一个节点，访问子节点按实际遍历计费。
  弱节点身份不是持久对象或作者权限。共享根的内存合同见[共享历史根](../project/docs/shared-history-roots.md)；
  当前文档会话有独立的每文档历史生命周期，不能将旧的全项目历史直接套用到 v3。

旧 Manifest 或 Catalog metadata 缺少 `raytracing_enabled` 时按关闭读取；它是设置字段的
缺省语义，不表示兼容另一代工程格式。

`.cellpack` 的资源筛选、打包与身份重映射属于 [Project 资源包](../project/docs/resource-package.md)。

## 验证与导航

```bash
cargo test --locked -p db
```

[文档与资源管理系统](../docs/architecture/document-resource-system.md) ·
[文档工程存储](../docs/architecture/document-scoped-project-storage.md) ·
[Project 会话](../project/README.md)
