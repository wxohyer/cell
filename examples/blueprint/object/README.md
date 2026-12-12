# 蓝图对象与跨语言 Wasm 示例

[engine.rs](engine.rs) 展示 Rust 具名字段、读写方法、事件和业务错误的声明。
[engine.c](engine.c) 是独立的无 WASI 实现，按 [engine.api.json](engine.api.json)
读写固定布局的二进制帧。C 代码只适用于这个示例的字段顺序与函数表。

## 运行

从工作区根目录使用已安装的 Rust 工具链、wasm32-unknown-unknown 和支持 wasm32 的 clang。
传入新的输出目录，封装命令拒绝覆盖已有成品。以下命令使用原生 Wasmtime 执行。

```sh
export CELL_OBJECT_GUESTS="$(mktemp -d)"
python3 examples/blueprint/object/build.py "$CELL_OBJECT_GUESTS"
cargo test --locked --offline -p cell_player --features native-wasm-runtime --test object_wasm -- --ignored
```

[构建工具](build.py) 仅运行受信任示例的本机描述程序，并检查生成结果与 C 接口文件一致。
接收第三方成品时，直接用 `cell-function-pack inspect FILE.wasm` 静态读取两个段。
不要在本机执行第三方描述程序。裸 Core Wasm 无法从指针和整数签名推断对象关系。

## 接入应用

[Player 端测试](../../../player/tests/object_wasm.rs) 包含完整的运行图和订阅示例。

1. 用 `ValidatedNodeV2Module::validate` 验证成品，核对应用信任的模块摘要，再加入
   `PreparedNodeV2Libraries`。通过 `object_api(digest)` 读取公开属性、方法签名与允许的事件。
2. 在可信组合根授予本次本地执行许可。用 `ObjectRoutes` 将同一个行为实例的事件 ID
   对应到方法、成功回复和对象通知。方法参数及回复按字段 key 和类型匹配，安装后使用端口 ID。
3. 在 Owner 就绪后调用 `create_object`，按声明顺序传入初始字段。保留返回的绑定。
   蓝图通过 `EmitEvent` 触发调用。普通 tick 完成事件投递后，在调度间隙调用
   `service_one` 处理队首，下一次 tick 执行回复和通知的处理器。
   调用是同步的，应在合适的运行线程上执行。业务错误通过 `NodeCallOutcome` 返回，
   可用 `failures` 将已声明的错误码送入蓝图事件的 `code` 字符串端口。
4. 通过 `property` 读取最近已提交的快照。提前解绑使用 `release`，Owner 关闭时自动回收。
   每个绑定独立排队，多个对象订阅同一个输入事件时各自收到一份。

示例从 710° 推进两次 20°，依次得到 10° 和 30°。只有第一次发出工作循环完成事件，
处理器把循环数写进蓝图变量。循环计数从 9007199254740993 起算以检查 i64 精度。
另一个行为实例保持初态。非法输入、权限撤销、Owner 关闭均包含在验收中。

当前入口针对本地受信任的组合根和独立密封 Wasm。对象模块尚未接入 Editor 的项目函数包导入、
可视化对象节点、发行安装许可和 Web Worker。两种语言之间共享契约，各自持有隔离的对象状态。
