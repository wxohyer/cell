# 蓝图对象与跨语言 Wasm 契约设计

**评审稿 · 2026-12-12 · 代码基线 `bb6dcf84b`**。本稿给出建议的开发者接口、二进制约定、接入点和验收标准。第 2 节列出已验证事实，其他章节中新增的宏、命令、类型和格式均为提案。现行[函数库契约](blueprint-function-library-contract-v1.md)继续有效。

**阅读顺序**。希望先判断能否落地，可先看第 2 节测试结果和第 8 节交付条件。写库的开发者重点看第 3、4 节。实现导入器、编译器和运行器时对照第 5 至 7 节。

## 1. 开发者要得到什么

建议把**公开接口**和**执行方式**分开。Rust 作者给类型和方法加标记。其他语言作者写等价的接口描述，使用生成的绑定。两条路径都生成同一份可静态读取的目录，Cell 只按目录建节点，按锁定的实现调用。第三方交付一个带目录的 `.wasm` 就能预览 API，正式发布沿用 `.cellfn` 包和项目资源体系。

以 FourStroke 为例。作者公开发动机对象 `Engine`、值类型 `EngineState`、方法 `advance`、只读属性和事件。蓝图用户导入后应该能这样连线。

```text
开始 → 创建发动机(initial = {angle: 710, cycles: 0}) → 保存到本实例变量 motor
     → 订阅 motor.完成工作循环 → 等待按钮

按钮点击 → motor.推进(delta = 20°) ─┬─ 成功 → 拆分 snapshot → 设置曲轴姿态 10°
                                  └─ 业务失败 → 显示错误

motor.完成工作循环(snapshot) → 更新循环计数 1 → 播放一次声音
结束 → 取消订阅并释放 motor（Owner 结束也自动回收）
```

示例中“推进”显式选择 `CaptureBusiness`，默认使用错误传播模式。从 `motor` 引脚拉线时，只列出该类型可用的属性、方法和事件。双击值引脚可展开已公开字段。将“推进”改名为“前进”不会断线。换实现需要明确选择和校验，运行中已建立的实例不被替换。UI、声音、场景交互仍在蓝图中组合，发动机代码无需知道 Widget、实体或项目路径。

