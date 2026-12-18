# M7 资源复用与类型合同

> **历史归档契约。** 本文已迁入历史归档供设计追溯与旧基线对照，不作为当前现行接口或工程格式依据。现行核心约束见[顶层架构契约](../architecture/architecture-contract.md)及 `.agents/rules/` 下的专项架构契约。

> 格式代际说明（2026-10-04）：本文保留当时设计与数字；其中旧格式兼容、epoch 屏障和迁移方案已被[当前格式基线](../architecture/format-baseline.md)取代，不是当前可调用 API。

核对基线：M6 提交 `e47b1ad4`。本文记录 M7 的实施合同；各生产层已进入整合，最终证据以实施记录为准。
格式迁移目标：BP4 / UI5 / Scene7 / Prefab7，Project epoch11 / Intent9。App 已注册新格式 Adapter；旧文档普通保存仍保持原版本，既有项目需要显式迁移。
本合同接续[已批准实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/embedded-blueprint-implementation-plan-2026-09-29.md)。拟议 API 仅在实现记录列明通过后成为当前能力。

## 1. crate 所有权与已有阻点

- blueprint_definition：纯作者 ID、PinType、TypeDeclaration、AuthorValue、BehaviorSource/Slot、Library requirements；仍只 cell_id+serde。
- editor/blueprint：全部作者 reducer、严格 codecs、迁移、copy remap、编译与 extraction 纯辅助；不让 VM 读取 Editor。
- blueprint（command_content_review）：ValueType/TypeKey/Value、CompiledProgram/BindingPlan、VM/Host ABI。
- Project/Core 与 App（Root）：泛型 sealed 多资产 extraction、授权/readset/备份/历史、source resolver/run_compile/导航。
- Runtime scheduler：消费 program+bindings plan，Owner/Task/订阅/值预算；不反向依赖 editor。

当前实际必须改：CompileProgramInput 把 initial_values/bindings 编进 program；compiler 要求 local.owner==program.owner；Runtime register_instance_with_bindings 重复该相等；public endpoint 要求 source_resource/resource/q.owner_asset都等于program.owner.resource。Shared 后这些相等关系不可直接删除，必须换为明确 plan 校验。
代码位置：editor/blueprint/src/program_compiler.rs:20/430；blueprint/src/program.rs:117/144/216；runtime/src/session.rs:309/361；runtime/src/public.rs:188/198/283；app/cell_editor/src/run_compile.rs:98；application_run.rs:88。

## 2. 作者类型：单份 tagged 事实且保持 Copy

```rust
// blueprint_definition
cell_id::define_id!(pub struct BehaviorSlotId("bpslot"));
cell_id::define_id!(pub struct TypeId("bptype"));
cell_id::define_id!(pub struct FieldId("bpfield"));
cell_id::define_id!(pub struct VariantId("bpvariant"));

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PinType {
    // 保留全部旧 builtin wire names，Flow/Boolean/Integer/Number/...
    NamedType(TypeId),
    ImportedType { import: ImportId, type_id: TypeId },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag="kind", deny_unknown_fields)]
pub enum TypeDeclarationKind {
    Array { element: PinType, max_items: u32 },
    Struct { fields: Vec<StructFieldDeclaration> },
    Enum { variants: Vec<EnumVariantDeclaration> },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeDeclaration {
    pub id: TypeId,
    pub name: String,
    pub body: TypeDeclarationKind,
}
pub struct StructFieldDeclaration { pub id: FieldId, pub name: String, pub data_type: PinType }
pub struct EnumVariantDeclaration { pub id: VariantId, pub name: String }

pub struct BlueprintDefinition {
    // 全部现有 fields
    pub types: Vec<TypeDeclaration>,
}
```

TypeDeclaration 内 Array.element/Struct.field 只允许 builtin 或同表 NamedType；不允许 ImportedType、Flow、继承、递归、enum payload。独立声明持久 ID 计入整定义唯一性与预算，名称只是显示，不是存取 identity。
调用/事件/变量端口可引用 ImportedType；caller 动态 pin 将 callee signature 的 NamedType规范化成 ImportedType{import,id}，绝不 flatten 到 caller.types。
公开 signature 的 NamedType 始终在 callee Definition 解释，并附 required_types 有界闭包。此缓存经 trusted descriptor 比较，不能变第二套作者 type table。
跨 Import 的 pure连接使用 Definition-aware type identity helper，不直接调用旧裸 PinType.accepts 即发布；编译后必须比较 exact TypeKey，不只同GUID/dense index。不同历史版本即便TypeId相同也不可隐式等价。
没有 Any+type_ref 或 PinDefinition额外origin遮盖类型的双事实。

