# blueprint

`blueprint` 定义 Cell 的运行时图、节点语义、值类型、执行器和调试接口。它不依赖
编辑器、UI、渲染或平台事件循环。

## 模块结构

- `value.rs`：`Value` 与 `ValueType`；
- `graph.rs`：`Graph`、`Node`、`NodeKind` 和连接关系；
- `execution.rs`：求值、可恢复控制流、调试器、日志和屏幕消息。

## 当前能力

- 数据图迭代合法性检查，递归求值有 64 层深度上限；输入/输出 pin 必须存在且类型兼容；
- 只缓存传递依赖全部为纯计算的节点；输入更新、循环迭代和恢复执行开始新缓存阶段；
- 事件、异步结果、输出、日志和子图不缓存，循环中的副作用按次执行；
- 同次运行和子图共享 100,000 步、累计 16 MiB 数据记账与取消标志；跨子图求值深度最多 64；
- 单值上限 1 MiB，日志/诊断列表最多保留 4,096 条；格式替换在分配前检查增长；
- BeginPlay、Branch、Delay、PrintString 等执行流；
- `Format Text`、`Append` 和类型化输入；
- 可恢复的 `FlowExecution`，由宿主逐帧推进 Delay；
- `Debugger` 与 `LiveValueListener` 扩展接口；
- 独立 `ExecutionContext` 和 `run_id`。
- Delay/PrintString 共用可失败的时长转换，超出 Duration 范围返回错误；PrintString 在输出副作用前校验。

## 边界

- `blueprint` 拥有运行语义，`blueprint_editor` 负责把可视图编译为运行时图。
- 执行器不读取 Widget、Shape、窗口或 GPU 状态。
- 宿主负责时间推进、通过 `ctx.budget.cancel()` 发出取消并显示结果；取消在下一求值/循环安全点生效。

## 验证

```bash
cargo test -p blueprint
```

编辑器模型见 [`blueprint_editor`](../blueprint_editor/README.md)，正式应用集成见
[`app/cell_editor`](../app/cell_editor/README.md)。

执行记录的墙钟时间使用共享 `web-time` 适配：桌面重导出标准库时间，浏览器使用其受支持的实现。
它只服务日志时间戳；Delay仍由宿主推进的 `Duration` 决定，不根据墙钟调度。
`execution_timestamp` 回归同时支持原生测试和 wasm-bindgen 浏览器测试。
