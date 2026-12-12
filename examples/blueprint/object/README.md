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

## 直接绑定本机应用事件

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

## 在 Editor 和发布作品中使用

上面的构建命令同时生成 `rust.cellfn` 和 `c.cellfn`。两个实现共用同一个库身份，分别在两个项目里验证。
通过“导入函数包”选择其中一个文件，打开蓝图，在节点库中搜索 `engine`。导入和搜索只读契约，
执行需要本次运行的信任许可。以下节点都使用可编辑的字符串参数“对象槽”，默认值为 `default`。

1. 将入口执行线接到 `engine.create`，输入 `angle = 710`、`cycles = 7`。
2. 将完成引脚连接到 `engine.advance`，输入 `delta = 25`。成功后状态角度为 15，循环数为 8。
   `event_cycle_completed` 输出 1。可以用“大于 0”接分支，再接蓝图的发送事件节点。
3. 接上 `engine.read_angle`，读取的 `result` 为 15。需要第二个独立对象时，为另一组节点指定不同的槽名。
   重复成功构造会替换该槽的状态。业务失败、取消和未被接纳的回执都不更新槽。
4. 保存蓝图并设置入口，选择 Native 或 Web 发布。运行器核对实际包、模块与所用方法，
   只为本次安装和实际引用的入口授予许可。同一 API 的另一个实现也需要独立授权。

状态与业务输出是数据引脚，事件按方法的 `emits` 声明逐项输出本次次数。
同次调用中不同事件的先后顺序不会编码到计数引脚。需要逐次订阅通知时，使用上面的本机事件绑定。
蓝图不会持久化运行中的快照。重新运行需从构造器开始。

[完整图回归](../../../player/src/application_runtime_host/function_tasks/object_tests.rs) 使用初始循环数
9007199254740993，推进 20° 后校验结果 10°、循环数 9007199254740994 和一次事件。
Native 测试 `real_object_graph` 需要按[运行器约定](../../../app/cell/README.md)安装并固定助手摘要。
浏览器测试 `real_object_worker_graph` 需要同源提供两个函数包和 `cell-function-wasm/worker.js`、`host-task.js`。

## 从项目导入到发布验收

先执行上面的构建命令，保留 `CELL_OBJECT_GUESTS`。从仓库根目录运行以下测试。

```sh
cargo test --locked --offline -p blueprint_editor_frontend --lib object_package_palette -- --ignored
cargo test --locked --offline -p cell_editor_host --test object_publication -- --ignored --nocapture
```

[项目测试](../../../editor/host/tests/object_publication.rs) 分别创建 Rust 和 C 示例项目，
使用项目命令导入归档、创建和连接节点、设置参数，再保存、释放会话并重开。
重开后会核对蓝图正文、项目资源引用、函数包身份和摘要，再从已保存版本生成两种目标包。
终端输出的 `Object release directory` 指向本次独立目录。把它赋给 `RELEASE_DIR` 后运行以下测试。

```sh
for guest in rust c; do
  CELL_OBJECT_RELEASE="$RELEASE_DIR/$guest.native.cellapp" \
    cargo test --locked --offline -p cell --lib object_release_tests -- --ignored
done
```

[授权回归](../../../app/cell/src/prepare/object_release_tests.rs) 还会尝试调用图中未使用的
`read_angle`，验证它无法借用另外两个入口的授权。用[独立运行器](../../../app/cell/README.md)
分别打开对应目标的 `.cellapp`，点击开始运行。该图从 710°、7 个循环开始，推进 25° 后应得到
15°、8 个循环，并触发一次 `cycle_completed`。
