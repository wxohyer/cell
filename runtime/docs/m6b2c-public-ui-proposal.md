# M6B2c UI 公开属性：合同冻结提案

状态：2026-10-16 Root 已冻结跨 crate 形状；独立工作区实现中，待测试中心验证。
基线 `87169fb0f0d0d9babc0ac8907c8d00a5c1c5a76b`；分支 `codex/m6-b2c-public-ui`。
本版不操作主09ff，不运行Cargo/产品/窗口。实现前置窄接缝与测试稿不等于B2c通过。

## 已有事实

- 本仓库没有独立 `PropertyId`。公开属性的正式持久身份为 `ExportId`，完整地址为
  `QualifiedInterface { project, owner_asset, definition, export }`。
- UI 的公开 Property 是行为 Definition 显式导出的变量；`CompiledPublicImplementation::Property`
  指向实际实例 VariableId。不存在 RuntimeUiHost 的第二张“任意 Widget 属性表”。公开变量改变
  不自动同步 Widget，显示关系必须由原作者图建立。B2a数值Widget上下文不能作为公开变量的替代。
- 声明来源与运行端点不同：`DeclarationSource`、`DefinitionSourceKey` 属代码；
  `FrozenResourceRef`、`BindingOwner {project,asset,slot}` 属实际UI端点。
  `InstanceBindingPlan.imports` 的 `ResolvedPublicImport` 持完整 endpoint/code/binding/signature；
  目标 `BehaviorInstance.endpoints` 必须与之全等。
- `PublicEndpointLease` 私有payload、不可serde、受原BytesCopyReservation计费，可Clone共享信用。
  构造只有 `resolve_public_endpoint/resolve_public_setter`，使用时再次 `validate_endpoint`。
  稳定ExportId相同不能替代完整来源、端点版本、实例/Owner/Run/generation检查。
- 原查询 `GetPublicProperty` 同步调用 RuntimeHost.get_public_property → resolve lease →
  RunSession.get_public_property，只读实际实例变量。普通节点不是HostOperation枚举中的Widget查询。
- 原效果 `SetPublicProperty` 编译为 `PublicCall`；begin_public_request_at 产生目标scope并排入
  目标Owner FIFO。只有process_public_work真正set_variable后才queue/flush回执。它不是同步Function。
- Preparing父构造setter有独立窄例外，本版显式不继承。B2c运行Query/Write只接受Ready目标。
- resolve_public_view 只接受真实 `RuntimeHandle::Owner/Instance`。Object和PublicSlot均拒绝。
  PublicSlot是布局组合容器能力，不是属性对象或UiWidget。

## 建议最小发行

仅可信Builtin、Native/Web，同一项目冻结清单内 UI Ready Owner 的显式公开 **Number变量**：
`read_number` 为 Query Function（HostEpoch），`write_number` 为 Write Task（QueryEpoch None）。
读写能力独立且可撤销，临时建议 `ui.public_property.read/write`；库ID/namespace/release由Root确定。
Read仅接受真实签名output一个PinType::Number；Write额外要求input一个Number和read_write导出。
不接受Bool/Text/Handle/Named等所有属性，不自动枚举私有变量，不接受调用方自报字符串路径。

原能力授权不是endpoint声明：App中央仍核对exact release/ref/catalog/spec、当前Run/调用Owner和
能力代次。撤销必须失效原query epoch；排队效果在真正目标FIFO执行前也重核权限，无法重核则取消，
不能在撤权后消费旧lease完成写入。Stop、Owner退休、源撤销、重复/迟到回执保持原清理语义。
已提交旧值不追溯删除，尚未提交query demand按原epoch规则重算。

## Root 已冻结的上下文与接收者

统一使用 `HostContextSpec` 的独立 `PublicEndpoint/UiPublicPropertyNumber` variant；
不增加 `CallableSpec.endpoint_context`。对象与公开端点仍是不同权威类别，
`bound_object_kind()->Option<ObjectKind>` 只为真实 BoundObject 返回 kind。
None 的旧摘要字节保持，新增 variant 的 canonical 字节必须明确且有 golden。

- `LibraryContextTarget::PublicInterface { import: ImportId }`，wire tag `public_interface`。
- Compiler 保留 `public_target: Handle` 接收者 Pin，接收真实 Owner/Instance 数据流；
  不进入 SDK ScalarValue/AuthorValue/业务参数。
- Pin 角色与业务 PortId 隔离；remap 只映射本 Definition 的 ImportId，并保留完整
  SemanticDiff 的连接新增/删除。导入资源 binding 仍只声明授权资源与签名。
- 继续复用原 QualifiedInterface/ExportId、冻结 endpoint/code、BindingOwner.slot、
  CompiledPublicSignature 和 opaque lease；Object/PublicSlot/Preparing 不进入此上下文。

