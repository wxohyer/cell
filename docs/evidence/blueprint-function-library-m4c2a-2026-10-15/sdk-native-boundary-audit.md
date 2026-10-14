# M4C2 SDK Native 基础边界只读审计（复核关闭）

日期：2026-10-15。仓库 `/Volumes/App/worktrees/09ff/Cell`；基线 HEAD `82237e1e03a5d4c0c5d0bb0168d4651be3129b9d`，分支 `codex/blueprint-function-library`。审计对象是未提交的SDK typed Native基础、Definition纯声明context与Color/Vector旧ABI拒绝。Root在本轮持续修复；本文以最后一次源码复读为准，旧发现均已关闭，不再列为当前未修问题。

本次只读源码/diff/现有日志，只更新此报告，没有修改源码、运行Cargo或自行开展运行验收。源码行号为复读定位，后续fmt/编辑可能漂移。

## 当前结论

只读复核可以关闭：没有剩余独立确认的SDK官方复制预算绕过、numeric合同绕过或候选数据自行授予Runtime来源的入口。此前发现的共享转换credit、output key/slots顺序、完整default tuple、metadata/ID费用、可变Fn resolver、validation heap scratch以及公开output转换Vec入口均已修复。

这只说明当前Native基础代码审查结果，不表示typedRaw/Wire、App、可信manifest或Native/Web双宿主闭环完成。任意用户Native业务Rust仍属于可信代码；本审计核对的是SDK自身控制的官方操作，未声称原生代码隔离。

## 已关闭发现与最后源码证据

| 关闭项 | 现实现与定位 |
| --- | --- |
| decode/转换费用不共享 | `typed/mod.rs:280-319` DataContext携同调用Rc<RefCell<Budget>>；`invocation.rs:519-522` execute创建共享预算。String clone在 `mod.rs:670-675`先预约len；get<T>在 `invocation.rs:67-72`先查实际metadata并预约Rust控制体。 |
| List/Record控制结构复制未预约 | `mod.rs:524-545` record map先reserve rows；官方derive的Record fields Vec、List Rust Vec/List DTO Vec调用相同context reservation（macro `data.rs:217,274-275`）。只有成功预约后才创建Vec/map。宏这里只作为正式SDK调用方证据。 |
| metadata resolve/比较临时分配未预约 | `mod.rs:379-438`借用static declaration先估names/keys/member structs/比较控制费用，`:427`先reserve，再`:428`resolve，`:432`执行等价比较。正常静态field/variant ID路径分别在`:323-336`先预约固定256字节，再沿唯一derive helpers。 |
| output key/slot检查晚于转换、key正文漏费 | `invocation.rs:80-126`首先检查≤8、T::TYPES.len、无重复，沿正式validate_key检查字符/长度并checked累计key字节；先预约key正文/map rows，再into_data_values，随后核对实际返回数量。旧超长key/空keys+单值向量不再先触发SDK分配。 |
| 完整default tuple末项错误前已copy | `invocation.rs:536-567`先借用给定值/default完成required/unknown/type/numeric/capacity/aggregate预检；default费用由Budget.add_default(:183-208)提前消费。之后`:568-598`才insert/clone/normalize。late required失败不会复制前项String default。 |
| 公共Fn resolver可在两次遍历改变声明 | Definition接口改为固定不可变 `AuthorTypeContext::Definition/Library`，`validate/normalize_author_value_with_context`不接受任意Fn；正常SDK借用actual LibrarySpec.types，先全值验证后修改numeric。 |
| validator work Vec未预约 | `blueprint_definition/src/controlled_types.rs:735-763`已改borrowed递归walk；每节点先核depth≤32/nodes预算，Array/Struct逐项访问，不创建work Vec或一次压入全部成员。normalize(:767起)仍先调用该验证器，再修改固定context指导的数字。旧4096 Float Array临时heap stack向量不存在。 |
| 公共BlueprintDataOutputs单值/tuple入口绕过Vec预约 | `typed/mod.rs:686-713`官方单值实现自身先reserve 1行、tuple实现按Self::TYPES.len先reserve；NodeResult(:701-705)只delegate，()空Vec无heap正文。`from_return`现在只预约key/map，未重复预约output Vec。直接调用官方into_data_values也不能绕过此门。 |

以上关闭由源码顺序确认；每条不是以编译成功作为证明。原初读发现及最窄修已在会话反馈Root，本文不再保留旧问题为当前P1/P2。

## 验证scratch与输出正文转换的专项复核

