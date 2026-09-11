# db

`db` 是 Cell 工程数据的持久化 crate。注意：项目级 Markdown 文档位于仓库根目录的
`docs/`，本目录名称表示领域中的 Document，不是通用文档目录。

## 职责

- 使用统一类型化 ID 标识工程、资源、资源版本和工程检查点；
- 定义 `.cell`、`.cellarchive` 和 `.cellpack` 的容器身份，并创建、打开和校验 `.cell`
  目录工程；
- 维护可仅加载元数据的资源目录；
- 使用 SHA-256 内容寻址对象存储正文，相同内容只保存一份；
- 提交不可变资源版本、建立工程检查点并切换当前版本；
- 以可逆领域操作和原子 `ChangeSet` 提供有预算、可合并的撤销/重做内核；
- 只读导入旧 RON 工程，并把旧文档、画布和节点 ID 确定性迁移为类型化 ID；
- 定义 `Project`、`Document`、`Canvas` 和持久化节点模型；
- 加载和保存工程数据；
- 在 Desktop 兼容层通过 `ProjectRepository` 和事务控制旧 RON 工程写入；
- 提供快照式撤销/重做历史。

## 非职责

- 不执行 Blueprint 图；
- 不处理画布命中测试或节点绘制；
- 不拥有 winit、wgpu 或 UI 生命周期；
- 不作为其他 crate 文档的存放目录。

## 公共入口

- `ResourceRepository` / `ResourceCatalog`
- `validate_catalog`：供加载与上层事务候选共同使用的只读不变量校验
- `ProjectWorkspace` / `ProjectLayout` / `ProjectManifest` / `ProjectContainerKind`
- `ProjectId` / `AssetId` / `AssetRevisionId` / `BlobId`
- `AssetRecord` / `AssetRevision` / `ProjectCheckpoint`
- `ReversibleOperation` / `ChangeSet` / `OperationHistory`
- `LegacyProjectImporter` / `DocumentSnapshot`
- `AuthorizedResourceRepository` / `ResourceCapability`
- `ProjectLoader` / `ProjectSaver`
- `ProjectRepository` / `ProjectTransaction`
- `History`
- `Project` / `Document` / `Canvas`

## 工作区创建与刷盘

`ProjectWorkspace::stage` / `publish` 保留 staging 与不覆盖发布边界。刷盘已存在的
`project.json` 时使用可写、无创建/无截断的句柄；Windows 不允许用只读句柄完成该刷盘。
Unix 的目录刷盘仍单独处理，本修复不声明 Windows 目录刷盘具有相同持久性保证。
回归 `staged_workspace_sync_preserves_manifest_and_publishes` 检查刷盘前后字节保持、
目标未提前出现及发布后可重开。参见[main 审查与平台结果](../docs/development/cell-project-review-2026-09-11.md)。

## 多 Blob 读取

`AssetRevision.blobs` 的每个角色在版本内唯一。`ResourceRepository::load_revision_blob`
按角色读取单个 Blob；现有 `load_revision` / `load_current` 继续读取 `content`。
读取前检查调用预算与对象 metadata，读取时将上限收紧到声明长度，返回前校验长度、SHA-256
和取消状态。缺角色返回 `BlobRoleNotFound`；缺对象或损坏不能返回部分资源。
同一版本其它角色缺块不会阻止读取已请求的完好 Blob；完整资源图可用性由上层提交/加载校验。

不可信请求使用 `AuthorizedResourceRepository::load_revision_blob`，先验证资产读取权限和
版本归属，再访问 Blob。单 Blob 预算不是整个导入任务的累计预算。
该增量不新增受管工程的写入旁路；多 Blob 原子导入由 ProjectSession 的后续暂存/发布增量提供。

## 验证

```bash
cargo test --locked -p db
```

新资源仓库基于 `cell_storage::AsyncStorage`，因此内存、桌面和 Web 后端共享同一领域
契约。非受管仓库打开时读取 `project://catalog.json`；受管仓库读取 Head 2–5 指向且摘要校验通过的
Catalog，不读取作者正文。Head 5 为上层领域关系/格式屏障，默认新项目仍由 Project 创建为 4；
db 不解释三维格式或代替 Project 迁移与关系校验。资源正文位于
`project://objects/<hash-prefix>/<sha256>`，在请求具体版本时才读取并校验。

当前实现已包含资源级不可变版本、内容去重、当前版本回退、工程检查点和通用操作式
撤销/重做内核。旧的 RON `ProjectRepository` API 仅在 Desktop 保留，仍使用快照式 `History`；
其读写已统一经过 `cell_storage`，文档使用内容寻址文件并最后原子切换 Manifest，因此失败不会
破坏最后有效快照，但尚未接入新目录和操作内核。`LegacyProjectImporter` 可以只读加载旧目录，并通过单次
原子目录发布导入新仓库；源目录不会被改写。`AuthorizedResourceRepository` 为不可信
用户请求统一执行资源权限判定和审计，策略随目录持久化；底层 `ResourceRepository`
仅供可信宿主和内部迁移使用。受管项目的联合发布与恢复由上层 `cell_project::ProjectPublisher`
负责，不是 db 自建的第二套恢复系统；发布包仍属于后续实施范围。

`ProjectWorkspace::create` 可以建立包含 `project.json`、`Content/` 和内部 `.cell/` 的新
目录工程；应用把 `ProjectLayout::resource_storage_root()` 返回的 `.cell/` 路径挂载为
`project://`，再用 `ResourceRepository::create` 初始化资源目录。`.cellarchive` 归档和
`.cellpack` 发布包目前尚未实现，不能把扩展名识别误认为已有压缩、签名或挂载能力。

已接受的资源、版本、加载和权限演进方案见
[文档与资源管理系统](../docs/architecture/document-resource-system.md)，工程文件组织见
[工程容器格式](../docs/architecture/project-container-format.md)。其中每项能力以本文和源码
标明的落地状态为准。
