# M6B2 可信绑定对象与正式 Host 能力

日期：2026-10-16。B1 基线 `76ab9662bd8a904be3579ceab0d2390b6d547771`。
用户已批准全部 M6 范围、逐版验收并自主推进；本页细化已批准的对象能力，不是完成收据。
[总方案](blueprint-function-library-m6-plan.md)的 Native 隔离、外部业务 Host、同步 Function
和实例复用保持后继独立阶段。本地只读库存位于 m6/b2/preparation。

## 分版和出口

1. B2a：可信内置、同 Owner UiWidget 的 Number 读取/写入，正式 BindingId 目标和撤权。
2. B2b：明确的 Scene 标量视图及效果、真实场景推进和跨 slice Query epoch 失效。
3. B2c：UI 已导出公开属性的完整端点查询/效果。复用原 opaque lease、安全点和回执；
   PublicSlot 保持独立类别，不因本版取得 UiWidget 身份。若效果需要原异步公开调用，
   单独选择正确 Task 合同，不能假称同步 Function 已完成。
4. B2 收口：双端作品、授权撤销、对象/Owner 退休、保存重开与来源核验。

每版测试、实际运行、同步文档后独立提交；外部 guest 的业务 Host 仍等待 M6C。
B2a 不能代替全部 B2，也不能开放任意文件、网络、时钟、随机或对象名查找。

## B2a 新字段与映射

沿用当前格式版本1，不重写旧正文或旧合同摘要。新增两项有界可选内部字段：

| 所属 | 正式 wire | 规则 |
| --- | --- | --- |
| CallableSpec.host_context | `{"kind":"bound_object","object_kind":"ui_widget"}` | 缺失/null为None，None省略；严格object/tag/重复/未知字段拒绝。只允许Query/Write、Function、Invocation和标量字段，Query需HostEpoch，Write需None。Compute/Task/observations/buffer/typed/guest拒绝。 |
| LibraryCallProperty.context_target | `{"kind":"binding","binding":"bpbinding:…"}` | 缺失/null为None且省略；仅原Definition BindingId，不保存对象/Owner/Run/generation/grant。Compute/B1或未声明Host上下文的调用拒绝Some。 |

非None host_context进入 `canonical_contract_bytes` 的函数合同投影；None不加入投影，旧
Compute、三profile和B1摘要黄金字节保持。CallableSpec本身不带ImplementationRef，故“只允许
Builtin”还须在Native注册、精确编译引用、三profile静态检查和App中央授权分别落实。
新reader可读旧None；旧reader明确拒绝新字段，不删除新事实伪造兼容。

作者可保存新建但未选目标的节点，编译明确报告“尚未配置对象绑定”。Some必须引用本
Definition真实LocalTarget Binding，并满足当前LibraryRequirements中的Local UiWidget要求。
整定义复制使用原bindings映射；删除/改类别不得遗留误绑，正文语义Diff须包含真实目标。
context不是Pin，不进入ScalarValue、普通parameter或AuthorValue的Binding数据通道。

正式操作沿 `blueprint.property_set`，属性名 `blueprint.library_context`，值为Null或严格
`{library.binding: BindingId文本}`。只引用授权查询中的声明，GUI的目标选项与Agent/CLI共用
当前图、完整Node SemanticRef、原PR/doc revision、prepare/apply和一次事务。无变化仍核验
完整来源后零历史；取消Draft零修改；不会回退Self、首控件或同名匹配。

冻结CompiledLibraryCall新增私有context target。新 `new_bound` 原子构造带目标的完整call；
旧构造器只接受无上下文合同，不先暴露半配置call再public setter修补。保留开销计入原
retained预算，same_contract、required_library_calls全等、编译指纹均包括新事实。

## B2a 精确发行与 SDK

固定库 `org.cell.ui_value`，namespace `028c07fe-e352-4d33-aa69-beeefa0bf613`，version1.0.0，
release `cell-ui-value-1`，仅 Native/Web 可信 Rust 实现：

- `read_number`：Query Function，输入无业务值，输出Number，能力恰为 `ui.get_value`。
- `write_number`：Write Function，输入有限Number，输出无，能力恰为 `ui.set_value`。

复用 BoundScalarQuery/BoundScalarEffect 与借用 QueryContext/EffectContext。Context不是业务Pin，
宏显式 `host_context = "ui_widget"` 生成正式元数据；旧演示None上下文保持SDK测试，生产不授权。
StaticCallable/raw、typed/buffer和guest导出继续拒绝Host上下文，不能只靠目录可见性放行。

同步Context共享一次调用的budget和first non-Business fatal。每次Host操作先短路原fatal，
再检查声明能力/当前Host权限、计费、执行和输出验证；invoke_exact在接纳函数返回前再次
裁决首fatal。Query epoch变化和系统Host/Permission/Budget/Output错误均sticky，可信wrapper
捕获后返回Ok也不能掩盖，后续写不能继续。B1 owned Task状态不另作修改。App保留首个typed
Host故障，SDK错误码映射不解析Display字符串；非Number在Host内拒绝并记录typed fault。

## Runtime proof 与 Host 分借

Runtime沿原冻结call预检，再从原instance.bindings/InstanceBindingPlan解析目标；真实binding
object记录、OwnerLocalSource、endpoint、binding owner、Run/Owner/instance/generation/kind
完整匹配。真实调用scope还需匹配scheduler任务或当前inflight allocation：原VM运行时任务会
暂移出scheduler，不能只查tasks，也不能误称旧library_preflight已检查这一点。

