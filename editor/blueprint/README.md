# blueprint_editor

`blueprint_editor` 是平台无关的 Blueprint 可视编辑模型。它管理画布变换、节点模板、Pin、
选择、移动、类型化连接、运行状态，并把当前可视图编译成 `blueprint::Graph`。

## 职责

- `BlueprintEditor` 及其节点、连接和画布状态；
- `author_commands::BlueprintAuthorPlan` 对节点、Pin、批量移动与属性操作做无窗口
  的语义请求规划；Host 仍提供冻结基线、命令 ID、权限和唯一 Session 提交；
- Pin 方向、类型和连接校验；
- 编辑器节点属性；
- `compile_runtime_graph` 及编译错误；
- 覆盖全部现有节点模板的 `BlueprintNodeRegistry`，以及把图、节点、Pin、连接和当前
  Affordance 投影为 `cell_semantics` 快照的适配器；
- Revision 化、无内建 Undo 的 `BlueprintEditSession`，以及接入项目事务的
  `BlueprintProjectAdapter`；
- 平台无关的视图变换和命中计算所需数据。

## 非职责

- 不创建窗口或 wgpu surface；
- 不绘制 UE 风格节点和连线；
- 不直接运行固定示例图；
- 不持久化工程文件。

## 依赖

`blueprint_editor` 依赖 `blueprint_definition`、`blueprint`、`math`、`cell_id`、`cell_semantics`、`cell_project` 等共享契约；
准确依赖和 feature 以 Cargo.toml 为准。`blueprint` 不得反向依赖 `blueprint_editor`。

作者节点和 Pin 使用类型化 UUID，schema 2 的连线保存持久 Pin 引用；
运行图保留密集索引。语义路径绑定资产、节点与 Pin 完整身份。只读
`BlueprintSemanticAdapter` 负责快照/验证；`BlueprintEditSession` 可执行创建、移动、属性、连接
、断开 Pin 全部连接和删除 Action 并推进文档 Revision，但故意不保存独立 Undo 历史。应用写入通过
`BlueprintProjectAdapter` 编码工作副本，再由 `cell_project` 的同一 ChangeSet/History 发布、
撤销和保存。提交校验节点/Pin 身份、属性与连线等可持久化结构；即使运行图尚未
连通，也允许保存作者工作。`compile_runtime_graph` 只在执行/编译时检查可执行性。
发布写 Content 源文件、不可变 Blob 和 AssetRevision。
权威 Diff 使用完整内部快照；公开 Query 的 256 默认页和 4096 上限不影响事务比较。

旧数字身份通过[项目领域迁移](../../docs/architecture/project-domain-migration.md)显式升级；
普通加载和写引用不接受旧格式。复制同时重映射保存基线与草稿中的节点和 Pin。

## 验证

```bash
cargo test -p blueprint_editor
```

正式应用集成见 [`app/cell_editor`](../../app/cell_editor/README.md)。

授权查询和审阅后应用使用[项目领域发现端口](../../docs/architecture/project-domain-discovery.md)，
查询读取当前草稿，领域适配器不建立独立历史。

## Blueprint 属性与动态 Pin

`blueprint.pin_disconnect` 以完整持久 Pin SemanticRef 为 target，不带参数；输入/输出均可
断开全部关联边，并通过同一项目历史撤销/重做。不存在、已删除或跨文档 Pin 引用拒绝执行。

`blueprint.property_set` 沿用 `blueprint.property_name`（Text）和
`blueprint.property_value`。除 title/enabled/value 外，Print String 支持以下属性：

| property_name | value |
| --- | --- |
| `blueprint.text` 或 `blueprint.value` | Text，正文；保留其它设置 |
| `blueprint.print_to_screen` / `blueprint.print_to_log` | Bool |
| `blueprint.duration` | Number，使用运行时相同的时长校验 |
| `blueprint.text_color` | Text：`cyan`、`yellow`、`red`、`white` |
| `blueprint.key` | Text |
| `blueprint.arguments` | Format Text 专用；Number 整数或 Integer，范围 1–8 |

Format Text 参数数改变保留存续输入与输出 Pin 身份；减少参数会删除对应输入连线，增加时
分配新 Pin ID，不能复用已删除身份。语义快照包含完整高级属性和参数数量，使权威 Diff
覆盖实际持久变化。保存仍经原有编码、身份和连线校验；可执行性由运行图编译
单独报告，不另建历史或文件格式。

## 选区片段与批量编辑

`copy_blueprint_fragment(&BlueprintEditor, &[NodeId])` 提取当前选区的不可变 JSON 快照，
不修改作者状态。片段带 `cell.blueprint` 领域与独立 schema 1，包含完整节点属性、尺寸、
动态 Pin 身份和片段内部连线；外部连线不进入片段。项目/资产来源与系统剪贴板传输由调用方
封装，领域片段本身不依赖源文档在粘贴时仍然存在。

以下图级 Action 均以当前资产与图身份组成的 `blueprint.graph` 为完整 target，
经原有 Project Command / Adapter 一次生成候选、一次历史和完整 Diff：

| 操作 | 参数 |
| --- | --- |
| `blueprint.nodes_move` | `blueprint.nodes`：完整节点引用 List；`blueprint.positions`：按同一顺序的 `[x,y]` List。先验证整个集合及坐标，再原子更新；一次 Undo |
| `blueprint.nodes_delete` | `blueprint.nodes`：List，元素为当前文档的完整节点 SemanticRef |
| `blueprint.nodes_duplicate` | 同上，另有 `blueprint.offset_x` / `blueprint.offset_y`：Number |
| `blueprint.fragment_paste` | `blueprint.payload`：Text；另有同上两个坐标偏移 |

偏移使用蓝图作者坐标；片段与目标位置必须有限且绝对值不超过 10,000,000。片段最大
1 MiB、4,096 节点、16,384 连线，动态参数范围 1–8；空片段、失效/跨文档引用、重复身份、
错误模板属性、缺失/非法 Pin 和同输入重复连线均拒绝。批删先验证全部引用，再清理节点及
关联边；粘贴先验证整个片段与目标累计节点/连线预算，再分配全部新 Node/Pin ID 和重建
内部边，不部分插入。目标累计上限同为 4,096 节点和 16,384 连线。
复制和粘贴保留标题；旧 `blueprint.node_clone` 继续追加 ` Copy`，共享相同的动态 Pin 重映射。

无窗口回归见 `tests/fragment.rs` 与 `tests/project_session.rs`，覆盖全模板与动态 Pin、
复制后删除源节点、批量原子性、重复生成新身份、一次 Undo/Redo 以及保存重开。

## 纯定义与图身份

持久 Node/Pin/Connection、模板和属性 DTO 由 [blueprint_definition](../../blueprint_definition/README.md)
拥有，原导入路径继续 re-export，`bpnode`/`bppin` UUID 和 schema 2 编码保持兼容。
`BlueprintEditor::to_graph_data/from_graph_data` 是纯图与编辑投影的边界；
`compile_graph_data` / `compile_definition_graph` 保留本模块的编译职责。

`GraphTarget::LegacyMain` 只对应旧 `graph/main`；新定义用 DefinitionId + GraphId，
节点路径为 `behavior/<definition>/graphs/<graph>/nodes/<node>`。AuthorPlan、语义适配与
EditSession 均接受显式图目标，校验完整身份；不按路径末尾的节点 ID 猜测目标。
项目 Controller 与前端视图租约包含项目、所属资产和图目标，迟到回执仍由项目消费，
不能安装到已切换的图。资源内嵌持久格式在 M2 接入，M1 不将旧 schema 2 当新格式使用。