- `Budget::add` (`typed/invocation.rs:210-318`)借用递归计算实际String/Vec capacity、record row费用、累计节点/深度/总容量，无候选正文clone。输入给定值在normalize或Rust转换之前入账；defaults先完整preflight再构造。
- 候选AuthorValue验证现在无heap work stack，解决了Array输入retained费用已满却另分配whole-work Vec的缺口。深度与节点检查均在递归进入每节点时完成，不把bounded递归冒充无上限遍历。
- 输出String::into_data (`typed/mod.rs:677-678`)移动业务已有String，没有新正文clone；Color/Vector复制固定分量，List/Record新DTO控制结构先预约。任意业务代码已自行创建的超大owned结果由最终完整Budget.add/contract门拒绝，不能因owner move无需copy而当作已被接纳。
- 单值/tuple输出Vec预约放在公开官方trait实现内；手写TypedInvoker直接调用这些实现也消费当前shared credit。自定义trait任意Rust分配仍不能被SDK抢占，但其candidate最终必须通过actual spec的完整输出库存/数值/shape/capacity门。
- metadata比较与ID构造沿同shared credit，没有通过临时复制另一张Runtime TypeTable、自报source或新registry规避计账。DataContext的budget不携Project/Host/Run权限。
- 固定LibrarySpec验证与Native注册有自身finite合同预算；它们不是typed transport candidate body。当前审查未把这些metadata结构检查冒充Native执行隔离，也未找到新的实际payload复制低估向量。

## 来源、numeric和完整tuple边界

| 边界 | 当前结论 |
| --- | --- |
| Source-less候选 | DataValue仍复用AuthorValue，没有Runtime TypeSource/LibraryTypeSource/Handle/lease。Binding/None被typed admission与intrinsic拒绝；foreign PinType不能通过actual NamedType库lookup。TypeId自报不会授予VM来源。 |
| 实际声明权威 | DataContext.library private且immutable；Native实际LibrarySpec验证；手写BlueprintData的metadata与返回DTO均是候选，不替换实际表。check_type对Named root核对正式derived IDs及完整声明。 |
| exact binding | Native new_typed配对TypedCompute并冻结完整contract digest/release/targets；invoke_typed_exact比较完整ref、真实Function adapter、Builtin和当前目标。不按裸function name或TypeId授权。 |
| 窄整数/f32 | 实际BlueprintScalar traits给TYPE/INTEGER_BOUNDS，静态member/field合并固有范围与显式范围；窄integer用checked转换，f32沿Number32先舍入再核原bound，保留finite与正零规则。 |
| Color/Vector | Native AuthorValue.Color本身[f32;4]，逐分量finite/+0；Vector保持[f64;3]，没有clamp或颜色空间变换。未来Wire的f64分量→Color overflow门仍须独立验收。 |
| 完整输入输出 | unknown keys与required/default整tuple在业务前校验，非法值不回退default；输出数量/库存精确并按actual声明normalize。失败不会交付成功prefix。 |
| 原生代码范围 | SDK不能防止可信Native业务任意Rust分配/全局副作用；这不取消官方String/List/Record/tuple/metadata操作的copy reservation。当前这些官方路径已连接shared credit。 |

## 旧 scalar/buffer/raw 仍拒绝新类型

- require_untyped_library检查types为空并对每callable调用require_non_named_contract；后者明确拒Named/Color/Vector。types为空的直接Color/Vector callable也不能进入旧Native scalar。
- buffer::task_spec调用相同reject gate；旧buffer Native/Guest/Wire维持独立Bytes profile，没有隐式扩大结构值库存。
- scalar Wire/task_spec、旧Guest注册/调用均先要求scalar/untyped合同；ScalarValue.normalized_for明确拒Bytes/Named/Color/Vector。
- StaticField.checked/旧Writer类型match拒结构字段；旧raw Decoder只接受既有0-5标签，保留原magic与字段编码范围。
- Definition旧WASM profile验证同样拒结构字段/参数；typed profile/raw/Wire尚实施中。源码拒绝路径存在不代替旧golden或真实guest宿主验收。

## 本轮现有测试证据的边界

本审计没有重跑，读取到的局部原始日志包括：

- `root/typed-copy-gates-first.log`：typed_data 5通过，含metadata/decode credit与output key inventory-before-conversion。
- `root/typed-derive-first.log`：typed_derive 2通过。
- `root/typed-default-preflight-first.log`：late missing required 1通过，default copy计数为0。
- `root/typed-real-compile-first.log`：真实宏consumer正反/alias/contract violation testcase通过（9.12秒），用于实际编译消费证据。
- 较早 `root/typed-shared-budget-correct-env.log`记录3 typed_data/2 typed_derive/1 typed_macro；它不能充当Root当前所报typed_macro 2项或最后源码快照的冻结证据。

Root已报告当前typed_data5、typed_macro2、typed_derive2、lateDefault1及真实shadow/改名宏正反通过，正在开展最终Native基础冻结验证。本报告区分Root状态与本次已读日志，不合并成一个未经SHA绑定的“最终全部通过”数字。

## 只读关闭与阶段限制

当前Native基础源码审查没有剩余独立确认的预算/来源阻塞项。后续冻结receipt应绑定最后SHA与对应Native/wasm/Chrome结果，并包含更新validator/公开output Vec入口后的相关回归。宏、typedRaw、Wire、App与Native/Web双宿主各自仍有正式验收边界，本只读关闭不是M4C2全阶段完成或产品闭环声明。
