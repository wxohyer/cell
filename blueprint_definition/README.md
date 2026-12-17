# blueprint_definition

纯 Blueprint 作者定义、稳定身份、结构与接口合同。正式依赖仅 `cell_id` 和 `serde`，
不依赖 Editor、Runtime、Project、UI、math 或宿主实现。

- `BlueprintDefinition` 保存完整 Graph、Node、Pin、变量、事件、绑定、接口、导入与受控类型声明。
- `GraphTarget::Definition` 使用完整 Definition/Graph 身份；规范路径为
  `behavior/{definition}/graphs/{graph}`，节点与 Pin 路径继续携带各自稳定身份。
- `main_event_graph` 是唯一事件画布；有 Handler、宿主来源或保留入口时必须存在。
  `None` 表示当前没有事件绑定或保留入口。Function、Task、Command 保持独立图和词法局部作用域。
- `BehaviorAttachment` 保存稳定 SlotId、互斥 `BehaviorSource::Inline/Shared` 和实例 Slot。
  Shared 只保留资源指针及 DefinitionId，解析和权限由正式宿主负责。
- `EmbeddedBehavior` 是内部 Definition/Slot 组合及校验 helper，不是独立持久文件格式。
- `BlueprintLibraryDocument` 保存当前代码、受控类型和抽象绑定要求。必填
  `schema_id=cell.blueprint_library`、`schema_version=1`，不写入格式代际标记。
  缺失或未知身份/版本明确拒绝。

以现行写出格式为初版。新建图、接口和时间轴时使用构造器默认值，读取时不补写缺失的必填字段。
例如空图也保存展示映射，内置函数库的 `package_source` 显式为 `null`。编码器有条件省略的空集合和可选字段仍可省略。
时间轴文本按顺序保存末帧时长、自动播放、循环和忽略时间膨胀四个标志。向量和颜色轨道分别保留三、四个分量，空分量也保留分隔符。
默认动态参数的关键帧写入 10 项，自定义参数时追加 Back、Amplitude、Period 三项。

结构校验允许未完成的作者图。检查累计图/节点/连接/文本预算、跨图身份唯一、有限值、
动态 Pin 库存、稳定连接目标、类型和声明引用。默认上限 64 图、4096 节点、16384 连线、
16 MiB 字符串。运行可执行性由编译和正式宿主解析报告。

公开接口保存完整 Project/OwnerAsset/Definition/Export/Port 身份；来源签名必须由授权正文核对。
受控复合类型最多 64 类、Array 容量 4096、Struct/Enum 成员 256，无递归。
Handle/Resource 是独立类型；Object 字符串不会取得运行引用权限。
`ObjectKind::AudioSource` 是 Scene/Prefab 的私有组件类别，`ResourceKind::Audio` 表示精确音频资源引用。
类型化 `HostOperation` 发布十一项声音操作，签名由 blueprint 的 canonical v1 ABI 定义。
Scene/Prefab Library 可声明 targeted `audio.ended`；抽象绑定必须要求 AudioSource，
事件参数固定为 `serial: Integer` 和 `reason: Text`。其他宿主家族不取得这项能力。

特效使用单独的 `ObjectKind::EffectSound` 绑定。播放、暂停、停止、定位播放、设置音量和设置循环六个命令都要求首个输入为 `target: Handle<EffectSound>`，不能用 `AudioSource` 或资源路径替代。旧版无目标命令的签名仅供打开并替换既有节点，新建或重新配置时请选择 `effect.sound_*`。

独立 Blueprint 的 `InputEvent` 将同一输入绑定的开始、结束声明挂在一个节点上，提供
`Pressed`、`Released` 和 `Key` 输出。规范宿主名称示例为
`blueprint.input.pressed.key.a` 和 `blueprint.input.released.mouse.primary`，
宿主事件参数为空。旧工程保留原有的单边沿声明和节点。输入包括 ASCII 字母和数字、
常用导航键、F2、鼠标左键、右键和中键，以及桌面触控板的捏合和旋转。
所有绑定都可配置 Command、Control、Alt、Shift。
启用的修饰键以此顺序附在事件名称末尾，例如 `blueprint.input.pressed.key.a.command.shift`。
运行时要求完全匹配所选组合，未配置修饰键的事件名称保持原样。定义层提供稳定 ID 和显示名称。


