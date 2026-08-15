# Cell Runtime Control 终端适配器

本程序是 `cell_core::control` 的无图形验证入口。它只负责 stdin/stdout、ANSI 清屏和
终端提示符；变量、命令、权限、参数解析、来源优先级、历史与结构化结果全部来自
`cell_core`，不再维护另一套 Console 实现。

## 运行

```bash
cargo run -p console
```

可用输入示例：

```text
help
describe console.show_target
console.show_target
console.show_target false
set console.log_level debug
reset console.log_level
console.echo "hello Cell"
history
clear
app.exit
```

## 注册内容

| 名称 | 类型 | 作用 |
| --- | --- | --- |
| `console.show_target` | 可写 Bool | 控制终端提示符是否显示目标 |
| `console.log_level` | 可写枚举字符串 | 验证选择约束，供后续日志适配器消费 |
| `app.build` | 只读字符串 | 当前适配器版本 |
| `console.echo` | 命令 | 验证可变数量的类型化参数 |
| `app.exit` | 开发者命令 | 请求终端宿主退出 |

`clear` 和 `history` 属于终端外壳行为，不注册为运行时系统命令。图形控制台可以直接
使用 `ControlService::history` 和自己的输出清理交互。

## 边界

- 不依赖 EUI、Winit、wgpu 或网络。
- 不执行任意操作系统 Shell。
- 领域命令处理器不获得整个 `ControlService` 的可变访问权。
- GUI 和远程适配器应复用同一套 `cell_core::control` API。

## 验证

```bash
cargo test -p console
```
