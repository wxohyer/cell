# blueprint 模块 MVP

该 crate 提供一个最小可用的蓝图解释器 + 调试器实现，用于验证图形化编程语言的运行时基础。

## 能力概览
- 基础图类型 `Graph`/`Node`，支持输入、常量、加法、乘法、输出四种节点
- 运行时 `Executor` 可递归求值，并维护执行缓存、调用栈
- 调试器接口 `Debugger` 可插拔，当前示例提供断点、单步等控制
- `ExecutionContext` 保存输入输出、断点集合、缓存等调试信息
- 内建 `build_sample_graph()` 构造 (a + b) → result 的演示图

## 使用方式
```rust
use blueprint::{build_sample_graph, Executor, ExecutionContext, Value};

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
impl Debugger for MyDebugger {
    fn on_paused(&self, node_id: &NodeId, ctx: &ExecutionContext) -> DebugDecision {
        println!("paused on {}", node_id);
        DebugDecision::Continue
    }
    fn on_node_executed(&self, node_id: &NodeId, value: &Value) {
        println!("{} => {}", node_id, value.to_string_lossy());
    }
}
```
通过 `Executor::with_debugger` 挂载，实现断点、单步等逻辑。

## 单元测试
`cargo test -p blueprint` 可运行内建测试，覆盖：
- 常规加法图执行
- 断点触发行为
- Step Into 单步模式

后续可以在此基础上扩展更多节点类型、值类型和调试指令。