`BehaviorIdentityMap` 统一重写当前定义的图、节点、Pin、声明、类型、局部变量和内部引用。
正常新建使用新身份；确定性映射用于一次完整复制及其镜像。外部资源和精确版本由 owning Adapter 映射。
`NodeTemplate::BASIC_ALL` 保存当前 30 个基础模板；`ALL` 同时包含声明依赖与运行模板。

流程控制模板提供 Switch on Int、Switch on String、DoN、DoOnce、FlipFlop、ForLoop、
ForLoopWithBreak、Gate、MultiGate、Sequence 和 WhileLoop。两个 Switch 可开关 Default；
Int 按起始整数和输出顺序匹配，String 默认忽略大小写；启用区分大小写后才按原字符串完整匹配。Switch、
MultiGate、Sequence 的动态输出由 `FlowOutputLayout` 保存顺序与稳定 key，重命名或删除
相邻分支时保留原连线身份。节点运行时的计数、开关、循环进度属于执行实例。

`Timeline` 的时间输入与 Float 输出为固定 Pin；关键帧及循环模式由[曲线合同](src/timeline.rs)校验，
取样不持有播放状态。用户操作见 [Timeline](../docs/architecture/blueprint-timeline.md)。

函数库调用使用单一 `LibraryCall` 模板。`BlueprintDefinition.library_imports` 保存受预算的
静态库合同与精确实现引用；缺少已安装实现仍能保留、复制和保存节点。节点端口只由
`NodeData.pins/dynamic_pins` 保存，数据 PortId 属于库的稳定命名空间，属性覆盖使用 FieldId。
`node_semantics` 按实际合同判断副作用与等待，未选择节点没有可执行语义；模板级检查保持保守。
Definition 校验引用身份、签名、覆盖值和总预算，实际摘要、平台与授权由冻结编译目录再次核验。
整定义复制重映射作者 ImportId/NodeId/PinId，保留外部函数 PortId/FieldId 和精确合同。

验证：`cargo test --locked -p blueprint_definition`。Native 与 wasm32 共用数据与纯验证规则。

## 数学表达式

[数学表达式内核](src/math_expression.rs)的入口是 `MathExpression::parse`。新建节点默认为 `y = a + b`。
顶层单个等号启用[数学等式记法](src/math_expression/equation.rs)。左侧变量是输出标签，输出角色固定为
`result`。右侧的 `x` 优先，其余变量按首次出现顺序生成 Number 输入，同名复用同一槽。
两侧变量均为区分大小写的单个英文字母，可带十进制数字下标。`x_1` 和 `x_{1}` 都生成 `x_1`。
右侧引用左侧变量会报错。

| 写法 | 输入顺序 |
| --- | --- |
| `y=ax^2+bx+c` | `x, a, b, c` |
| `y=a(x-h)^2+k` | `x, a, h, k` |
| `y=a(x-x_1)(x-x_2)` | `x, a, x_1, x_2` |

等式支持十进制数、加减乘除、相邻因子相乘、`^` 幂、括号与带花括号的指数。
`pi`、`sin`、`cos`、`tan`、`ln`、`exp`、`sqrt` 按完整单词识别，三角函数使用弧度。
可写 `sin(x)`、`sqrt(x)`、`\sin x`、`\cos\left(x\right)`、`\pi`、`\frac{a}{b}`、
`\sqrt{x}`、`\cdot` 与 `\times`。多字母接括号须为已知函数，乘积可写 `ab*(x+1)`。
`1/2x`、`\sin 2x`、`x^2^3` 需要显式分组。排版使用 `equation_latex()`，编辑和保存保留原文。

没有顶层单等号时沿用程序式语法，保留多字母名称、布尔、向量、`==` 等比较、
`**` 幂与布尔异或 `^`。两种写法复用同一类型检查、签名生成、逐步求值和资源限制。
源码上限 1024 字节、输入 32 个、标识符 64 字节、运算节点 256 个、递归深度 32。

