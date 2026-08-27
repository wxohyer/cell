# editor

`editor` 是平台无关的 Blueprint 可视编辑模型。它管理画布变换、节点模板、Pin、
选择、移动、类型化连接、运行状态，并把当前可视图编译成 `blueprint::Graph`。

## 职责

- `BlueprintEditor` 及其节点、连接和画布状态；
- Pin 方向、类型和连接校验；
- 编辑器节点属性；
- `compile_runtime_graph` 及编译错误；
- 覆盖全部现有节点模板的 `BlueprintNodeRegistry`，以及把图、节点、Pin、连接和当前
  Affordance 投影为 `cell_semantics` 快照的只读适配器；
- 平台无关的视图变换和命中计算所需数据。

## 非职责

- 不创建窗口或 wgpu surface；
- 不绘制 UE 风格节点和连线；
- 不直接运行固定示例图；
- 不持久化工程文件。

## 依赖

`editor` 只直接依赖 `blueprint` 与 `math`。`blueprint` 不得反向依赖 `editor`。

语义适配器直接依赖 `cell_id` 和纯协议 `cell_semantics`，用文档 ID 为现有局部节点 ID
建立迁移期稳定路径。当前原型允许查询和 dry-run 验证，并公开未来的
创建、移动、属性修改与连接 Action schema；在文档 Revision、事务和 Undo 接入前，
`apply_action` 明确返回只读原型诊断，不会修改图。

## 验证

```bash
cargo test -p editor
```

应用集成见 [`app/cell_blueprint`](../app/cell_blueprint/README.md)。