## 必须是正式 Task，不能伪装

当前SDK宏只生成Compute Task，Some host_context仅允许Query/Write Function；NativeInvoker也
只允许Query/Effect使用该上下文。不能仅改descriptor.call_kind便称Write Task已实现。

需要一个限定为可信public-property Task的真实executor适配：先核对冻结library/input/capability，
从原scope+import+真实receiver签出/登记实际lease，沿原PublicRequest进入目标Owner FIFO，完成后
按原ticket一次恢复LibraryTask。SDK只提供有界标量输入处理与声明，不持Runtime、lease、Widget或
ProjectSession；不得造一个永远Ready但被跳过的假TaskFactory。

建议桥接在Runtime原begin_library_task路径，不让App在Host回调中重入RunSession。可以增加
专用Host授权hook和opaque执行permit，但不复制Session。B2c writer的私有request绑定原
CompiledLibraryCall/EffectCallId；公开请求回执保留typed failure，再转换为LibraryCallError。
原public.replies为Result<HostValues,String>，这是确切缺口：不能解析Display恢复Budget/Permission，
也不能将系统失败变成可捕获Business。旧普通节点可在边界转Display，内部必须保留结构化错误。

Query亦应由Runtime先完成全endpoint校验和借用数值读取，再交可信SDK Query适配；短borrow只在
同步回调内有效。App自报handle、Session clone、Widget读值和保存lease到后续Run均不能构成证明。

## 可先实施的独立接缝

1. Runtime私有Number公开属性读取：仅接受原opaque lease，重用validate_endpoint，对实际UI Owner、
   完整plan+endpoint+code+slot、Property变量和真实Number类型再次检查；借用实际Value，先判类型/
   finite再Copy f64，避免get_public_property先clone任意Text。不新增对外权威或改变原普通节点行为。
2. 实际freeze_resources/register_instance_plan/mount/resolve lease的回归夹具，覆盖两实例同export、
   Resource版本/BindingOwner/definition/slot/Owner generation、Object/PublicSlot、Preparing/Closing、
   非Number和超大文本。在Root测试中心运行，子工作区只静态实现。
3. 正式Command/App harness复用原behavior.interface_create/set（公开变量读写模式）、
   behavior.import_create、UiCreate→原public节点；证明公开变量效果走目标FIFO/回执、作者不变。
   元数据确定后把相同harness换成LibraryCall，不另造作者正文和Host。

## 实施拆分与待验证

- Definition/SDK：统一HostContextSpec新variant、canonical/strict/schema、public上下文封禁raw/typed/buffer/guest、
  真正Task adapter。新字段会触及全Codec/seal，不能仅检查host_context.is_some而漏endpoint_context。
- Core/Editor：原子new_public_property构造器、import/signature/receiver校验、稳定pin、正式Command/
  Inspector/NeedsRebind/remap/预算；普通get/set保持。
- Runtime：实际scope/inflight、lease、Query标量接缝、typed回执、原FIFO/暂停/取消/拒绝后不重放；
  writer授权在admission和执行两处核准，授权持有者不留在客户值里。
- App：当前Run独立read/write grant+撤权（checked epoch失败则关闭/Stop）、exact catalog授权、
  输出模型；不直接改Widget。生命周期效果安全点不因新Task放宽。
- 验证：同UI源码两个运行Owner、同名不同资源/版本、只读属性写拒、双端实际图/运行/撤权/Stop/
  源变化/保存冷重开、complete FIFO满/Paused late completion/重复取消、Typed failure与epoch溢出。

本工作区没有Cargo/运行/视觉通过结论。Root 已批准上述metadata形状；Runtime窄接缝开发不代表B2c完成。

2026-10-16 先行源码切片：`RunSession::public_ui_number` 为私有borrow getter，重核
完整lease/plan与Ready UI/Number签名后只Copy f64；`PublicRegistry.replies` 内部保留
RuntimeError，原Property setter失败与queue预算错误不提前丢失分类。旧普通Host完成边界
才转文本。新增真实freeze/register_instance_plan双实例与全身份反例夹具，尚待中心运行。


2026-10-16 第二源码切片：统一 Definition/Core/SDK 已作为依赖合入；Runtime接入真实
`library_public_function` / `begin_library_public_task`。`LibraryPublicNumberContext` 短借用
当前Session，Task私有capture/一次permit/一次Number请求/原Owner FIFO/typed ack均关联原
library ticket。Host负责真实SDK factory及poll，Runtime不引入SDK生产依赖。成功completion
必须先消费success ack；SDK系统失败清除未执行setter；原公共回执保留typed failure。
源码含12项真实Runtime/SDK专项，尚无中心编译或测试通过结论。
