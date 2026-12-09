# 工程容器格式

> 状态：`.cell/` 目录工程与 `.cellpack` 作者资源交换已实现；`.cellarchive` 归档待实现。
> 新增 `.cellapp` 用于发布运行，实施与验收进度见[共享运行层实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)。

Cell 将“正在编辑的工程”“用于交换的归档”“发布运行包”和“可随时删除的调试导出”
分开管理，避免把源数据、历史数据和临时检查文件混在一起。

## 工程与分发容器

| 后缀 | 角色 | 可编辑 | 当前状态 |
| --- | --- | --- | --- |
| `.cell/` | 日常工作的目录工程 | 是 | 已实现目录创建、清单读写与结构校验 |
| `.cellarchive` | `.cell/` 的可恢复压缩快照，用于备份和交换 | 解包后编辑 | 格式待实现 |
| `.cellpack` | 作者资源及依赖的可移植交换包 | 经统一 Project 导入后编辑 | `cell_project::resource_package` 已实现 |
| `.cellapp` | 剔除作者辅助信息的发布运行包 | 否 | 容器/制作/Native 实施中，见实施记录 |

`.cellarchive` 不是日常工作目录，编辑器不在压缩文件内部直接修改内容。`.cellpack` 保留作者资源
语义及精确依赖，通过 Project 的受控导入接入工程；不能交给 Cell 当运行包执行。其实现见
[resource_package](../../project/src/resource_package.rs)。

`.cellapp` 使用独立的 Header、清单、精确来源索引和分块压缩/完整性校验，由制作端沿保存基线生成。
运行包保留执行程序、实例绑定、UI 运行树、Scene 和必要资源，剔除 Undo/恢复、编辑历史及蓝图布局。
格式和平台变体合同见[共享运行与发布格式](cell-player-and-release-design.md)，实现见
[cell_release](../../release/README.md) 与 [cell_publish](../../publish/README.md)。摘要校验不等于执行授权。

## `.cell/` 布局

当前文档工程以 `project.json` 中的 `cell-document-project`、版本 `3` 和 `ProjectId` 引导。
`.cell/HEAD.json` 选择 Author 和 Saved 目录、各自项目元数据、检查点和有界日志；文档记录、目录页
及资源数据是 `.cell/document-storage/segments/` 中的不可变范围。工程内部文件不是手工编辑入口；
逻辑资源路径用于展示和组织，稳定身份仍由 `AssetId` 表示。见[当前格式](format-baseline.md)和
[文档分区存储](document-scoped-project-storage.md)。

`Content/` 源树加 `publication/`、`objects/` 的布局属于[旧受管格式](project-state-format.md)；
它不是当前工程正文的第二个权威，也不能据此填写新的 Bootstrap。

## Explorer 投影边界

Project Browser 投影会话选择的项目元数据、文档目录和权限，不把工程内部文件绘成作者资源。
重命名、移动、删除和导入经 Project Command；改名与移动不改变 `AssetId`，也不直接移动底层段。
交互见 [Project Explorer 产品规范](../product/ui/project-explorer.md)。

## `project.json`

文档工程的 Bootstrap 只含 `format`、`version` 和 `project`。显示名称和入口属于会话的项目元数据，
不在 Bootstrap 中。具体规范字节和拒绝负例见 [Bootstrap codec](../../db/src/document_storage.rs)。

## 虚拟存储映射

| 命名空间 | 建议内容 | 是否属于权威工程数据 |
| --- | --- | --- |
| `project://` | `.cell/` 内的目录、对象、引用和恢复数据 | 是 |
| `package://` | 由宿主挂载的包内只读字节 | 取决于所属包；挂载本身不授予项目写入或函数执行权 |
| `user://` | 用户偏好、最近工程和本机配置 | 否 |
| `cache://` | 缩略图、编译结果和可重建缓存 | 否 |
| `temp://` | 单次会话临时文件 | 否 |

命名空间由 `cell_storage` 提供字节存储能力；资源身份、版本和工程容器语义仍由 `db`
负责。

## 调试导出

OBJ、glTF、截图、帧抓取和诊断日志不是工程权威数据，不放入 `.cell/`，也不进入 Git。
仓库根目录使用被忽略的 `exports/` 作为本地默认位置：

```text
exports/
└── MyProject/
    └── 2026-08-17_16-20-05/
        ├── ui-batched.obj
        ├── ui-hierarchy.gltf
        ├── textures/
        └── export.json
```

每次导出使用独立时间目录，避免覆盖证据；`export.json` 可记录来源工程 ID、导出命令、
应用版本和时间。需要长期共享的样本应经人工筛选后放入明确的测试夹具或发布附件，不能
因为位于 `exports/` 就被当成可恢复数据。

## 创建与打开

正式创建由 `ProjectLifecycleCommands` 编排，普通打开调用 Provider 的 `open_document_project`。
Reader 先识别 Bootstrap 的确切格式和版本，不尝试旧布局，也不补造旧元数据。Native 的显式
离线 v2 → v3 工具是单独入口；支持范围见[格式基线](format-baseline.md)。
