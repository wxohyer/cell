# blueprint

`blueprint` 定义 Cell 的运行时图、节点语义、值类型、执行器和调试接口。它不依赖
编辑器、UI、渲染或平台事件循环。

## 模块结构

- `value.rs`：`Value` 与 `ValueType`；
- `graph.rs`：`Graph`、`Node`、`NodeKind` 和连接关系；
- `execution.rs`：求值、可恢复控制流、调试器、日志和屏幕消息。

## 当前能力

- 数据节点递归求值与缓存；
- BeginPlay、Branch、Delay、PrintString 等执行流；
- `Format Text`、`Append` 和类型化输入；
- 可恢复的 `FlowExecution`，由宿主逐帧推进 Delay；
- `Debugger` 与 `LiveValueListener` 扩展接口；
- 独立 `ExecutionContext` 和 `run_id`。

## 边界

- `blueprint` 拥有运行语义，`editor` 负责把可视图编译为运行时图。
- 执行器不读取 Widget、Shape、窗口或 GPU 状态。
- 宿主负责时间推进、取消策略和把执行结果显示到 UI。

## 验证

```bash
cargo test -p blueprint
```

编辑器集成见 [`editor`](../editor/README.md) 和
[`app/cell_blueprint`](../app/cell_blueprint/README.md)。