## 公开同步调用声明

公开同步图可使用 `PublicCall` 调用实际导入签名为 Function 的端点；验证依据完整
`PublicInterfaceProperty.import` 与已登记签名，不按节点标题猜测同步种类。
Task、公开 setter、Signal 订阅及其他等待仍被拒绝，Blueprint、UI、Scene 和 Prefab 的生命周期安装也不开放。
纯定义校验不解析存储或运行句柄；正式 Domain relation 与 Runtime 继续核验确切来源、
签名、冻结版本和实例代际。当前格式没有增加新节点模板或兼容迁移。
## 函数库静态契约

`function_library` 提供内置 Rust 与外部 WASM 函数共用的函数描述、名义类型表、精确实现
引用、稳定 PortId/FieldId 派生和预算校验。各 profile 的可执行类型与 ABI 见
[WASM 执行器](../blueprint_function_wasm/README.md)，定义本身不执行函数。独立描述使用
`cell.blueprint_function_library` schema 1；沿用当前格式规则，不写入格式代际标记。
反序列化后必须调用 `LibrarySpec::validate`，调用者还须在解析前限制字节量。
验证精确引用的形状不等于验证内容摘要或授予执行权限。

### 函数库字段的单作者值（M4D1）

`CallablePortSpec.default`、`CallableParameterSpec.default` 与 `LibraryCallProperty` 的输入/
参数覆盖统一保存 `AuthorValue`；不增加另一套复合覆盖 map。窄 `author_value_codec` 保留
原 primitive 字节及递归 i64 十进制字符串，普通 Blueprint `AuthorValue` 编码保持。
该 codec 只承载数据和名义作者类型地址，不承载 Binding、None、Bytes 或 Runtime Source。

解析先限制输入字节，再由根有界 syntax 树限制 16MiB 分配预留、128 syntax 深度、
131072 syntax 节点、64KiB 字符串、128字节键、256成员和4096元素；节点费用可能先于
节点数触发。default 的显式null、重复/未知成员和非有限分量拒绝。外覆盖map最多256项，
重复或超限ID在解析该项值前拒绝。根预算覆盖完整树，私有nested DTO不重建预算树。

这些是codec边界，实际 `LibrarySpec`/Definition 仍须校验声明、来源与作者总预算。
M4D1只切换权威与旧标量消费边界；复合default/parameter/override的合同接纳、编译、
正式Command和GUI编辑门继续在M4D后续实现，不能仅凭codec回转宣称可用。

### 复合默认与参数声明（M4D2）

`validate_library_author_field`与`normalize_library_author_field`消费实际不可变Library/
Definition上下文，预检整个候选后才归一，不制造临时Definition或Runtime来源。库default
的地址是本库NamedType，参数也可为Named/Color/Vector；Bytes保持禁止。每值复制计划
1MiB/16384节点/深度32，所有库default累计16MiB/131072节点，文本仍归库1MiB限额。
`normalize_author_defaults`先验证整个库再改任何默认值。Root和成员的f32、窄整数、正零、
Color/Vector有限分量使用同一numeric政策。参数专用名义类型同样要求本库声明存在。
这些是纯合同能力；作品override的owner-aware归一、编译和GUI接入另行完成。

M0 只提供静态合同，不代表节点面板、运行调用或外部包导入已接入。
细节见[统一设计](../docs/architecture/blueprint-function-library-design.md)。
可运行的静态检查入口：

```bash
cargo run --locked -p blueprint_definition --example function_library_contract -- blueprint_definition/fixtures/function_library/scalar-library.json
```

该命令从仓库根目录运行，打印已验证的函数信息与稳定端口身份，不执行业务函数或 WASM。

## B2a 绑定对象的纯合同

`function_library::HostContextSpec::BoundObject` 声明 `HostContextObjectKind::UiWidget`；两类型
也从 crate root 重导出。`CallableSpec.host_context` 缺失/null 为 None 且省略序列化，保持
原无上下文正文。Some 只允许 Number 字段的 Query/Write Function 与 Invocation 状态；
Query 使用 HostEpoch，Write 使用 None epoch，数值/能力/累计预算仍经原校验。三个 WASM
profile 均不接受该声明，结构有效不代表已注册 Builtin 或获得当前 Host 权限。

