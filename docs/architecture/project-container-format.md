# 工程容器格式

> 状态：`.cell/` 目录工程与 `.cellpack` 作者资源交换已实现；`.cellarchive` 归档待实现。
> 新增 `.cellapp` 用于发布运行，实施与验收进度见[共享运行层实施记录](../development/cell-player-implementation-progress.md)。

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

```text
MyProject.cell/
├── project.json
├── Content/
│   ├── UI/
│   ├── Blueprints/
│   ├── Documents/
│   ├── Scenes/
│   └── Assets/
│       ├── Images/
│       ├── Fonts/
│       ├── Models/
│       ├── Materials/
│       └── Audio/
└── .cell/
    ├── HEAD.json             # 受管项目唯一发布指针
    ├── catalog.json          # 独立仓库 Catalog；独立仓库目录入口
    ├── publication/
    ├── objects/
    ├── refs/
    ├── journal/
    └── recovery/
```

- `project.json` 是轻量工程清单，保存格式版本、`ProjectId`、显示名称、时间和入口资源；
- `Content/` 保存作者可识别、可直接组织的声明式 UI、Blueprint、工程文档和源资源；
- `.cell/` 是 `db` 管理的内部数据根，不作为用户手工编辑入口；
- 独立 ResourceRepository 将 `.cell/` 挂载为 `project://`；受管项目的 ProjectSession
  挂载整个工程，以 `.cell/HEAD.json` 发布 Catalog/Session，详见[当前状态格式](project-state-format.md)；
- `publication/` 存放状态对象和提交日志，`recovery/` 保存当前会话恢复记录。

`Content/` 中的路径用于展示和工程组织，不是资源身份。被资源系统管理的对象仍使用
`AssetId`，版本正文仍进入内容寻址的 `objects/`。应用或领域适配器负责把可编辑源文件
注册为资源，`db` 不解释 UI、Blueprint 或 Markdown 的业务语义。

## Explorer 投影边界

已批准的 Project Explorer 目标默认以项目名称为唯一根节点，并把 `Content/` 下的 UI、Blueprints、
Documents、Scenes 和 Assets 扁平显示在项目根下；`.cell/`、`project.json`、对象存储、恢复日志
和缓存默认隐藏。该树是 ProjectManifest、Content 组织、ResourceCatalog、WorkingCopy 与权限的
展示投影，不是第二份权威目录。

Explorer 的重命名、移动、删除和导入不得直接调用文件系统。目标流程必须通过项目事务同时更新
Content 组织和受管资源元数据，保持 `AssetId` 不变。详细提案见
[项目会话、单一 Explorer 与统一事务系统](project-session-explorer.md)，已确认交互见
[Project Explorer 产品规范](../product/ui/project-explorer.md)。当前 Project Browser 经统一 Project Command 完成作者目录操作。

## `project.json`

第一版示例：

```json
{
  "format": "cell-project",
  "format_version": 1,
  "project_id": "project:00000000-0000-7000-8000-000000000001",
  "name": "My Project",
  "created_at": "2026-08-17T08:00:00Z",
  "updated_at": "2026-08-17T08:00:00Z",
  "entrypoints": {
    "main.ui": "asset:00000000-0000-7000-8000-000000000002"
  }
}
```

入口采用可扩展的“角色到 `AssetId`”映射，而不是把应用业务写死在底层格式中。角色名只
允许字母、数字、`-`、`_` 和 `.`。遇到未知格式或未知版本时必须明确拒绝打开，不能猜测
解析。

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

`ProjectWorkspace::create` 只接受以 `.cell` 结尾且尚不存在的目标。它先在同级临时目录
完成整个结构，再重命名到目标位置，避免应用看到半初始化工程。`ProjectWorkspace::open`
会检查清单、格式版本和必要目录，但不会自动创建 `catalog.json`；资源目录仍由
`ResourceRepository::create` 初始化。

旧 RON 工程、旧 Cell 文件与目录均退出支持；项目创建发布完整当前 Head，打开不会迁移或
补造旧元数据。当前协议见[格式基线](format-baseline.md)。
