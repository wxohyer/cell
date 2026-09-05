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

`editor` 只直接依赖 `blueprint` 与 `math`。`blueprint` 不得反向依赖 `editor`。

语义适配器用文档 ID 为现有局部节点 ID 建立迁移期稳定路径。只读
`BlueprintSemanticAdapter` 负责快照/验证；`BlueprintEditSession` 可执行创建、移动、属性、连接
和删除 Action 并推进文档 Revision，但故意不保存独立 Undo 历史。应用写入通过
`BlueprintProjectAdapter` 编码工作副本，再由 `cell_project` 的同一 ChangeSet/History 发布、
撤销和保存。提交会校验运行图、写 Content 源文件、不可变 Blob 和 AssetRevision。
权威 Diff 使用完整内部快照；公开 Query 的 256 默认页和 4096 上限不影响事务比较。

## 验证

```bash
cargo test -p editor
```

应用集成见 [`app/cell_blueprint`](../app/cell_blueprint/README.md)。