`LibraryCallProperty.context_target` 可保存 `LibraryContextTarget::Binding { binding }`，
只引用原 Definition BindingId，不保存 UI/Run/Owner/grant。未配置目标可保存；编译负责
拒绝未配置执行。`validate_library_context_target` 使用当前定义的真实 callable 与
LocalTarget 声明校验 Some；没有 Host 上下文的调用拒绝目标。LibraryRequirements 另检查
精确 Local UiWidget，删除或改类别不能遗留目标，完整复制沿 bindings 映射重写。
普通 AuthorValue/ScalarValue 的 Binding/Handle 禁止门保持。本模块只有数据和校验，
SDK、Runtime、Command/Inspector 与双端实际运行须分别验收。

字段形状见[契约](../docs/architecture/blueprint-function-library-contract-v1.md#b2a-绑定对象上下文声明)，
阶段边界见[M6B2 方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-m6b2-plan.md)。

## 库来源名义类型（M4B）

函数库只有 `LibrarySpec.types` 一份纯数据声明；沿用 TypeDeclaration 的有限 Array、Struct、
无 payload Enum 与本库 NamedType 闭包。库叶子仅 Boolean/Integer/Number/String/Text/Name/Color/Vector，
不包含运行引用、Bytes、Any、Flow 或跨库子类型。声明64类、深度32、成员256、Array容量1～4096，
类型和成员名进入库累计字节预算。

现函数字段类型新增 Named(TypeId)，其 wire 是严格 `{kind:"named",type_id:"bptype:…"}`；
原 primitive 字符串与 ScalarValue 编码保持。M4D 使用同一 AuthorValue 支持 Named 默认、
参数和作者覆盖；LibrarySpec 内的本地 Named 与作品中的完整 LibraryImport 地址分别验证。
scalar/buffer WASM profile 仍拒绝 Named 或非空类型表，复合值只进入 typed profile。
SDK、Core/Runtime、Command/Inspector 与实际窗口验收各自保留证据。

作者引用使用 LibraryType（真实LibraryImportId）或 ImportedLibraryType（公开ImportId +实际库
ImportId），不制造 DefinitionId/FrozenResourceRef。子类型 qualification、Collection签名、作者值、
复制与连接都使用 owning Definition 的同一规则；Any不获得名义类型通道。外部TypeId/FieldId/
VariantId复制时保留，只有本地引用上下文ID重映射。

PublicInterfaceSignature 的 required_library_types 是 readonly LibraryImport 投影；type_contract
接受来源限定 PublicTypeAddress，旧Definition类型只保留唯一性 discovery 并明确拒歧义，库不走
裸TypeId查找。实际reader调用 public_interface_signature_with_source，提供真实code owner；Shared
端点资产不能被推断为code owner。reference_owner仅说明readonly引用的复制归属，不参与Runtime
库类型身份或契约digest；正式author library imports保持None，forwarded投影保留原owner。

本模块仍只负责静态结构和pure校验，不授予实际执行、项目权限或库来源信任。实际库契约digest、
publication与项目provenance由冻结catalog/compiler核验，运行使用唯一TypeTable和已检查的Value。
验证入口包括 `library_types` 的同组Native/Chrome WASM测试；编译/测试日志不代替typed业务函数
或GUI作者运行/保存冷重开的阶段验收。

## 数值成员基础（M4C1）

同一 StructFieldDeclaration.numeric / Array.element_numeric 可显式保存 NumericContract。
只允许 Integer/Number/Number32，复用函数合同的 ScalarConstraints；缺省 None 跳过序列化，
显式 null、重复/未知字段、错类型、非有限或倒置范围拒绝。没有新增第二套声明或持久数值值。
库合同摘要、来源布局比较和公开拷贝携带这些字段，Number32 的原范围不先舍入。

validate_author_value 校验候选；normalize_author_value 先校验完整候选，再仅归一有显式合同
的数值成员。Integer checked 范围；f32 有限→binary32舍入→有限→正零→原范围。
suggested_value 有界选择合法建议值；无法表示的 f32 区间明确失败，不把非法0作为默认值。
这部分是数值合同基础，typed derive/raw/Wire 与 GUI 产品验收仍在后续阶段。

## B2b Animator 绑定合同（实现待集成验收）

`HostContextObjectKind::Animator` 的严格 wire 名称是 `animator`，由原
`HostContextSpec::BoundObject` 承载；`object_kind()` 返回正式 `ObjectKind::Animator`，
`wire_name()` 供预算使用。UiWidget 和缺省 None 的原字节不变，不增加字段或格式版本。

LibraryCall 的作者目标仍是本 Definition 的 LocalTarget BindingId。抽象
`LibraryRequirements` 按实际函数 context 比较精确 Local 对象类别；本版 Animator
只允许 Scene host，Prefab 即使保留未配置目标的节点也不能通过该库要求校验。
此纯定义层没有实际 Owner、端点或 grant；Scene endpoint、真实 Animator 组件、
精确实现引用和当前权限由 Editor/Runtime/App 继续核验。Query/Write Function 仍只允许
Number 字段，三 guest profile 拒绝所有 Some 上下文，累计预算按实际 kind 名称计费。

此实现切片的 Cargo、共享 wasm、正式作品与双端产品门由主测试中心统一运行；
不能把本层新增枚举或测试源码视为 B2b 已验收。

## B2c 公开 Number 属性合同（待集中验收）

统一 `HostContextSpec::UiPublicPropertyNumber` 的 strict wire 为
`{"kind":"ui_public_property_number"}`，`bound_object_kind()` 返回 `None`。
它要求 Query Function 的零输入/单 Number 输出，或 Write Task 的单 Number 输入/零输出；
参数与业务错误为空，能力分别为 `ui.public_property.read`、`ui.public_property.write`。
旧 None、UiWidget、Animator 编码保持。Guest/raw/typed/buffer 仍拒绝任何 Host context。
作者目标为 `LibraryContextTarget::PublicInterface { import }`，只重映射本 Definition 的 ImportId。
它引用原公开 Property Number 签名，不授予运行权限，不将 Owner/Instance 写入作者值。
此处是合同实现说明；编译、运行与双端作品验收由集中测试报告单独记录。

公开属性的作者 `node_signature` 与 Core 共用 `LIBRARY_PUBLIC_TARGET_PIN`（`public_target`）。
该 pin 固定为 Input Handle、`port=None`；即使目标尚未配置也保留，业务字段继续使用派生 PortId。
已有同名 reserved role、伪造 PortId、错误类型或方向、重复 role 均拒绝。保存重读与复制保持 role，
复制只重写本地 ImportId / BlueprintPinId，不改外国公开声明身份。
公开目标的 import 必须引用 Resource binding；`LibraryRequirements` 还要求其真实资源类别为 UI，
不接受 Local UiWidget、Scene、Prefab 或 Blueprint 资源要求。这些校验仍不代替 Runtime 端点授权。
M6C3b 新增显式 `HOST_TASK_WASM_PROFILE` (`cell.host.task.v1`) 和
`HOST_PROGRESS_CAPABILITY` (`cell.host.progress`)；复用原 ImplementationRef 与 CallableSpec，
只允许无业务 Context 的 scalar Compute Task/Invocation/None epoch 和恰好这项 capability。
旧三 profile 仍拒绝任何 Host capability；纯结构接纳不等于当前 Run 授权或平台实际执行。

M6C3c `PUBLIC_NUMBER_TASK_WASM_PROFILE` 使用原公开Number上下文，单次read/write各一Task，
分别恰有read或write能力。read Task保守标Write effect/None epoch，不进入同步Query缓存；
公开Property是否要求setter按真实write capability判断，因此只读Property可接read Task。
旧Function、Builtin和原三host-free profile不扩张权限。机器schema同步这项精确Task形状。

M6C3d `ANIMATOR_TASK_WASM_PROFILE` 为原BoundObject Animator增加精确单次read/seek
Number Task形状（保守Write/None epoch，恰animator.get_phase或animator.seek，无params/
errors）。UiWidget Task仍拒绝；旧同步Function和host-free profile不放宽。机器schema
同步精确形状，Scene/Prefab及来源权限由Runtime持有。

## D4 同步 Function 声明错误

独立 `cell.sync-number-errors.v1` 在原 Number Function 约束上要求非空 errors，旧同步
profile 仍拒绝 errors。`library_call_can_capture_business_errors(spec, reference)` 依据真实
精确实现识别新 profile；显式 CaptureBusiness 才增加 exec/then/failed 与原稳定错误 PortId。
普通调用维持纯数据 Function，不增加等待。当前 CallableErrorSpec 没有 required_field，
错误 field 统一 None；每项 code+description 总计最多4096 UTF-8字节，超限明确拒绝。
完整约束与待中心运行的门见
[同步 Number 错误合同](../blueprint_function_wasm/docs/sync-number-errors-d4.md)。

## 完整 Definition 工作观测

`DefinitionWorkCapture::start`（或 `start_definition_work_capture`）显式开启进程范围的数值
观测，统计 `BlueprintDefinition::clone` 与完整 `validate` 的入口尝试，包含失败校验。
默认关闭；关闭路径只读原子开关，不分配、取锁、遍历正文或计时，也不引入 Project 依赖。
它不统计局部图/节点拷贝，不把字符数或 UI 指标推算成完整 Definition 次数。

每次 start 新建 capture ID 与零计数，旧 handle 的 totals 不重置、不迁移。
`handle.stop()` 只关闭匹配自身 ID 的当前 capture，旧 handle 不会关闭替代 capture。
`snapshot()` 按该 handle 读取单调累计值；原生 worker 与 wasm 调用使用同一进程计数。
计数无 command 归属，窗口内其它并发工作也计入；验收应隔离窗口并等待 worker 结束后读取。
观测本身不是编译、测试或实际应用验收结果。

## P2.1a 作者内存集合

`author_collections` 是仅依赖 `std::sync::Arc` 的作者内存表示，不是新正文格式。
`PersistentAuthorMap` 复用 UI owning root 的 AVL 路径复制方案；根 clone 只共享 Arc，
单键修改仅创建平衡搜索路径及旋转所需分支，未改 payload 保持同一 Arc。
借用迭代器使用 O(height) 临时引用，不复制 payload；迭代器 clone 也只复制该引用栈。

`OrderedAuthorMembers` 分开保存稳定 ID slot 与业务 ordinal 顺序。退役保留原 ID、
ordinal 和共享旧值；新插入不能复用已知或退役 ID，显式恢复核对原 ordinal 与旧值。
旧 root 始终保留原状态，不原地压缩、清除或持久化 tombstone，也不声称跨重开永久注册退役 ID。
`MemberBudget` 显式限制当前根 live/retired 数、ordinal 高水位与本次分支创建工作；
失败不安装候选。普通 P1 字段更新使用原领域预算，不由此新增用户可见结构限制。

`CollectionEditStats` 直接记录新建分支、逻辑 payload entry 替换和最大搜索路径；
它不是分配字节、存活内存或对整棵树遍历后推算的共享率。独立测试用扁平 oracle、
保留旧 root、Arc 指针和 clone-counted payload 验证共享、顺序及失败原子性。
Native/wasm 测试共用规则，实际测试结果由阶段 QA 单列。

`CollectionAllocationUpper` 为同一不可变集合更新提供无分配的浅费用查询，供上层在执行
前预收预算；它不依赖 Project，也不产生授权、正文、假集合或新费用池。Map 查询读取
本树缓存高度与本模块私有 `Node<K, V>` 的实际 `sizeof`，分别界定插入、已证存在的替换
和删除；不存在的 key 不能使用替换上界。同树批量插入按每次高度最多增加 1 汇总，
不把初始高度重复套给全部插入。Ordered 查询组合私有 Slot 和顺序树的具体类型。
浅 Arc 界包含两个引用计数、对齐和 64 字节分配保护量；本片 stage 与 retained 均保守
计入所有可能新分配，包括旋转中间节点。调用方另付 K/V 所有的深堆、提供的 Arc 和
外层根，不能把该投影称作 RSS、空间回收或一次更新的实际存活字节。