这里的“自动识别”有明确前提。普通 Core Wasm 可以列出低层导入导出，`(i32, i32) -> i32` 本身无法确定哪一个数是对象、字符串地址或业务参数，也没有说明对象由谁释放。Cell 只识别作者主动公开的结构与行为。无描述的模块给出缺失项和适配指引，不猜测类布局，不靠调试符号，不在导入时执行 `describe()`。Wasm 自定义段可承载独立于函数导出的元数据，浏览器也提供读取接口。见 [MDN 自定义段说明](https://developer.mozilla.org/en-US/docs/WebAssembly/Reference/JavaScript_interface/Module/customSections_static)。

## 2. 现有代码能复用到哪里

| 环节 | 当前事实 | 对设计的影响 |
| --- | --- | --- |
| 作者类型与函数 | [LibrarySpec、CallableSpec](../../blueprint_definition/src/function_library.rs) 已有 types、端口、参数、错误、效果和宿主上下文。[LibraryImport](../../blueprint_definition/src/library_call.rs) 已保留精确实现和资源来源 | 复用现有名义类型、稳定 ID 和调用引用，补对象成员关系 |
| Rust SDK | [blueprint_node 宏](../../blueprint_function_macros/src/node_v2.rs) 处理安全、同步、非泛型的自由函数，拒绝 self。[FrameCodec](../../blueprint_function/src/node_v2.rs) 支持复合值，节点描述只标到 Compound | 需要为结构字段、接收者、事件生成静态描述。async_task 说明调度方式，当前宏不接受 Rust async fn |
| Wasm | [静态校验与执行器](../../blueprint_function_wasm/src/unified_v2.rs) 能封装 cell.node.v2、验证 Core 模块，并在 Native 用 Wasmtime 调用。不同调用创建新 Store 和实例 | 可沿用二进制帧。不能把上一次调用的内存地址当成下一次的对象 |
| 编译与执行 | [编译器](../../editor/blueprint_compiler/src/function_library.rs) 的 host_context 分支虽在提示中提到 v2，条件仍只接受 Builtin。[CompiledLibraryCall](../../blueprint/src/library.rs) 已有 typed、bound 和 public property 路径 | 扩充同一编译入口，区分宿主绑定与插件对象 |
| 正式导入与执行 | [实现引用校验](../../blueprint_definition/src/function_library/validation.rs)、[函数包文档](../../editor/blueprint/src/function_package_document.rs)、[Player Task 分发](../../player/src/application_runtime_host/function_tasks.rs) 存在 ABI 1 限制。[v2 Host](../../player/src/functions/unified_v2.rs) 有按摘要和节点查找的目录，wasm32 上的 invoke_host_free 返回错误 | 单独执行器通过与产品闭环分开验收。显式加入新的合法组合，保留旧校验 |
| 回调 | [Native 的 on_bound_object_call 桥](../../blueprint_function_wasm/src/unified_v2.rs) 把返回值转成成功或失败状态，未把返回元组写回 guest | 现阶段不能据此宣称支持双向带返回值的 RPC |

**已做的交叉验证**。用现有 Rust SDK 和独立的 C 实现分别编译 Core Wasm。试验程序从 Rust 的 `advance_contract()` 取得同一份节点清单，分别封入两个模块，重新读取后按 `advance` 找入口。Native 用 Cell 的 `UnifiedV2Executor`，Chrome 用单独编写的 Worker。每种语言在两个宿主上都通过以下向量。

| 输入角度、累计工作循环、增量 | 结果 |
| --- | --- |
| 710、0、20 | 10、1 |
| 0、1、0 | 0、1 |
| 15.5、9007199254740993、704.5 | 0、9007199254740994，跨过 JavaScript 安全整数范围仍精确 |
| 5、0、−1 | 业务错误 `invalid_step` |

再将 Rust 输出的 `(10, 1)` 交给 C 推进 710°，得到 `(0, 2)`。一次四冲程工作循环为 720°。此处传递的是两份测试程序约定相同布局的值，未跨库传递对象。

**独立交互原型**。另在上述两个成品副本中加入试验段 `cell.demo.object.v0`，内容为人工编写的对象名称、字段 key、类型、单位和方法映射。在 Chrome 中，页面未实例化 guest 即显示 `Engine`、`angle: f64`、`cycles: i64`、`advance(delta: f64) → EngineState`。点击时再执行对应模块。实测切换语言后继续推进、非法增量保留状态、重置均成功。该段只用于演示静态发现，算例直接使用宿主保存的值，没有实现下文的正式语义段和隐藏状态协议。

**证据边界**。这验证了共享 ABI、按清单定位、结构值编码和错误回传。C 只实现此固定帧，结构描述由测试者提供，未从 C 反射。现有清单只看到 `state: Compound`、`delta: Float` 和 `result: Compound`。下面的字段自动展开、对象引用、事件、授权、Editor 导入和正式 Web Player 执行均待实现。不能由本次试验推断性能提升。

## 3. 契约由谁写，谁负责校验

```text
Rust 带标记的类型和 impl ──┐
其他语言的接口文件 + 绑定 ─┴→ 规范化接口模型 ─┬→ 内置注册表 + 类型安全的调用适配器
                                             ├→ Wasm 语义段 + 入口清单 + 分派代码
                                             └→ 文档、SDK、跨语言测试向量

导入 → 只读检查 → 项目库资源 → 节点目录 → 绑定、编译 → 冻结调用计划
运行 → 解析真实目标及权限 → 参数检查 → 调用 → 校验整个回执 → 更新实例、派发事件
```

### 3.1 作者视角的最小示例

以下是拟议的接口文件简写，供非 Rust 作者直接编写。Rust 作者可以从标记生成它用于审查，无需手工维护两份。打包器补齐稳定 ID、展开类型、调用顺序和默认项后才得到分发描述。示例 namespace 仅用于演示，新库初始化一次并纳入版本控制。

```json
{
  "schema": "cell.blueprint.api.v1",
  "library": {
    "id": "org.example.fourstroke",
    "namespace": "9bfd35be-f288-4be4-8ab9-b4a61a80fc37",
    "version": "1.0.0",
    "name": "四冲程教学"
  },
  "types": [
    {
      "key": "engine_state", "kind": "record",
      "fields": [
        {"key": "angle", "type": "number", "min": 0, "exclusive_max": 720, "unit": "deg"},
        {"key": "cycles", "type": "integer", "min": "0"}
      ]
    }
  ],
  "objects": [
    {
      "key": "engine", "name": "发动机", "lifetime": "owner",
      "state": {"model": "snapshot", "type": "engine_state"},
      "constructor": {
        "id": "engine_create", "name": "创建发动机", "mode": "async_task",
        "inputs": [{"key": "initial", "type": "engine_state"}],
        "outputs": [{"key": "target", "type": "object_ref:engine"}]
      },
      "properties": [
        {"key": "angle", "name": "曲轴角度", "read_field": "angle"},
        {"key": "cycles", "name": "工作循环数", "read_field": "cycles"}
      ],
      "methods": [
        {
          "id": "engine_advance", "name": "推进", "receiver": "write",
          "mode": "async_task",
          "inputs": [{"key": "delta", "type": "number", "min": 0, "max": 720, "unit": "deg"}],
          "outputs": [{"key": "snapshot", "type": "engine_state"}],
          "errors": ["cycle_overflow"], "emits": ["cycle_completed"]
        }
      ],
      "events": [{"key": "cycle_completed", "name": "完成工作循环", "payload": "engine_state"}]
    }
  ],
  "capabilities": []
}
```

接口文件中，省略的成员版本首次取库版本，首次发布时在源清单中固化，之后升级库不隐式改变成员版本。字段名缺省使用稳定 key，方法分类缺省使用对象名。未声明 setter 的属性只读。无参数、无错误、无事件、无宿主能力分别展开为空列表。`read_field` 从关联状态字段取得类型与约束。`receiver` 由所属对象补充名义类型，用户不能通过业务输入覆盖。外部方法首版强制 Task，缺少模式或对象生命周期即拒绝。示例将增量范围提前到边界检查，超范围时不会执行插件。与上节低层试验的 `invalid_step` 区分开来。

### 3.2 规范化模型与身份

| 记录 | 必需语义和约束 |
| --- | --- |
| 库与值类型 | 沿用 LibrarySpec、TypeDeclaration、FieldId、VariantId 与数值约束。记录有稳定字段名和类型，枚举有稳定选项，列表必须有上限。首版拒绝递归、裸指针、Any 和无界容器 |
| 对象 | ObjectSpec 固定对象 ID、状态模型、生命周期、唯一构造器或宿主来源、属性、方法与事件。只暴露声明过的成员。状态字段可不公开为属性 |
| 方法 | 复用 CallableSpec 承载业务端口、参数、错误、效果和执行类别。扩展表按 callable ID 记录构造或接收者、可发事件和结果映射。独立函数无接收者。执行副作用与等待方式分别描述 |
| 属性 | 只读字段投影或显式 getter，可选 setter 必须是受控写方法。读写类型完全一致。范围、步进、单位、分组供 Inspector 使用，运行边界单独验证范围 |
| 事件 | EventSpec 固定所属对象、事件 ID、载荷类型和允许发布的方法。首版使用运行期局部订阅，不接受通配符或字符串广播 |
| 实现 | 精确冻结库、契约、实现和来源。Wasm 追加 ABI、profile、入口索引与传输布局。描述可供浏览，调用还须由当前 Run 授权 |

- 库 ID 沿用小写点分名称，namespace 使用非空 CellId。函数、端口和成员 key 符合 `[a-z][a-z0-9_-]{0,63}`。沿用已有函数和端口派生算法。新增对象、属性和事件分别以独立域前缀、对象 key、成员 key 经 `NamespacedIdGenerator` 派生，禁止复用已退役的身份。标签、图标、源码路径、Rust 符号、显示顺序不参与派生。
- `integer` 固定有符号 i64，`number` 固定有限 f64。首版同时开放 bool、UTF-8 字符串、具名记录、无载荷枚举与有界列表。i64 的 JSON 常量采用规范十进制字符串或现有无损整数编解码，禁止经 JS Number 中转。浮点负零按现有数值规范归一。枚举只接受显式选项映射。Bytes、Color、Vector 先按各自已有约束独立验收后开放，不能把字节租约塞入对象状态。
- 类型相同须同时满足实际导入来源、类型 ID 和契约。即使两个库都有 `EngineState` 且布局一致，蓝图仍需显式拆分再构造或通过已声明的共享类型转换。两个第三方库不得仅靠同名互认对象。跨项目公开引用继续验证完整 SemanticRef。
- `contract_digest` 覆盖方法签名、效果、错误、接收者、可达类型与事件的语义闭包。单独的 `layout_digest` 固定各入口的字段顺序和隐藏参数。展示文案不改变语义摘要，仍影响实际包字节。新增摘要采用各自版本的域前缀、零字节和规范化描述的 SHA-256；旧摘要规则不变。升级时按稳定 ID 比较，任何参数类型、约束、权限、事件或执行模式变化都列为需确认的差异。

## 4. Rust 开发者如何实现

### 4.1 已有自由函数入口

当前可以使用 `#[blueprint_node]` 生成 `advance_contract` 与 `advance_invoke_frame`，再用 `export_node_v2_guest!((advance_contract, advance_invoke_frame))` 暴露统一入口。自定义值手写 `FrameCodec`。还需要构建工具写入清单，宏本身不会把一个任意 crate 变成完整的项目函数包。

### 4.2 提议增加的对象声明

下面是拟议的 Rust SDK 用法，展示开发者要写的代码。现有 [BlueprintData 和 blueprint_library!](../../blueprint_function_macros/src/lib.rs) 已经可以描述具名值和显式函数表，见[可编译的 typed 示例](../../blueprint_function/tests/typed_macro.rs)。提议扩展它们以生成 v2 编解码、对象表与分派，新增 `#[blueprint_object]` 和事件收集器。范围、字段名和方法 ID 与上文对应。

```rust
#[derive(Clone, Copy, BlueprintData)]
#[blueprint(record, key = "engine_state")]
pub struct EngineState {
    #[blueprint(key = "angle", min = 0.0, exclusive_max = 720.0, unit = "deg")]
    pub angle: f64,
    #[blueprint(key = "cycles", min = 0)]
    pub cycles: i64,
}

pub struct Engine(EngineState);

#[blueprint_object(
    key = "engine", name = "发动机", lifetime = "owner", snapshot = EngineState,
    property(key = "angle", name = "曲轴角度", read_field = "angle"),
    property(key = "cycles", name = "工作循环数", read_field = "cycles"),
    event(key = "cycle_completed", name = "完成工作循环", payload = EngineState)
)]
impl Engine {
    #[constructor(id = "engine_create", name = "创建发动机", mode = "async_task")]
    pub fn create(#[pin(key = "initial")] initial: EngineState) -> Self {
        Self(initial)
    }

    #[method(id = "engine_advance", name = "推进", mode = "async_task",
             output = "snapshot", errors = ["cycle_overflow"], emits = ["cycle_completed"])]
    pub fn advance(
        &mut self,
        #[pin(key = "delta", min = 0.0, max = 720.0, unit = "deg")] delta: f64,
        events: &mut EngineEvents,
    ) -> Result<EngineState, NodeBusinessError> {
        // SDK 已校验状态和增量。一次最多完成一个工作循环。
        let remaining = 720.0 - self.0.angle;
        if delta >= remaining {
            self.0.cycles = self.0.cycles.checked_add(1)
                .ok_or_else(|| NodeBusinessError::new("cycle_overflow", "cycles"))?;
            self.0.angle = delta - remaining;
            events.cycle_completed(self.0);
        } else {
            self.0.angle = (self.0.angle + delta).min(720.0_f64.next_down());
        }
        Ok(self.0)
    }
}

blueprint_library! {
    id: "org.example.fourstroke",
    namespace: "9bfd35be-f288-4be4-8ab9-b4a61a80fc37",
    version: "1.0.0", name: "四冲程教学",
    profile: "cell.node.v2", guest: true,
    types: [EngineState], objects: [Engine], functions: []
}
```

此处 `guest: true` 用于插件构建，内置版本共用声明并由构建配置省略 guest 导出。`exclusive_max` 与 `unit` 是对[现有字段标记](../../blueprint_function_macros/src/data.rs)的新增支持。将 f64 的开上界 720° 转为闭上界 `720.0_f64.next_down()`，单位作为显示信息进入扩展表。数值约束参与语义校验，单位不触发隐式换算。

**生成规则**。首版简化为快照对象只有一个状态字段，显式实现或派生 `from_snapshot(S) -> Self` 与 `snapshot(&self) -> S`。这里可由宏生成同模块内的元组构造和字段访问。需要自定义不变量时实现带校验的转换 trait。对象内部可以有私有状态，所有跨调用保留的状态都要进入已声明、有界的快照。公开给蓝图的字段由单独声明决定。首版无原生指针、外部资源或隐式单例。

1. `#[derive(BlueprintData)]` 生成静态类型记录、字段 key、范围校验和 `FrameCodec`。字段类型必须实现 SDK 的类型描述与编码 trait。别名交给 Rust 类型系统解析，拒绝无描述的类型。普通记录可复用生成的构造和拆分节点。
2. `#[blueprint_object]` 一次读取被标记的 inherent impl，消费方法和参数标记。仅导出显式声明成员，`pub` 本身不代表授权。构造器无接收者，`&self` 为查询，`&mut self` 为写。业务参数采用拥有所有权的值，允许返回值、空结果或 `Result<T, NodeBusinessError>`。生成的事件收集器是调用局部参数，不变成引脚，超出额度使整个调用失败。
3. 首版拒绝不匹配的 receiver、重名 key、泛型方法、裸指针、外借返回值、`unsafe`、不受控 Future 和无法编码的类型。允许用显式包装函数为第三方 Rust 类型提供稳定接口。过程宏只能处理收到的 token，因此用库级清单收拢各模块的描述和分派，不依赖宏执行次序或遍历所有 Rust 类型。见 [Rust 过程宏参考](https://doc.rust-lang.org/reference/procedural-macros.html)。
4. 组合根只注册一次库。可信内置编译到产品内，调用类型化适配器，遵守相同签名、校验、预算和事件规则。用户自行编译的 Rust 走外部 Wasm 路径。发布机器无需安装第三方 Rust crate 或加载其原生动态库。
5. 对 Rust Wasm，宏生成确定顺序的分派表和可由打包器提取的静态记录。优先复用 SDK 的静态记录机制，按目标编译产物校验记录覆盖率，记录被优化丢失时构建失败。打包器在优化结束后封入最终段并重新解析。运行导入器只读成品，不运行第三方构建脚本。用同一接口的 Rust 生成结果与手写 IDL 做规范化比对。

### 4.3 其他语言

第一份外部 SDK 建议做 C。开发者拿到 `engine.api.json` 后，由绑定生成器输出 `engine.h`、`engine_bindings.c`、错误枚举、事件写入器和测试向量。手写部分只实现构造与业务方法。下列声明描述生成头文件的形状，指针只在模块内部使用。

```c
typedef struct { double angle; int64_t cycles; } EngineState;
CellStatus engine_create(EngineState initial, EngineState *state);
CellStatus engine_advance(EngineState *state, double delta,
                          EngineEvents *events, EngineState *snapshot);
```

生成器负责按 key 解码、临时内存、边界校验、错误和事件封装。C 编译器自己的结构体对齐不影响帧。Rust 的 `&mut self` 与 C 的 `EngineState *state` 都操作本次私有副本。任何能输出符合下节约束的 Core Wasm 的语言均可自行实现该协议，也可链接生成的 C 包装层。引入 WASI、JS 胶水、GC、线程或特殊初始化的工具链需先适配，不能承诺任意编译产物直接可用。

建议为作者提供以下命令。这些是拟议命令及其责任，现有 CLI 不保证支持。

```text
cellfn bind engine.api.json --lang c       生成头文件、分派和帧适配代码
cellfn seal engine.wasm --api engine.api.json    封入静态描述并重新校验
cellfn inspect engine.sealed.wasm          零执行列出对象、成员、权限和平台限制
cellfn check engine.sealed.wasm --vectors vectors.json    在隔离宿主跑一致性测试
cellfn pack engine.sealed.wasm --license license.txt      生成不可变 .cellfn
```

## 5. 分发格式和调用约定

### 5.1 一处声明，两个可核对的段

在 `cell.node.v2` 上增加**配套语义段**，避免修改已经存在的帧编码。首版对象包只放一个 Core 模块。构建端从同一个模型生成下列投影，任何副本不一致都拒绝，加载器不能自行选择相信哪一份。

| 载体 | 内容 | 用途 |
| --- | --- | --- |
| `cell.blueprint.api.v1` 自定义段，恰好一份 | UTF-8 规范 JSON，包含库和值类型、业务函数、objects、事件、约束、entry_plan 和摘要 | 离线识别结构、生成节点、校验调用 |
| `cell.node.v2` 自定义段，恰好一份 | 现有 NodeModuleManifestV2，含物理端口、执行模式、能力和错误码 | 低层分派和兼容性检查 |
| `.cellfn` 新版包 | `manifest.json`、`nodes.json`、`code/*.wasm`、许可及 `index.json` | 语义段规范字节与 nodes.json 一致，索引校验原始字节和文件覆盖 |
| 项目与发布引用 | 精确库来源、契约及实现引用、授权和依赖 | 项目保存可重开，离线发布不重新找最新版 |

新包建议 `schema_version = 2`，模块 `abi_version = 2`、`profile = cell.node.v2`，以语义段版本区分对象能力。将现有 `LibrarySpec` 作为新描述内的值类型和业务签名子结构，对象 receiver、构造返回引用、隐藏状态与事件只进扩展表。`CallableStateModel::Invocation` 仍描述单次 guest 调用。量化的对象状态和生命周期由 Runtime 管理。新增组合单独校验，不能把新字段直接塞进拒绝未知字段的 v1 解码器，也不能让旧宿主将隐藏状态暴露为普通端口。

静态检查顺序如下。

1. 限制文件、解压量、层数和条目数，验证路径、索引及 SHA-256。包装裸 Wasm 前先给只读预览。导入需有明确的库身份和许可来源，不能伪造许可证。只含 v2 传输段的模块可查看粗粒度签名，缺少语义段时不创建对象节点。
2. 用 `wasmparser` 验证模块、段、导出种类与**完整函数签名**、允许的特性、内存、导入模块名、函数名和签名。首版外部快照对象禁止所有 imports。禁止 start、重复段、重复 JSON key、未知版本和未声明字段。现有 v2 校验器对导入按模块名过滤、对导出检查名称与种类，需补齐以上限制。
3. 校验字段、外键、作用域、类型图、范围、默认值、权限和效果，重新生成物理布局。`entry_plan` 对每个可执行入口给出 `callable_id → node_id → entry_index`、有序输入输出、枚举序号映射与布局摘要。逐项核对名称、类型、顺序、模式、能力和错误。首版 node_id 等于全库唯一 callable_id，entry_index 为清单中从 0 开始的下标。构建时分派代码同源生成，静态校验不能证明业务实现诚实，仍要校验实际回执。
4. 先计算无摘要字段的语义及布局摘要，再封段，计算最终模块摘要，最后以 `cell.function-package.v2` 域和规范索引计算包摘要。模块不写自身摘要，包不写自身包摘要。签名若引入则在外部签署包摘要。完整性校验和执行授权各自独立。

### 5.2 逻辑引脚如何变成帧

快照对象的方法实际包含两步。无 imports 的 guest 仅计算候选结果，其 `CallableSpec` 使用 `Compute + Task + Invocation`、无宿主上下文和空能力列表。`ObjectSpec` 和编译后的调用计划单独记录创建、查询或写入，由 Runtime 检查目标、顺序和权限并提交。构造器的 `target` 是 Runtime 添加的引脚，不写入标量 outputs。对象方法不能作为无接收者自由函数单独注册，写入不能因底层是 Compute 而缓存、重放或在纯函数图中调用。这样保留了[现有校验器](../../blueprint_definition/src/function_library/validation.rs)要求宿主 Query 和 Write 必须声明能力的规则。

错误短码由生成器加库前缀，如 `cycle_overflow` 展开为 `org.example.fourstroke.cycle_overflow`。规范化后的 `CallableErrorSpec`、物理清单及回应使用同一完整码。错误名缺省用短码，描述缺省用错误名，retryable 为 false。显式捕获时沿用[错误引脚](../../blueprint/src/library.rs)，code 取完整码，message 取本地化的冻结描述，field 在本版为空字符串。guest 的 detail 仅作有界诊断文本，不允许它决定引脚或控制流。

| 操作 | 蓝图看到的内容 | 传给 Wasm 的请求 → 成功回应 |
| --- | --- | --- |
| 创建 | `initial → target: Engine` | `[initial] → [new_state]`。宿主校验后签发引用 |
| 只读投影 | `target → angle` | Runtime 读取最近一次已提交快照，无需进入 Wasm |
| 计算型查询 | `target, args → outputs` | `[state, ...args] → [...outputs]`。禁止改状态和发事件 |
| 推进 | `target, delta → snapshot` | `[state, delta] → [new_state, snapshot, events]` |
| 销毁 | `target → 完成` | 首版由 Runtime 撤销引用和清理队列，无 guest 析构入口 |

布局固定为隐藏状态、业务输入、冻结参数。输出固定为需要时的候选状态、业务输出、声明可发事件时的事件列表。首版事件列表用 `Array<Struct{event: Int, payload: T}>` 表达，event 为当前方法事件表中从 0 开始的索引，`entry_plan` 与 `layout_digest` 冻结各索引到稳定事件 ID 和载荷类型的映射。宿主先检查索引，再按该项的类型检查 payload。这是帧内部的异构列表，不向用户开放为混合值数组。事件目标恒为本次真实接收者，来源和序列号由宿主填入。业务端口与生成器内部槽位分开命名，隐藏槽也计入上限。示例同时传状态与输出是为明确所有权，后续可在新布局中声明输出直接投影自新状态。

### 5.3 沿用的 Core Wasm ABI 2

```text
memory                          一份已定义且导出的 wasm32 线性内存
cell_node_v2_abi_version() -> i32                                  返回 2
cell_node_v2_alloc(len: i32) -> i32                                返回正地址
cell_node_v2_invoke(index: i32, req: i32, len: i32, desc: i32) -> i32
```

每次调用使用新实例，允许缓存已编译模块。宿主先验证版本，依次申请请求缓冲区和 8 字节描述符，检查范围及不重叠，写入请求再调用。成功状态 0 时，描述符为两个小端 u32，依次是响应地址、长度。先用检查溢出的加法验证范围、预算和块间关系，内存增长后重新取得视图，复制和验证完整响应，最后释放实例。非零状态、trap 或坏地址均为技术故障。对象不保留 guest 内存，首版无跨调用释放约定。

- 帧头是 `43 45 4c 4c 4e 46 02 00`。`01` 请求和 `02` 成功随后是小端 u32 数量及逐个带标签值。`03` 业务失败随后是 code 与 detail 两段长度前缀 UTF-8，不得同时返回候选状态或事件。
- 标签依次为 `01` 布尔、`02` i64、`03` f64、`04` 字符串、`05` 颜色、`06` 向量、`07` Bytes 句柄、`08` 数组、`09` 结构、`0a` 枚举。多字节数值小端，字符串长度按字节计。数组写数量和值，结构写数量和有序 key/value，枚举写 u32 序号和载荷标志。允许使用的类型以第 3 节子集为准。完整编码以 [FrameWriter 与 FrameReader](../../blueprint_function/src/node_v2.rs) 为准。
- 拒绝重复字段、字段乱序、缺失、尾随数据、非法 UTF-8、非有限数、未知枚举和错误码。Web 端 i64 用 BigInt 与 DataView。收到 `Struct` 后，宿主用冻结类型表复核并恢复名义类型，guest 不提供来源凭据。
- 当前上限包括模块 8 MiB、节点段 512 KiB、内存显式最大 512 页即 32 MiB、256 个入口、每方向 64 个端口。帧默认上限为 16 MiB、深度 32、65,536 个值、单字符串 1 MiB、每集合 4,096 项。拟议语义段再限 512 KiB。实际可用量取各层预算的最小值，不能用帧额度绕开 [Blueprint 单值和执行预算](../../blueprint/README.md)。

### 5.4 与 WIT 和 Component Model 的关系

[WIT](https://component-model.bytecodealliance.org/design/wit.html) 可表达 record、variant、result、resource 和方法。建议保留从 WIT 导入接口骨架的路径，例如以下接口能表达推进计算，但仍需 Cell 补充身份、执行效果、端口提示和事件时序。

```wit
package example:fourstroke@1.0.0;

interface simulation {
    record engine-state { angle: f64, cycles: s64 }
    enum advance-error { cycle-overflow }
    advance: func(state: engine-state, delta: f64) -> result<engine-state, advance-error>;
}

world demo {
    export simulation;
}
```

[wit-bindgen](https://github.com/bytecodealliance/wit-bindgen) 可生成组件绑定，[wasm-tools](https://github.com/bytecodealliance/wasm-tools) 可提取组件接口。可以在构建端把允许的 WIT 子集转换为上述模型，重新生成 Cell 适配层并编译源代码。只有已编译的组件时需要另一种执行后端，直接添加自定义段无法转换 ABI。resource 还需定义 own、borrow 和 drop 与运行期所有权的映射。

当前 [workspace](../../Cargo.toml) 锁定 Wasmtime 49.0.2，未启用 [component-model 特性](https://docs.rs/wasmtime/49.0.2/wasmtime/component/index.html)，现行 v2 校验器只接收 Core。建议先打通现有 Core 路线。若后续有大量只有组件产物的供应商，再分别评估 Native 组件执行和 Web 的 [jco](https://github.com/bytecodealliance/jco) 转译、授权及封包成本，继续复用同一蓝图语义模型。

## 6. 对象、调用与双向通信

### 6.1 先分清四类目标

| 目标 | 蓝图引用 | 权威和生命周期 |
| --- | --- | --- |
| 值，如 EngineState | 现有 `PinType::LibraryType` | 按值传递，支持拆分、构造与受约束的作者默认值 |
| 插件实例，如 Engine | 新增 `LibraryObject { import, object_id }` 类型，`target` 为专用引脚 | Runtime 按 Run、Owner 和实例表签发。首版同一 Owner 内可共享，显式释放或 Owner 结束失效 |
| 宿主已有对象，如 Widget、Animator | `BindingId` 加精确对象种类 | 由宿主解析绑定和当前代次。禁止按名称、当前选中项或第一个对象回退 |
| 另一份蓝图的公开端点 | 已声明的 `ImportId`、目标和公开签名 | 走原有公开接口、来源校验、授权和回执。插件不能直接枚举其他实例 |

作者类型在 [PinType](../../blueprint_definition/src/types.rs) 添加专用变体。编译到 [ValueType](../../blueprint/src/value.rs) 时携带实际库来源和对象类型。运行值通过 [RuntimeHandle](../../blueprint/src/program.rs) 的独立变体或等强度的封闭引用承载。禁止通过 Object 字符串、通用 Handle、Any、数字转换、常量或反序列化构造。首版引用只允许留在本 Owner 的运行变量和调用帧，变量声明可保存，初态为空，未赋值必须先检查。别名指向同一实例，释放后所有旧别名都失效。

建议 Runtime 私有表使用下列结构。表项绑定真实调用范围，蓝图和 Wasm 不得自行声明这些凭据。

```text
ObjectRef       = { run, owner_with_generation, slot, generation, object_type }
ObjectEntry     = { exact_source, implementation, state, state_epoch,
                    pending_calls, subscriptions, next_sequence, grant }
CallTicket      = { run, owner, slot, generation, state_epoch,
                    invocation, attempt, exact_callable, grant_epoch }
Subscription    = { source_ref, event_id, target_instance, handler_id, generation }
```

对象 ID 表示类型，slot 表示本次运行的实例。不同创建调用即使参数相同也产生不同实例。表项销毁先撤权并递增 generation，再取消未完成调用、移除订阅和归还预算。计数器不能绕回并复用旧身份。调试暂停期间不向 VM 交付新事件，队列仍受上限约束。停止、重开、卸载或重新加载都不能复活旧引用。若作品需要恢复状态，显式导出符合约束的值，再通过构造器恢复。

**选快照的代价**是每次复制、编码和验证状态，适合小型仿真、规则引擎和业务对象。先测 1 KiB、16 KiB、64 KiB 的响应，再决定是否需要专门的常驻模型。高频场景优先提供批量推进或一次返回全部展示值。拥有大型缓存或内部引擎的插件可后续单独引入常驻 Worker 或隔离进程，在内部维护独立对象表和显式释放协议。崩溃后旧引用失效，不把未确认的写入重放到新实例上。

### 6.2 蓝图到对象的调用

| 声明 | 节点行为 | 调度与缓存 |
| --- | --- | --- |
| 可信纯计算 | 只有数据引脚 | 只有通过既有纯度、确定性和预算检查才可缓存 |
| 只读属性投影 | target 进，属性值出 | 直接读已提交快照。首版不缓存，禁止从待提交状态读取 |
| 外部查询或计算 | 执行输入，完成或业务失败，结果 | Task 挂起和恢复，禁止在浏览器主线程同步等待 |
| 创建、写入、释放 | 显式执行引脚，成功结果仅在成功分支有效 | 有序执行，每次到达只提交一次，禁止数据依赖触发写入 |
| 事件 | 订阅节点与带类型的事件入口 | 经队列在后续调度点交付，不在 guest 调用栈内执行蓝图 |

编译时用 `ExactCallableRef` 解析真实实现，检查接收者类型、Owner 作用域、能力、引脚和参数。冻结业务签名、布局和来源，准备时再次验证。每次执行先作废上一次结果。成功输出必须由本次成功分支支配，失败输出只在对应失败分支可读。需扩展[编译器中的调用前读取检查](../../editor/blueprint_compiler/src/program_compiler.rs)及运行时准备验证，覆盖新增的构造、方法调用、事件载荷和循环重入。

**一次推进的提交顺序**

1. Runtime 查对象表，核对实际 Run、Owner、来源、代次、授权与参数。串行队列只允许一个在途方法，轮到该任务时再读取最新状态和 epoch。两个同时到达的 `+20°` 必须先后得到 10° 与 30°。
2. 冻结输入，预留任务、拷贝和回执额度，生成一次性 ticket，挂起蓝图。Native 使用有预算和截止时间的隔离执行路径，Web 使用可终止的 Worker。禁止占用 UI 线程等待 guest。
3. 返回时先匹配原 ticket，再检查授权、代次和 epoch。完整验证状态、业务输出、事件、接收者和所有预算。超时、取消、重复、迟到或来自旧实例的响应都不得覆盖当前状态。匹配失败仍要回收该任务资源。
4. Runtime 在一个不可交错的提交点更新状态、增加 epoch、记录已完成 ticket，并把成功续体及事件批次放入预留的队列。任一检查失败则不发布任何部分结果。提交前取消可以丢弃候选，提交后取消不会撤销已经发生的状态变化。
5. 成功续体先取得本次输出，之后按事件序列排队。某个事件处理器失败不回滚方法。已声明的业务错误只走失败分支，候选状态和事件丢弃。类型违规、超预算、trap、失效引用和权限拒绝走技术诊断，不能伪装成业务成功，不能盲重试。

### 6.3 对象到蓝图，再到系统

以 `cycle_completed` 为例。方法内部调用生成的 `events.cycle_completed(snapshot)`，只向本次回执追加候选事件。Runtime 在提交时拍下有效订阅，按对象内序号、回执中的顺序、订阅建立顺序投递。交付前复验目标和订阅代次，已取消的订阅跳过，新订阅不补收历史事件。处理器读取事件随附的快照，即使届时发动机已经推进到 30°，第一次事件仍显示 10°。不同对象不承诺全局顺序。同一运行内每个有效订阅对同一事件至多交付一次，停止后不做持久重投。

建议初始上限为每个 Owner 128 个对象、每对象 32 个待处理调用、每次 32 个事件、每对象 64 个订阅、每个 Owner 1,024 个待交付通知和 8 MiB 聚合队列字节。单快照先限 64 KiB。扇出按真实交付数和载荷计费，超过限制在提交前返回背压诊断。回调链共享单次运行预算，并有每帧交付限额和级联深度限制，不能通过发事件绕过循环限制。这些是评审起点，需按实际负载压测。

**首版通信路径**为 `插件 A → 类型化事件 → 蓝图处理器 → 插件 B 或已有宿主节点`。通过蓝图把角度交给 Animator，或把循环事件交给声音播放节点。若还要让插件主动查询宿主、请求服务或等待另一份蓝图的回复，增加单独版本的 Host Task 协议。

```text
插件 step(input) → NeedHost(operation_id, args, continuation)
Runtime 校验冻结的导入、目标、权限、签名和剩余预算 → 宿主处理
Runtime 按 request_id 收到 Reply(value | error) → step(continuation, reply)
插件完成 → 校验并提交最终回执
```

`request_id`、授权与目标由宿主签发并绑定原 ticket，guest 只能选择预声明的操作。continuation 必须有长度和轮次限制。首批只开放只读请求，拒绝对同一串行队列的递归等待和循环等待。带外部副作用的写请求另设幂等键、结果查询和未知结果处理，外部效果不能由快照回滚。外部自主定时通知需要独立事件源及取消协议。一次性 guest 在返回后无法自行继续发事件，首版可由蓝图计时器触发下一次调用。

## 7. 接入 Cell 的具体改动

### 7.1 各模块的责任

| 位置 | 建议改动 |
| --- | --- |
| [blueprint_definition](../../blueprint_definition/src/function_library.rs) | 定义对象、成员和接收者身份，复用值类型及现有校验。为扩展描述添加严格解码、稳定派生和新摘要，保留 v1 精确引用校验 |
| [blueprint_function](../../blueprint_function/src/node_v2.rs) 与 [宏](../../blueprint_function_macros/src/node_v2.rs) | 收拢签名和分派、记录 codec、快照转换及事件收集。生成 Rust 与 C 共用的布局测试向量 |
| [blueprint_function_wasm](../../blueprint_function_wasm/src/package.rs) | 增加新版包分支、检查静态段与导入导出签名、按 ABI 选择执行器。共用受限 Wasm 特征集、路径、解压与预算验证 |
| [Editor 导入](../../editor/blueprint/src/function_package_import.rs) 与 [函数包资源](../../editor/blueprint/src/function_package_document.rs) | 复用 `.cellfunclib`，预览签名及风险，校验真实归档和领域描述。按库、对象、成员建立可重建的节点搜索目录 |
| [编译器](../../editor/blueprint_compiler/src/function_library.rs)、[Blueprint](../../blueprint/src/library.rs)、[发布编解码](../../blueprint_codec/src/special.rs) | 用显式枚举区分无接收者、现有绑定、公开端点和插件实例，禁止不合法的目标组合。冻结扩展调用和类型来源，解码后重建并验证相同约束 |
| [Runtime 对象上下文](../../runtime/src/library_object_context.rs) 和[公开接口](../../runtime/src/public.rs) | 持有对象表、租约、任务、状态和订阅，不从 Widget 读取执行状态。实际宿主能力继续交给原适配器 |
| [Player](../../player/src/functions/unified_v2.rs)、[授权](../../player/src/functions/grant.rs)、[Web Worker](../../blueprint_function_wasm/web/worker.js) | 将 v2 模块目录装入真实 Run，调用前和交付前检查授权。增加 Worker 的 ABI 2 分支、终止及回执校验，不在主线程回退 |
| [预览](../../app/cell_editor/src/frozen_function_input.rs)、[发布](../../editor/host/src/publication_service.rs)、[独立运行器](../../app/cell/src/package.rs) | 从同一份精确来源建立可执行目录。目标支持矩阵由 ABI、能力和实际后端共同决定，拒绝只靠 profile 名称放行 |

现有[发布判断](../../editor/host/src/publication_service.rs)和 [Player 的平台判断](../../player/src/application_runtime_host/function_tasks.rs)已列出 v2，现有 Worker 的通用调用仍查 `cell_abi_version() == 1`。必须同时验收预览与独立发布作品，不能删除 ABI 1 条件后将新模块送进旧解码器。

### 7.2 从导入到保存、重开和发布

1. **先验证工程入口**。[GUI](../../app/cell_editor/src/project_controller/function_packages.rs) 和[无窗口入口](../../editor/host/src/automation/engine/function_package_engine.rs) 使用的准备路径调用 `begin_import`。当前 [SelectedDocumentPort](../../editor/host/src/document_port.rs) 未见对应覆盖，应对照[默认实现](../../project/src/session_port.rs)在正式 v3 工程复现。此为静态风险，尚未断言 GUI 一定失败。
2. **一次导入**。将静态校验后的库资源与原始包字节交给现有领域 Adapter。v3 优先走 [ImportDocumentResources](../../project/src/command.rs) 和[通用资源命令入口](../../editor/host/src/session_api.rs)，验证通用 blob 限额、资源身份与来源。按[资源导入语义](../../project/src/document_session_resource_import.rs)，新资源登记到作者与已保存根，不顺带保存其他文档。GUI、CLI、Agent 共享结果及错误。失败不遗留半个库，未知结果查询原 ticket。
3. **一次编辑**。导入后在内存目录显示 API，搜索和查看不写作品。拖入方法、选择目标、连线、调整参数先更新 Draft。确认后经 `ProjectCommand::ApplySemanticAction` 一次事务写入必要的库引用、节点与连线。取消或冲突不改作品。撤销创建节点不删除已经单独导入的包。用真实变更刷新索引，禁止为某个引擎或插件增加存储特判。
4. **保存和重新打开**。Accepted 后立即回显，RecoverySynced 与 Saved 分开显示，持久化失败保留已接受作品。重开按真实来源、契约摘要和实现重验。缺库时保留节点、稳定引脚和原连线，标明缺失来源并阻止依赖它的运行。编辑器可以展示冻结签名，绝不能仅凭缓存运行代码。
5. **发布和授权**。发布只读取 Saved 根和依赖闭包。预览按当前作者快照单独冻结。项目允许导入、用户允许执行、当前 Owner 有权访问目标三项单独判定。权限取平台、用户授予、模块声明、节点声明和目标权限的交集。对象所有权另行校验。任何一项缺失默认拒绝。包变化需要重新绑定和确认新增权限。Native 外部包复用隔离进程、fuel、内存限制和超时，Web 限制 Worker 消息和生命周期，超时终止并废弃旧票据。两端保证同一业务规则，不能把 Worker 墙钟超时等同于 Wasmtime fuel。

以上路径遵守[输入与命令](editor-interaction-command-contract.md)、[项目内存与持久化](project-memory-persistence-contract.md)、[存储类型解耦](storage-type-independence-contract.md)和[格式登记](format-baseline.md)。新增跨 crate 依赖要同步检查架构边界。Storage 不理解函数包，Project 不连接具体插件，Blueprint 不依赖编辑器或平台，平台差异留在 Host 与 Adapter。

### 7.3 兼容、升级与回退

- ABI 1 的既有库、调用、项目和已发布作品保留原路径。新版采用新包信封和独立识别分支，首版禁止一个包混装两套 ABI。仍可在同一项目分别导入两个不同版本的包。旧宿主遇到新包时在写入前明确报不支持。
- 新的对象类型和节点引用涉及作者领域格式，冻结调用涉及发布格式。分别在格式登记中评审和版本化，无需因此升级工程容器。未使用新能力的项目不自动改写。旧自由函数可继续运行，转换为方法必须显式指定目标来源，无法从名称推断。
- 升级流程为导入新版本、展示稳定 ID 差异、给出映射、试编译、确认重绑。类型变化、成员删除或新权限默认阻断自动迁移。保留原包和引用，先以单文档事务支持安全回退。涉及多文档时要有统一事务能力才允许批量变更。不同实现即使语义摘要相同也不自动替换。回退已用新格式的作品要恢复兼容快照或显式反向迁移，不能把关闭开关当作格式降级。
- 调试面板显示库和方法、目标类型与实例代次、调用序号、排队时间、执行时间、状态版本、事件和授权结果。默认不显示隐藏状态、凭据或完整私有载荷。建议统一诊断码，如 `api.missing`、`entry.mismatch`、`receiver.stale`、`grant.denied`、`frame.invalid` 和 `event.backpressure`，同时定位到成员 key 与蓝图节点。

## 8. 分阶段交付与验收

优先交付一个能被实际导入、连接、保存、发布、运行的最小示例。**不要把支持更多语言列为首个里程碑**。先使同一组向量在 Rust 内置、Rust Wasm 和 C Wasm 上都能通过，后续语言只增加绑定和一致性测试。

| 阶段 | 交付和可回退边界 | 通过条件 |
| --- | --- | --- |
| P0 · 打通现有路径 | 在默认 v3 工程中用现有 `cell.typed.v1` 完成 `advance(state, delta) → result` 的基准。分别复核 GUI 和无窗口导入，若有阻断先仅修通用导入或装配 | 旧包导入、节点搜索、连线、执行、保存、冷重开、发布和播放均有记录，明确实际阻断位置 |
| P1 · 静态接口 | 固化语义段、布局、规范化算法和错误码。给出机器 Schema、Rust derive 扩展、C 头文件、生成器及只读 inspect。先不写入项目 | 从密封成品离线列出字段、对象、方法、读写权限、事件。Rust/C 的语义及布局摘要相同，模块摘要允许不同 |
| P2 · 跨语言任务 | 新版单模块包，先仅开启无宿主导入的自由函数。补齐 v2 包、引用、编译、双端执行及发布编解码 | 在真实 Editor 和发布 Player 分别执行 Rust/C，Native 与 Web 结果一致。以旧包回归证明 ABI 1 兼容 |
| P3 · 有状态对象 | 先实现创建、类型化目标、读属性、写方法和释放，再接入有界事件订阅、诊断和调试。未完成的部分按声明拒绝导入执行 | 复现第 1 节全流程。两个实例独立、同一实例连续推进、旧引用不可用、取消和异常无部分更新 |
| P4 · 宿主互调 | 有具体用例再开只读请求、异步回复、受权写入，逐类接入 Widget、Animator 与公开接口 | 无授权不能调用，错误绑定不串对象，双端能得到真实查询值，取消、迟到和循环等待有明确结果 |
| 后续可选 | WIT 子集导入、常驻资源对象、更多语言绑定分别评审 | 以明确供应商需求或性能数据决定，避免同时维护多套生命周期 |

### 8.1 自动化和实机验收清单

| 场景 | 预期结果 |
| --- | --- |
| 原始 Wasm、损坏或重复段、错误导出签名、重复 key、篡改节点顺序、超预算 | 读取阶段拒绝或仅显示未适配的导出，没有 guest 执行、半个资源或隐式授权 |
| Rust 与 C 的黄金向量 | 二进制请求及规范输出逐字节相同。覆盖 0、720°、小数、i64 边界、大整数、中文字符串及损坏帧。错误码与声明一致 |
| 两个对象交替调用 | A 从 710° 连续推进两次 20°，结果 10°、30°，只有第一次触发事件。B 仍为初态。工作循环数已达 i64 最大值时，越界推进只返回业务失败 |
| 假引用、来源错配、释放后重用 slot、跨 Owner、重复回执、撤权、超时、队列满 | 拒绝且无部分状态、重复通知或残留调用。暂停再恢复顺序可重现，停止后不再交付 |
| 图校验与调试 | 接错类型、成功前读值、失败分支读旧值均被拒绝。断点能看到本次的输入、结果、事件来源和耗时 |
| 作品等价性 | GUI 与无窗口命令产生等价语义变化。拖动只改 Draft，确认一次历史，取消无历史。撤销、重做、保存、退出再打开后引脚 ID 和引用稳定 |
| 迁移与发布 | 仅改展示文本可保留线。删除成员应定位到具体节点。同版本不同模块不能静默替换，离线发布只包含已保存的精确依赖 |
| 性能 | 同设备、同数据记录冷编译、热调用、排队、帧编码、宿主校验、峰值内存、主线程耗时及 p50/p95。对比内置、现有 typed、v2 单次与批量。单独报告 Native 和 Web，测量前不承诺帧率 |

### 8.2 建议本次评审确定的三项决策

1. 对外承诺可静态发现的显式接口。Rust 先支持代码标记，C 先支持接口文件生成绑定，双方共用相同的一致性测试。
2. 首版采用现有 Core Wasm ABI 2 与独立对象语义段。正式包和作者、发布格式分别评审，旧包继续使用原路径。
3. 首版对象采用 Runtime 持有快照、同一对象串行执行、经蓝图传递事件的模型。把常驻实例、外部写入和直接加载组件留到各自有验证依据后开放。