```rust
pub enum AuthorValue {
    // 旧 scalar/Binding/None 保持编码
    Array { ty: PinType, items: Vec<AuthorValue> },
    Struct { ty: PinType, fields: BTreeMap<FieldId, AuthorValue> },
    Enum { ty: PinType, variant: VariantId },
}
```
复合 ty 必须 NamedType 或 ImportedType，完整 shape从所属可信表验证。BTreeMap自定义 visitor拒JSON重复FieldId；Struct字段集合必须精确、enum variant必须属于该类型。
复合内部只纯 literal，第一版禁止内部 Binding/运行引用；Binding保持 whole-variable 的旧Handle/Resource/Object/Any规则，不允许以Binding给Named变量赋值。
None不扩成所有类型 nullable；Typed/Named值无默认Nil、无ToString/Object/Any隐式转换。

## 3. 作者行为与 Library 文档

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag="kind", deny_unknown_fields)]
pub enum BehaviorSource<R> {
    Inline { definition: BlueprintDefinition },
    Shared { resource: R, definition: DefinitionId },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BehaviorAttachment<R,L> {
    pub slot_id: BehaviorSlotId,
    pub source: BehaviorSource<R>,
    pub slot: BehaviorSlot<R,L>,
}
```
R是宿主的真实Asset/pin/kind引用；普通作品不存运行FrozenResourceRef/AuthorRevision/Widget handle。完整Project来自正式owner请求上下文，Resolver把R变为exact FrozenResourceRef。
SlotId正常创建fresh；remove/reensure不得按SharedDef重新派生旧ID。
Inline也有SlotId；Shared不嵌Body副本。宿主 Slot保存实际UI/Scene locals/resources/initial-values，键引用 source Definition声明，提交仍只宿主资产。

Library：AssetKind::Custom("blueprint_library")，domain cell.blueprint_library；仍使用独立Blueprint编辑器与sourceGraph导航。M0main三种kind策略自然拒Library；Runtime增加ResourceKind::BlueprintLibrary。

```rust
pub struct BlueprintLibraryDocument<R> {
    pub schema_version: u32, // 4
    pub definition: BlueprintDefinition,
    pub requirements: LibraryRequirements<R>,
}
pub enum LibraryHostKind { Utility, Ui, Scene, Prefab }
pub struct LibraryRequirements<R> {
    pub host_kind: LibraryHostKind,
    pub bindings: BTreeMap<BindingId, BindingRequirement<R>>,
}
pub enum BindingRequirement<R> {
    Local { object_kind: ObjectKind },
    Resource { resource_kind: ResourceKind, default: Option<R> },
}
```

ObjectKind/ResourceKind 的静态类别由 pure 包拥有，blueprint 原路径 re-export；运行 OwnerState、句柄和代际仍留在运行层。此迁移保留既有类别与调用路径，不创建重复枚举。
requirements不复制变量/事件/Host参数类型：Binding.kind、Handler.event/target、Event.parameters、HostCall.spec version仍唯一原声明；constraints只补必要类别与默认resource，不再存Widget UUID。
required Host specs与Host events由实际Definition+注册catalog派生/验证，不把任意 ui./scene.字符串列成自由授权。
库Host验证抽象Binding及真实注册能力合同，attachment Host验证实际Widget/entity/保护输入能力；现StandaloneBehaviorHost仅blueprint.ready/closed和NoLocalTarget不能冒充LibraryHost。
BP4 Program正文保留main_graph与BehaviorAttachment；Library没有Slot/main。Utility库无legacy BeginPlay startup。

## 4. 运行类型与不可变值（与 VM peer 对齐）

```rust
// blueprint
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DefinitionSourceKey {
    pub resource: FrozenResourceRef,
    pub definition: DefinitionId,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct TypeKey { pub source: DefinitionSourceKey, pub id: TypeId }
pub enum ValueType { /*旧builtin*/ Typed(TypeKey) } // Copy
pub enum CompiledTypeDeclaration {
    Array { element: ValueType, max_items: u32 },
    Struct { fields: BTreeMap<FieldId, CompiledStructField> },
    Enum { variants: BTreeMap<VariantId, String> },
}
pub struct CompiledStructField { pub name: String, pub data_type: ValueType }
pub type TypeTable = BTreeMap<TypeKey, CompiledTypeDeclaration>;

pub enum Value {
    // 旧variants
    Array(Arc<TypedArrayValue>), Struct(Arc<TypedStructValue>), Enum(Arc<TypedEnumValue>),
}
// Typed*字段private，由与TypeTable验证的构造器生成
pub struct TypedArrayValue { ty: TypeKey, items: Arc<[Value]> }
pub struct TypedStructValue { ty: TypeKey, fields: BTreeMap<FieldId,Value> }
pub struct TypedEnumValue { ty: TypeKey, variant: VariantId }
```

Compiler重化AuthorValue.type语境与所有import namedTypes成Frozen TypeKey，作者不能填runtime SourceKey。
Typed值不能被Any/Object/Str/None隐式承接；明确format/query操作才访问受控表示。
runtime公共值visitor递归查所有Handle，禁止Object/HostTask/Resource隐藏在集合中。旧top-only校验必须替换，Host输入输出/任务恢复/变量覆盖/公开signal也用同一shape与引用visitor。

## 5. 真共享 CompiledProgram 与 InstanceBindingPlan

```rust
pub struct CompiledProgram {
    pub owner: SourceOwner, // Code来源：Library asset+Definition
    pub definition_source: DefinitionSourceKey,
    pub types: TypeTable,
    // graphs/entries/sources/default variable declarations/handlers保持
    pub required_bindings: BTreeMap<BindingId, CompiledBindingRequirement>,
    pub imports: BTreeMap<ImportId, CompiledInterfaceImportTemplate>,
    pub public_interfaces: BTreeMap<ExportId, CompiledPublicInterfaceTemplate>,
}
pub struct BindingOwner {
    pub project: CellId, pub asset: CellId, pub slot: BehaviorSlotId,
}
pub struct OwnerLocalSource {
    pub owner: BindingOwner, pub kind: ObjectKind, pub object: CellId,
}
pub enum ResolvedBinding { Resource(FrozenResourceRef), Local(OwnerLocalSource) }
pub struct InstanceBindingPlan {
    pub binding_owner: BindingOwner,
    pub endpoint_source: FrozenResourceRef, // actual UI/Scene/Prefab/BP Program
    pub definition_source: DefinitionSourceKey,
    pub bindings: BTreeMap<BindingId, ResolvedBinding>,
    pub initial_values: BTreeMap<VariableId, Value>,
    pub imports: BTreeMap<ImportId, ResolvedPublicImport>,
}
```

CompiledProgram不保存实例覆盖、actual Widget/entity UUID、caller实际resource选择。默认变量里的Binding符号留到plan解析；register_instance_with_bindings现有 overrides流程可复用。
资源导入若concrete foreign contract属于Library代码，signature/types合同进CodeKey；actual版本/binding值进plan，严格比较合同，不结构duck-typing。
Runtime分别检查program code.source与plan.definition_source exact、host objects的BindingOwner+ownerHandle以及required类别、resources frozen whitelist；禁止仅删除owner equality来放宽。
CodeKey = exact definitionSource +compilerABI +requiredHostABI +import contracts/type contracts +host lifecycle contract；排除local UUID和普通初值覆盖。两份同库同合同必须 Arc::ptr_eq(programA,programB)，变量/driver/local maps独立。

建议编译函数拆分：

```rust
pub fn compile_definition(input: CompileDefinitionInput<'_>) -> Result<CompiledProgram,ProgramCompileError>;
// input: owner/source/definition/host catalog/resolved imported type+interface contracts/module lifecycle
pub fn prepare_behavior_bindings(input: PrepareBindingInput<'_>) -> Result<InstanceBindingPlan,ProgramCompileError>;
// input: program/actualBindingOwner/endpointSource/resolvedSlot/resources/local capability descriptors
```
Compiler仍editor拥有；Root只能提供授权冻结的解析结果，不在Runtime从Widget读属性拼program。
SourceMap始终指Library，Frame持code source，实际观察带InstanceTarget。编辑Shared图提交Library asset的GraphAddress，slot edits提交host asset；不可做document path alias。

## 6. public ABI模板与endpoint投影

```rust
pub struct CompiledPublicSignature {
    pub declaration: PublicInterfaceSignature, // q.owner_asset=code Library模板
    pub definition_source: DefinitionSourceKey,
    pub inputs: Vec<EntryPort>, pub outputs: Vec<EntryPort>, // resolved ValueType::Typed
}
pub struct CompiledPublicInterfaceTemplate {
    pub signature: CompiledPublicSignature,
    pub implementation: CompiledPublicImplementation,
}
pub struct ResolvedPublicEndpoint {
    pub endpoint_source: FrozenResourceRef,
    pub definition_source: DefinitionSourceKey,
    pub qualified: QualifiedInterface, // q.owner_asset改为actual endpoint asset
    pub signature: CompiledPublicSignature,
    pub binding_owner: BindingOwner,
}
```

Endpoint投影在instance注册时创建，不能把host q改写回shared Arc。PublicLease同时验证实际endpoint资源/slot/gen与definition_source exact，所有typedports/TypeKey保持library来源。
AuthorQuery也通过trusted endpoint descriptor→Shared source解析公开签名；显示为owner endpoint，但需包含declaration source，且required_types完整；缓存候选仍非权威。
公开imports key至少(endpoint_source exact,definition_source exact,QualifiedInterface)；同一library历史pin不能被currentAuthor覆盖。
Copy helper需要知道declaration source ownership：复制UI-only改endpoint/slot，不改sharedDef/Export/Port/Type；UI+Library一起copy才按Library destination namespace映射foreign declarations。

## 7. 旧格式与显式迁移

- BP3/UI4/Scene6/Prefab6普通decode/edit/encode维持旧正文，保留LegacyEmbeddedBehavior的definition+slot；不临时生成SlotId再漏进旧writer。
- 新domain统一内存可用 enum BehaviorContent<R,L> = LegacyInline(LegacyEmbeddedBehavior<R,L>) | Attachment(BehaviorAttachment<R,L>)；codec按header分派，禁止serde试新失败后fallback旧。
- 不把M7字段放入旧writer空默认骗兼容。旧scalar PinType/AuthorValue wire值保持，旧writer对Named/Imported/compound/Shared明确Unsupported/NeedsMigration。
- 显式迁移带backup/旧history barrier：旧Inline→新Inline，SlotId以asset namespace+oldDefinitionId稳定派生；同saved/current DefId双镜像同Slot，不同DefId不得复用；不自动抽库。
- 正常create/ensure freshSlotId；Shared remove/reensure仍fresh，旧slot SemanticRefs拒绝。
- newType table空则旧定义类型与节点ID全部保持；改名按Field/Variant/Port ID操作，名称变化不重分配ID。

## 8. Root泛型原子extraction callback

Project不得依赖blueprint_definition/editor；只用既有AssetId、SemanticRef、bytes与domain IDs。

```rust
// cell_project: Root owns
pub struct ProjectDomainExtractionContext {
    pub project: ProjectId,
    pub owner: AssetId,
    pub new_asset: AssetId,       // Root prepare先分配并在opaque plan中固定
    pub new_revision: AssetRevisionId,
    pub expected_owner_revision: u64,
    pub pin_new_reference: bool,
}
pub struct ProjectDomainExtractionInput<'a> {
    pub current: &'a [u8],
    pub saved: Option<&'a [u8]>,  // adapter必须保saved基线，不能随取current覆盖
    pub target: &'a SemanticRef,
}
pub struct ProjectDomainArtifact {
    pub asset: AssetId, pub kind: AssetKind, pub domain: SemanticName,
    pub current: Vec<u8>,
    pub saved: Option<Vec<u8>>,
}
pub struct ProjectDomainExtraction {
    pub owner_current: Vec<u8>,
    pub owner_saved: Option<Vec<u8>>, // 此operation通常保持原saved字节
    pub artifact: ProjectDomainArtifact,
    pub references: Vec<ProjectDomainAssetReference>,
    pub semantic_mapping: BTreeMap<SemanticRef,SemanticRef>,
}
trait ProjectDomainAdapter {
    fn prepare_extraction(&self, ctx:&ProjectDomainExtractionContext,
        input:ProjectDomainExtractionInput<'_>, descriptors:&ProjectDomainDescriptors)
        ->Result<ProjectDomainExtraction,ProjectCommandError>;
}
```

Source adapter UI/Scene/Prefab严格解码owner current，target完整SlotRef且 source Inline，收集host binding kind/registry requirement，调用editor::extract_inline_behavior纯helper：生成真正Library artifact、owner source改Shared，Slot与实际UUID仍只在owner。
newAssetId通过ctx先注入R resource字段；pin模式用ctx.new_revision，floating模式None；source DefinitionId固定保留。不能回调后由Root对JSON字符串替换assetid。
artifact.kind必须Custom blueprint_library，domain必须cell.blueprint_library，内容由目标Library adapter严格再验证；Root校验new_asset identity不由回调另造、无其它任意资产写入。

移动式extraction保留Definition/Graph/Node/Variable/Binding/Export/Port/Type IDs；Library成为current唯一代码正文，宿主只Shared ref。old doc paths stale，semantic_mapping给用户审阅/迁移，不做隐式alias。
原owner.saved Inline保留，owner.current Shared；新Library可原子发布selected current Definition快照为初始保存版本。旧published owner baseline仍可独立运行，当前新Slot引用Library frozen版本。禁止把owner.saved的旧图偷偷覆盖为dirty current。
Root授权owner edit/new asset create/共享依赖view、锁expectedrevision+readset，sealed prepare冻结所有IDs/bytes；同一Candidate同时validate2domain+relations+budget，单History/Diff/CAS publication。失败无emptyLibrary/半改owner；Undo还原owner旧current与library创建，Redo恢复原IDs。
若extraction会改变外部import的signature source，需同一generic plan处理受影响消费者，或返回NeedsRebind；不能跳过required_type/declaration_source验证。

## 9. 完整Function/Task与复合值预算

- 沿用interface/graph/node reducer，新增原子entry_create与稳定PortRef rename/type/delete，创建Export+graph+BeginPlay+Return一次事务；不是GUI writer。
- public ports扩已有每组256上限，public Task加入typed import mode；local Function原M3Yield兼容，public sync继续无Delay/Wait/Yield/structural safepoint。
- 跨Owner Task复用caller HostTask ticket与target独立VM，捕获stable args+resolved TypeKey；lifetime/cancel/close/late completion/backpressure明确，不把foreign owner Frame塞进caller program。
- Array/Struct构造和setter校验完整candidate后commit，enum无payload，ForEach固定snapshot+cursor，body共享同invocation100k总步数/64层/16MiB累计预算，跨Delay不重置。
- 初选depth32、array≤4096、field/variant≤256、single value≤1MiB，沿用type/declaration累计预算；默认值须实际负载验证，不宣称已经证明性能。
- 类型graph无递归；codec/value validator/remap/value_bytes/public visitor有严格深度/节点门禁，禁止Any JSON/字符串RPC绕过。

## 10. 验收与冻结决策

必验：same exact Library两宿主 Arc共享+不同Widget UUID绑定；A3/B0、sourceMapLibrary/slotHost；retiredSlot旧refs；invalidcap/资源pin/current同TypeId不同版本；UI-only与UI+Library copy/package exactmapping；extraction1Undo与失败无artifact；Port改名ID不变；structured duplicate/unknown/depth/private nested handles；crossTask取消/等待恢复；foreach跨Delay总预算；Native/Web/无源码正式schema/保存重开。

上述合同已在 M6 基线之后实施：静态类型归属纯定义层；提取保留原宿主保存镜像，新 Library 的初始保存镜像等于提取定义；Utility / Ui / Scene / Prefab 来源约束由编译和绑定校验。BP4 / Library4 / UI5 / Scene7 / Prefab7 通过同一次 epoch 11 / Intent 9 显式迁移接入。最终验证和平台限制见实施记录。


## 资源包与确切版本

M7 资源包 schema 2 增加来源项目、同资产多份保存版本及独立当前作者镜像。schema 1 解码仍保留；没有历史镜像的旧包不能猜测当前版本作为旧 pin。导入统一分配目的 Asset / Revision，完整身份表应用到保存与作者镜像，来源签名由 sealed 包闭包验证；不按目的项目当前资源冒充源证据。新版本只改变新导出的包，不在项目打开时改写既有包。

内存作者会话若有尚未发布的编辑，持久创建资源的提取、复制或导入仍遵守 Project durable Command 的发布前置条件，需要显式保存项目后执行；不得借提取隐式发布其它已确认编辑。这一限制不改变普通持久 WorkingCopy 的原子提取与保存基线保留。