构造crate私有、不可Clone/Serde的短借用opaque `LibraryObjectContext`；只在原同步回调内
向Host暴露已核验值。proof helper借RunSession，显式分借RuntimeHost.session与dispatcher；
不复制Session、不用RefCell可重入借用、不从App提供的handle构造proof。拒绝cleanup、Closing、
裸Paused和安装期例外，仅既有明确debug stepping scope允许执行。

proof epoch用checked组合真实query/state epoch；Write在产生效果前预留可增长epoch，溢出先
拒绝。成功或失败后的原write失效语义保持；跨VM slice真实UI输入仍沿原invalidate_host_state。
只给单次同步调用proof，不可保存到async或后续Run使用。

## App 的实际数值与授权

复用实际RuntimeUiHost记录和driver模型；不能从Widget读取业务值。新增窄typed number
getter在clone任意UiValue之前检查kind、敏感标志、finite，再仅Copy f64；既有owned get_value
在发现Text前会先clone文本，不用于本版数值getter。setter复用原driver归一化与模型commit，
沿mounted/Ready/close/gate/值预算和完整object身份检查。Slider可能clamp，后继read读取实际
归一值，不能假称物理数值一定等于输入。

App适配显式分借真实UiHost、grant和冻结input，不经DerefMut借整个组合Host，不泄露私有record。
库目录不授予权限；当前真实Run中央策略核对确切注册/合同/release、Owner/instance和具体绑定，
read/write各自检查。非持久grant_generation与撤权使用同一UI/Bridge helper，并检查原Run和代次。
撤销后旧证明和后续调用Permission失败，已发生的运行实例写入不重放或补偿，不改变作者/Undo。

## 验证与风险

- 原摘要/正文None黄金保持，新字段改变摘要；严格null/错tag/重复/未知字段/错类型与三profile拒绝。
- SDK真实正反编译、Context非Pin、返回别名、首fatal被吞与后续效果仍拒绝、共享次数/字节预算。
- Runtime真实冻结program/plan/object+原VM，foreign Run/Owner/source/generation/kind/Binding/Slot、
  无真实scope、cleanup/Paused、对象退休、epoch溢出/跨slice变化与显式debug scope。
- 正式Command/GUI同路径、Draft/取消、单次确认、无变化、冲突、完整Diff、Undo/Redo、binding remap。
- 两个同类型UI数值控件明确绑定其中一个（同文档作者name沿原唯一规则），不同运行实例的同来源对象不得跨Owner访问；读真实值，写只改Runtime模型，另一目标和作者正文不变；
  撤权阻止后续写。Native/Web实际操作、保存新进程/页面重开及稳定身份分列。
- fmt、受影响包/调用方、wasm、格式登记、依赖、docs与实际应用；通过后独立中文提交。

本页是批准范围的可执行切片合同；未把提案中的不存在API、只读库存、编译成功或B1结果当作B2通过。

## B2a 本版结果

已完成可信UiWidget Number、正式作者绑定和Native/Web v2实际验收，见[最终证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-value-2026-10-16/README.md)。完整App1233/1/52原红与仅cfgtest修补后socket9/0分列，不冒充全量全绿；feature-off限制保留。B2b、B2c在独立工作区并行实现，各自仍须中心测试、实际运行、文档和提交后验收。

## B2b 本版结果

B2b的可信Scene Animator标量读/seek、正式绑定、跨slice真实推进及独立read/seek撤权已实现，分层测试与Native/Web v3实际运行、保存冷重开已留证，见[本版验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-scene-animator-2026-10-16/README.md)。首版明确只支持Scene端点，Prefab拒绝保持。App未重复全量门，专项重叠、历史红轮、Web观察与完整Native Query的证据强度分别说明。

B2a保持前版已验收；B2b实现与精选证据由中心复核并同次中文提交。B2c公开属性及外部业务Host、M6C–M6E均按已批准方案继续，开发提交不当作已验收。构建后纯格式登记变化与v3产品内置清单另列，不冒称最终所有源码逐字节相同。

## B2c 本版结果（2026-10-17）

公开UI Number已沿正式Property import、真实Owner/Instance、原Runtime Query/FIFO与typed
回执接入；分层机器门及Native/Bridge/Web v1构建通过。Native已实际验证42.5/0双实例、
读写独立撤权、旧代次拒绝、新Run重置、作者同选/取消、Undo/Redo/Undo+Save与Stop不改作品。
Native首次冷开Root/Child完整Query与原P4精确相等，冷Save0/0 seq0；后续未归因同正文
事务保留，另在freshP5独立证明popup取消不改fullQuery/history。Web已正式31files导入，
正向42.5/0及read/write撤权诊断实际留图；Save/reload后选确切项目、冷图13nodes18wires、
新Run再42.5/0，本版双端功能运行与保存冷开通过。Web未执行同选/UndoRedo、无完整作者
Query，Native/共享自动化回归单列，负向数值不据截图推断。App8含默认导出no-op，显式QAexport
另有1项通过；不能将构建与专项绿门当作双端产品或完整App全量完成。
证据及原红限制见[公开UI Number](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-public-number-2026-10-17/README.md)。
