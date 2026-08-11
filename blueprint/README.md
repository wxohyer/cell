# blueprint 模块 MVP

该 crate 提供一个最小可用的蓝图解释器 + 调试器实现，用于验证图形化编程语言的运行时基础。

## 模块结构
- `value.rs`：定义运行时值类型及常用转换
- `graph.rs`：图/节点描述，支持数据连接以及 BeginPlay、Branch、Delay、打印节点间的执行连接；包含 `Format Text` 与 `Append` 字符串节点
- `execution.rs`：执行引擎、调试接口、上下文管理与示例图构建
- `tests/`：集成测试，验证执行流程与调试触发

## 能力概览
- `Graph`/`Node` 支持构建包含输入、常量、加法、乘法、条件、循环、事件、异步等待、子图等节点的数据流图
- `Executor` 递归求值，维护缓存、调用栈，记录执行日志并支持断点、单步调试
- `Executor::advance_flow` 以可恢复状态推进执行 pin；遇到 Delay 返回剩余时长，调用方可在后续帧继续
- `PrintString` 从类型化输入读取 String、屏幕/日志开关、Color、Duration 和 Name Key，可独立路由到日志和屏幕消息
- `ExecutionContext` 记录输入/输出、断点集合、事件收件箱、日志等调试信息，并带有独立 `run_id`
- `Debugger`、`LiveValueListener` trait 可插拔，实现自定义调试器和 Live Values 展示
- `build_sample_graph()` 提供 (a + b) → result 的演示图

## 使用方式
```rust
use blueprint::{build_sample_graph, ExecutionContext, Executor, Value};

let graph = build_sample_graph();
let mut ctx = ExecutionContext::default();
ctx.inputs.insert("a".into(), Value::Int(3));
ctx.inputs.insert("b".into(), Value::Int(5));
ctx.debug_mode = false;

let mut executor = Executor::new(&graph);
let result = executor.eval_node(&"n4".into(), &mut ctx).unwrap();
assert_eq!(result, Value::Int(8));
```

## 调试器说明
实现 `Debugger` trait 即可接收暂停通知：
```rust
use blueprint::{DebugDecision, Debugger, ExecutionContext, NodeId, Value};

struct MyDebugger;

impl Debugger for MyDebugger {
    fn on_paused(&self, node_id: &NodeId, _ctx: &ExecutionContext) -> DebugDecision {
        println!("paused on {}", node_id);
        DebugDecision::Continue
    }

    fn on_node_executed(&self, node_id: &NodeId, value: &Value) {
        println!("{} => {}", node_id, value.to_string_lossy());
    }
}
```
然后通过 `Executor::with_debugger` 挂载，实现断点、单步等逻辑。若需要主动控制单步，可调用 `request_step_into/over/out`。

## 测试
`cargo test -p blueprint` 将运行：
- `execution` 模块内的核心单元测试（三项）
- `tests/interpreter_tests.rs` 中的三个集成测试（加法、常量乘法、断点统计）

后续可以在此基础上扩展更多节点类型、值类型与调试指令。

## 规划路线
- [x] **节点族扩展**：已新增条件分支、循环、事件触发、异步等待和子图节点骨架。
- [x] **Pin 类型系统**：提供基础类型检查与自动转换，输出友好的报错信息。
- [x] **时间旅行调试**：执行日志记录节点输入/输出，可用于回放分析。
- [x] **Live Values 可视化**：通过 `LiveValueListener` 推送每个 pin 的最新值。
- [ ] **热重载协议**：基于 WebSocket 或 wry IPC 打造编辑器⇆运行时通道，支持断点同步、热更新、工程读写。
- [ ] **编译后端**：将 IR 编译到 TypeScript / Rust 等目标语言，对热点子图生成高性能实现。
- [x] **多实例隔离**：运行上下文持有独立 `run_id`，可并行调试多个实例。
