# blueprint_compiler

平台无关的 Blueprint 纯编译服务。编辑器预览与发布构建复用唯一实现；独立 Cell 运行器消费
编译结果，通常不需要链接此制作侧 crate。

## 职责与输入

- `compile_definition` / `compile_definition_with_types` 接收冻结的 `BlueprintDefinition`、完整
  `DefinitionSourceKey`、抽象绑定类别、已解析公开接口、宿主签名与可信函数库目录，输出
  `blueprint::CompiledProgram`。不接收具体 Owner 对象或 Slot 实例初值。
- `typed_compiler` 负责精确来源限定的类型表、作者值与公开接口 literal 转换。
- `function_library` 重导出 SDK 的只读 `LibraryCatalogEntry`，拥有精确合同/发布来源校验及函数调用编译；
  目录必须由组合根从可信实现构造，作者快照不会授予执行权限。
- `node_lowering` 直接将普通 `NodeData` 转成运行节点；不临时创建 `BlueprintEditor`。
- `trial_definition` 仅构造一次试跑入口的临时依赖闭包，不改写作者文档。
- `Input Event` 编译为同一作者节点的 Pressed 和 Released 两个运行入口，沿用键鼠 Host 事件名；
  两个分支共享绑定输入的稳定 `Name` 标识，如 `key.space` 或 `mouse.primary`。单次触发选择 Pressed。
- 流程节点的连线编译时保留目标执行引脚，因而同一节点的 Enter、Reset、Open、Break 可由不同路径触发。
  Switch 的分支匹配和 Sequence、MultiGate 的输出顺序取自作者签名。带返回值的函数按整条序列和循环完成路径检查 Return。
- 完整编译和两种试跑都检查非纯函数和任务返回值的读取顺序，包括经纯节点间接读取的情况。
  分支绕过调用、Sequence 先读后调用、循环可能零次执行时在完成处读取，都会定位到对应调用。
  已知非空的整数区间会检查首轮循环体。检查按执行连线保守判断，不推断多次条件判断之间的关联。
  延迟回调与并行分支之间的实际先后顺序仍由运行时校验。
- 完整编译和试跑均忽略禁用节点的连线，输入可使用其默认值。同一 Definition 内的普通函数允许通过 `CallFunction` 直接或相互递归，包括纯函数。纯度与同步限制对每个函数仍然生效。
  公开签名和完整编译共用 `SyncCallGraph`，拒绝包含 Command 或 `ForEach` 回调边的环，编译错误定位到受限调用节点。跨资源调用与数值绘图资格沿用各自的限制。

生产依赖只有 `blueprint`、`blueprint_definition` 与 `cell_blueprint_function` 的纯合同能力；
不依赖 Project、存储、EUI、Widget、具体编辑器或应用。作者命令、函数调用节点创建、导入、
重绑定及持久化仍由 `blueprint_editor` 的 Project Adapter 拥有。

## 编译阶段

[编译入口](src/program_compiler.rs) 校验定义、来源和主图，解析一次冻结函数库类型和宿主签名。
各阶段按顺序使用同一份类型上下文和编译产物。

1. [声明解析](src/program_compiler/declarations.rs) 建立类型、变量、绑定与规范化的导入签名。
2. [图转换](src/program_compiler/graphs.rs) 校验节点签名与函数库调用，生成运行节点、默认值、连线及源映射。
3. [入口注册](src/program_compiler/entries.rs) 注册函数、事件处理器和公开接口实现。
4. [程序校验](src/program_compiler/verify.rs) 检查调用限制、输出读取时序和返回路径。

对能定位到作者节点的错误保留图和节点 ID。缺少宿主签名时指向对应调用，缺少返回路径时指向函数入口。

## 运行数据与表现

当前内存运行数据沿用唯一 `CompiledProgram`，包括图、入口、变量/类型、精确函数来源、绑定
类别及运行仍使用的 SourceMap。节点坐标、尺寸、折叠组、注释及连线路径不进入运行图；稳定
Node/Pin/Graph 身份与当前源映射继续保留，不能把运行所用身份当调试数据删除。发行 DTO codec
在发布格式阶段落实，不将进程内 Rust 对象当文件格式。

兼容期间 `blueprint_editor::program_compiler`、`typed_compiler` 和只读库目录 API 仅重导出此处
实现；现有调用方不需要同时迁移。移除兼容出口的门槛见
[阶段计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)。

## 验证

```bash
cargo test --locked -p blueprint_compiler -p blueprint_editor
cargo check --locked -p blueprint_compiler -p blueprint_editor --target wasm32-unknown-unknown
```

纯包回归覆盖无编辑器的编译/实际 VM 执行、作者不变、表现不影响逻辑、错误节点身份与精确来源。
作者命令、函数库绑定及图试跑的既有集成回归留在 `blueprint_editor`，经兼容出口调用同一编译器。
运行器产品窗口、发布文件和性能验收另属后续阶段。
