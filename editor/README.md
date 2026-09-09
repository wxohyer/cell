# editor

`editor` 是平台无关的 Blueprint 可视编辑模型。它管理画布变换、节点模板、Pin、
选择、移动、类型化连接、运行状态，并把当前可视图编译成 `blueprint::Graph`。

## 职责

- `BlueprintEditor` 及其节点、连接和画布状态；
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

`editor` 依赖 `blueprint`、`math`、`cell_id`、`cell_semantics`、`cell_project` 等共享契约；
准确依赖和 feature 以 Cargo.toml 为准。`blueprint` 不得反向依赖 `editor`。

作者节点和 Pin 使用类型化 UUID，schema 2 的连线保存持久 Pin 引用；
运行图保留密集索引。语义路径绑定资产、节点与 Pin 完整身份。只读
`BlueprintSemanticAdapter` 负责快照/验证；`BlueprintEditSession` 可执行创建、移动、属性、连接
、断开 Pin 全部连接和删除 Action 并推进文档 Revision，但故意不保存独立 Undo 历史。应用写入通过
`BlueprintProjectAdapter` 编码工作副本，再由 `cell_project` 的同一 ChangeSet/History 发布、
撤销和保存。提交会校验运行图、写 Content 源文件、不可变 Blob 和 AssetRevision。
权威 Diff 使用完整内部快照；公开 Query 的 256 默认页和 4096 上限不影响事务比较。

旧数字身份通过[项目领域迁移](../docs/architecture/project-domain-migration.md)显式升级；
普通加载和写引用不接受旧格式。复制同时重映射保存基线与草稿中的节点和 Pin。

## 验证

```bash
cargo test -p editor
```

应用集成见 [`app/cell_blueprint`](../app/cell_blueprint/README.md)。

授权查询和审阅后应用使用[项目领域发现端口](../docs/architecture/project-domain-discovery.md)，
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
覆盖实际持久变化。保存仍经原有编码、身份校验和运行图编译；不另建历史或文件格式。
