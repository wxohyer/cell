# 大文档 P0 操作、字段族与格式消费者清单

状态：P0.2 操作/字段/消费者登记完成；正式运行时 schema 与 Registry 精确对照通过。2026-10-23。
源码基线为本工作树 `codex/large-document-p0@e2bb9cbd`；源文件指纹覆盖本轮实际工作树，
含并行加入的观测代码。登记清单不是性能实现完成证明，不改变原课件或既有格式。

## 导航与机器证据

- [统一架构](../architecture/large-document-authoring-and-storage-design.md)：同一 ProjectSession、
  owning typed root、effect、投影租约、历史根与分块发布边界。
- [实施计划](large-document-authoring-implementation-plan.md)：P0.2、P1.0–1.4、P2 与 P4.0 的工作包。
- [P0 冻结合同](../architecture/large-document-p0-contracts.md)与
  [ADR-0034](../adr/0034-large-document-roots-and-chunk-storage.md)：目标 root/effect、来源信任、
  预算、Content、历史/保留与读者租约；本清单的后续阶段归属遵循这些合同。
- [输入、Command 与作品权威](../architecture/editor-interaction-command-contract.md)：GUI/CLI/Agent
  同路、Draft、一次确认事务和迟到/未知结果的强制合同。
- [当前增量范围](../../project/docs/session-incremental-authoring.md)：现有源码的 typed 适用条件。
- [逐操作与字段族 JSON](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/large-document-p0/operations.json)：10 个正式 Adapter 的完整
  `operation_schema` 名称集合、25 个 ProjectCommand、2 个生命周期命令、13 个内部可逆操作、
  19 个操作分类、generic 属性的字段域与 12 个字段族；正式 Registry 的 77 个 tag、1088 个
  tag/字段对也已逐项保存。分类引用共享失败合同，不省略正式操作名。
- [消费者 JSON](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/large-document-p0/consumers.json)：32 个正式格式边界的实际文件、
  源码锚点、平台、当前读取权威、新格式改造点与验证闭包。
- [历史只读检查器](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/scripts/check_large_document_inventory.py)：核对源文件指纹、路径/锚点与 Adapter 分类，可追加 Rust fixture 对照。脚本与其冻结 JSON 不再从当前工作树运行。

P0 登记的“完整”指正式产品注册的 Adapter schema 操作集合和下列关键格式边界，
不是整个仓库所有文本读取调用的传递闭包。运行时每个目标的 affordance、宿主能力、ACL、
资源类别和参数 schema 仍能拒绝某个已声明操作；登记一个名字不等于每个资源都能执行。
同一个 generic 操作的内部字段也必须分类，不能用 `ui.property_set` 一行代替属性覆盖。

## 正式写入入口与失败语义

正式产品注册来自
[`configure_product_session`](../../app/cell_editor/src/session_api.rs)。GUI 与独立 CLI 共用这张表，
不是分别发现一套领域能力。领域编辑进入 `ProjectCommand::ApplySemanticAction`；
`behavior.extract_shared` 必须进入 `ExtractDomainArtifact`，一次创建 Library 并更新原 owning
宿主。`behavior.function_extract` 则是在同一 owner 内提取图/函数的语义动作，不是双资源提取。

25 个正式 ProjectCommand 按以下边界逐项登记，机器 JSON 同时保留独立 variant 列表：

| 边界 | 完整 variant 集合 | 所有者、effect 与验证闭包 | 后续阶段 |
| --- | --- | --- | --- |
| 项目信息 | UpdateProjectSettings、RefreshProjectSettings、SetEntrypoint | Project settings/main，完整 Manifest hash、入口资源类别与来源；同事务更新元数据 | P1 effect；P3 保存；P4 根 |
| 目录与资源结构 | CreateFolder、CreateAsset、RenameEntry、MoveEntries、DuplicateAssets、DeleteEntries、RestoreEntries | Project resource planner；新资源/复制由 owning Adapter 编码和重映射；完整依赖、退休 ID、墓碑和路径约束 | P2 索引；P4 Catalog |
| 导入与正文替换 | ImportResourceGraph、ImportFiles、ReplaceAssetContent | 密封候选图、正式领域 codec、分配身份、Blob role/hash/length、候选全闭包与权限 | P2 候选结构；P4 格式 |
| 领域作品 | ApplySemanticAction、ExtractDomainArtifact | 逐操作 owning Adapter；完整目标身份、原作者基线、来源与影响闭包 | P1/P2 |
| 历史与保存 | CommitWorkingCopy、Undo、Redo、CreateCheckpoint、RestoreCheckpoint、SaveAll、SaveSettings、DiscardAllSessionEdits | Project OperationHistory/FrozenSessionSave；完整历史/保留根、作用域与保存回执；禁止把未发布根偷塞进 durable execute | P3；P4 发布；P5 保留 |
| 外改与关闭 | ReloadExternalChanges、CloseProject | Project lease、外改计划、dirty/recovery/save 确定结果 | P3 生命周期；P4 外改格式 |

`ProjectLifecycleCommand::{Create, Import}` 在 Session 建立前经同一宿主授权的生命周期处理器。
`ProjectResourceOperation` 是 Project 内部可逆变更的 13 个 variant，包含 `SetWorkingCopy`、
`ApplyDomainDelta` 与测试故障 `InjectedFailure`；它们不是外部 Agent 可直接提交的第二套写接口。

以下协议也在清单内，不能因未表现为额外 ProjectCommand variant 而漏掉：

- `accept_session_edit / accept_prepared_session_edit`：原 PR、EditCursor 和作者 revision 绑定的
  会话接受；一条历史事务，不隐式保存。
- `save_all_session_edits_with_history / save_document_session_edits / save_settings_session_edits`：
  冻结同一作者前缀与保存作用域。自动保存 Preserve 与手动 Checkpoint/UndoSave 分开。
- `flush_session_recovery / restore_recovery_segments`：同一 Head/epoch/连续前缀、CRC、历史种子与
  delta/byte patch 校验，完整候选通过后才安装。
- 正式外改 `prepare_external_changes / apply_external_changes`：hash 绑定计划，明确选择
  AcceptExternal、KeepLocal 或 SaveLocalCopy，不能把 watcher 发现当作已修改作品。
- 密封 import graph、资源包 Author/Saved 导出与原子导入：准备不等于接受/发布，未知结果保留
  原 ImportRun/receipt，不能从磁盘 Head 未变推导“未接受”。

所有分类共用失败合同：先验绑定 Principal/权限、Project/Asset/Definition/Graph/Node/Pin 完整身份、
原 PR 与作者游标；错误候选不改已确认正文和历史。No-op 必须由领域严格证明。
已发出的命令继续消费原项目的确定回执；Unknown 只对原请求做查询/恢复，不盲目重放。
Native/Web 同一 Core，尚无能力的 Provider 明确 Unsupported。

## 逐 Adapter schema 集合与 typed 适用性

| 正式 Adapter | 去重操作数 | schema 组成与排除 |
| --- | ---: | --- |
| BlueprintProjectAdapter | 53 | attachment schema，排除 behavior.remove |
| BlueprintLibraryProjectAdapter | 47 | behavior/base + local/type；排除宿主 slot/bind/local-reference 八项，再加三项 Library requirement/host 操作 |
| FunctionPackageProjectAdapter | 0 | 不可变函数包；语义编辑拒绝，来源导入走正式候选图 |
| UiProjectAdapter | 75 | UI 22 项（其中含 extract_shared）与 attachment 合并去重 |
| SceneProjectAdapter | 101 | Scene 47 项与 attachment，含音频和 CameraController 注册 |
| PrefabProjectAdapter | 98 | 同 Scene/attachment；移除 prefab instantiate、main camera/listener 三项后，把 scene 命名空间翻译成 prefab |
| ThreeDResourceAdapter | 7 | PBR parameters/extensions/anisotropy、texture binding add/set/remove、definition |
| ImportRecordAdapter | 0 | 未发布语义 schema，trait 默认 Unsupported；仅允许经已验证 import graph 替换来源记录 |
| RenderRecipeProjectAdapter | 5 | source/environment/camera/settings/definition 动态格式化的 `_set` |
| EffectAdapter | 1 | effect.replace_document |

总计 182 个唯一名称（跨 Adapter 同名只计一次），每项恰好属于一个分类。
正式 schema 存在动态派生：local 从 variable 改名、Prefab 命名空间翻译、RenderRecipe 字段格式化、
Library 过滤、attachment 扩充。检查器不使用 regex 预测这些 Rust 执行结果；P0 完整性需正式
10 Adapter fixture 的 exact set 对照。
fixture 仅把 ImportRecordAdapter 的已知 Unsupported 规范为零操作；FunctionPackage 必须实际
返回成功的空集合，其它异常或 Unsupported 不能被吞掉。

当前 conditional typed 只有明确源接线可支持的子集：

| 操作族 | 当前条件与真实成本 | 完整回退 |
| --- | --- | --- |
| Blueprint move / nodes_move | presentation delta；最多 4096 个完整唯一引用、4 MiB delta、双向 Diff 合计 8 MiB | 错误/预算不适用不能截断批次 |
| organize | AutoArrange/Align/Distribute、无折叠组且 reducer 证明只变位置时转 move delta；准备仍克隆/覆盖/扫描当前图 | 注释、组、路由和其它变化；typed 回执不能证明准备为 O(k) |
| property_set | title/enabled/普通标量 value，以及验证后的 LibraryCall input/parameter/context override；单 delta ≤64 KiB、双向 Diff ≤128 KiB | 动态签名、FormatText 参数数、PrintString 设置、过大节点等 |
| library_error_mode | 有界完整节点/presentation 前后像，真实保留/新增错误和 Flow Pin；相同值严格 no-op | 不支持声明、连接或预算则原 owning 路径处理或拒绝 |
| variable_set / interface_set | 名称/同类型普通标量 default；kind/purity/visibility/ports/引用不变 | 真签名变化；有 Function graph 的 interface 当前也完整回退 |
| Inline owning host | UI/Scene/Prefab 保留完整 shell、slot/binding/resource refs；冷打开完整 owning 验证 | Shared、宿主/结构变化；UI 含 Plot 目前只让 move/organize 子集走 typed |
| UI/Scene/Material/Recipe 属性本体 | 当前走完整 byte Adapter；UI setter 无变化可在完整验证后 byte-equality no-op | 不能把宿主内 Blueprint typed 能力误称宿主自身属性增量 |

源码比旧指南更完整的覆盖（LibraryCall override/context/error mode）已同步
[增量指南](../../project/docs/session-incremental-authoring.md)。仍未实施的 P1/P2 设计没有写成现有能力。

## 高频属性字段族与影响闭包

下表与 JSON 的 `property_families` 一一对应。这里的影响闭包表示必须证明/维护的真实关系，
不声称这些关系目前都已有局部索引。P1.1–1.4 的必交范围是现有合法规模下 UI 普通属性、
嵌入 Blueprint 和 Plot 安全子集；P2 接结构与持久集合。Scene 扩展保留清楚的阶段归属，不暗中
扩成 P1 全领域重写。

| 字段族 / 同一正式入口 | owning validator 与完整字段域 | 影响闭包类与现行表示 | P1 必交 | P2 结构/索引 |
| --- | --- | --- | --- | --- |
| UI name / property_set、properties_set | LayoutPropertyDelta；完整键 name，唯一名与宿主关系校验 | 节点 + 名称索引/实际绑定使用；完整 byte | typed overlay、正反 effect、精确旧值；属性→move→属性不退冷 | 持久名称索引/UI 树 |
| UI text / 同上 | 完整键 text；registry build；MathFormula 共享有界 parser | 文本/字体/测量/布局依赖；完整 byte | typed 字段和小回执，非法公式原子拒绝 | 可见测量与依赖索引 |
| UI visible/enabled / 同上 | visible 为 Bool；attribute.enabled/disabled 为实际 tag 注册的 Text/Null | 节点/子树显隐、hit/focus/layout；完整 byte | 字段 overlay 与完整局部 effect；不混淆作者值和运行事件值 | 祖先/子树索引 |
| UI geometry / layout_set | ui.slot 或 ui.edits 的完整 StoredSlot；LayoutIndex、parent/slot 类别 | 放置/大小/对齐/margin 与父布局；完整 byte | 同父/同布局类别安全字段与原子 batch，显式旧值 | reparent/reorder、子树与空间索引 |
| UI style / generic setters | 每 tag supported_style_fields，Text/Null；token/range/颜色/字体由同 registry 校验 | paint 或 measure/layout 闭包按实际字段区分；完整 byte；arbitrary style/stylesheet 禁止 | 列出的普通 style 标量 overlay/effect，不放松 token/公式约束 | 持久样式/测量关系 |
| UI widget value / generic setters | descriptor.properties + supported_style_fields 的 allowlist，排除 bypass/bind/on-/command | 控件值及直接依赖；完整 byte | 冻结正式 registry 支持的 scalar 子集与明确 fallback 原因 | 复杂集合/shape 值与持久索引 |
| Plot 轴/视图参数 / generic setters | x-min/x-max/y-min/y-max；pan-axes/zoom-axes/tick-placement/equal-units；finite/有序/span 原子检查 | Plot 轴/呈现，不改 callable 签名；完整 byte | owning root 的数值/几何安全子集；保留来源签名证明 | 持久 Plot/series 空间索引 |
| Plot function binding / plot_curve_set、remove | 完整 ui.curve DTO / ui.series ID，参数映射、function/export/ports/types | Plot→函数/默认值/资源依赖；完整 byte | root 保留 binding/来源索引，证明无关普通字段不影响它；不能含 Plot 就一概退冷 | binding/signature 变更 delta 与逆向使用索引 |
| Blueprint scalar/title/enabled / property_set | title/enabled/value；真实 node template/type、完整 host identity | 节点/Pin family；conditional typed | 去全文回执和 Inspector 重验；安全 Plot 关系证明与明确 fallback | 持久 node/pin table、其余属性 |
| LibraryCall override/context/error mode | library_input/parameter/context、error_mode；声明和 owner-local context 守卫 | 一节点 property/context；error 模式影响真实 Pin/连接；conditional typed/no-op | 保住现有 typed/no-op、有限回执和完整 Animator context 身份 | import/callsite/signature 索引与 create/rebind |
| Blueprint member/signature | 名称/同类型 default 与 ports/kind/purity/visibility、imports/types 分开 | 字段级 vs entry/Return/callsite/Plot 真实使用闭包 | 普通名称/default 与不可变声明 lease；Function graph fallback 显式可见 | 真签名变更完整真实使用方验证或预算拒绝 |
| Scene/Prefab scalar | TRS 10 项、name/active；Animator autoplay/speed；Camera field_of_view/near/far；完整 Camera/Light/Audio/Controller DTO | entity/component 与世界变换/渲染/音频/主组件引用；完整 byte | 共享 root/effect/materialize 合同与明确 fallback；P1 不承诺全面 Scene typed 实现 | 持久 entity/component 表、标量与必要关系闭包 |

`parameter_domains` 还完整登记 Blueprint property_set 的 23 个 allowed property 名称、
OrganizationOperation 的 11 个 variant 与 Scene generic property reducer 的完整 match。
UI attribute 的全量字段以实际 `cell_ui_eui::author_registry()` 的每 tag descriptor/style allowlist
生成；不是从示例控件拼一个自称完整的固定列表。独立 QA fixture 已实际导出 77 个 tag、
1088 个 tag/字段对，`ui_registry_snapshot.by_tag` 保存每 tag 的全部 author/attribute 字段名，
完整属性合同的规范 JSON 摘要也被固定。原始含类型、范围和说明的导出为
`/Volumes/App/codex/cell-large-document-p0/formal-ui-property-fields.json`。
该数量是 Registry 可发现字段，不等于每个 tag 都是 Palette 入口或每实例都允许所有字段。
按 tag 的 `ui.allowed_properties` 是调用者选字段的来源。新增自定义 tag/动态 registry 扩展必须重跑该导出，
不能把本次快照当永远完整的全局枚举。

## 格式消费者与 P4 改造边界

P4 不能只改 `.eui/.bp` 解码器。下表覆盖直接 Content、Blob、Catalog、Session、作者读取与运行
发布链；完整逐文件/锚点与验证点保存在 consumers.json。平台栏是架构入口，不代表实际运行通过。

| 边界 | 正式消费者 / 当前读取权威 | 新格式必须保持或改造 |
| --- | --- | --- |
| 物理布局与 db | ProjectLayout、ResourceRepository、AuthorizedResourceRepository、Native file-manager checked_path；Manifest/Content/Catalog/AssetRevision/BlobReference | capability/root gate、分页 Catalog、exact content role/hash/len；先拒绝不支持版本再 writable open；Finder 定位需明确物理投影或 Unsupported |
| 原子发布与打开 | ProjectPublisher、staging::commit_resource_state_with_session、ProjectResourceSession、Native read_open_image、WebProjectSession、RemoteProjectSession | Head CAS、新旧 root 原子可辨、session/history 根与首次保存 Undo 的 Content 像；Native 文件准入，Web lease/generation，Remote capability/Unsupported |
| 作者正文与查询 | ProjectDocumentBytes、ProjectDomainWorkingState、read_author_document、read_document_image_with_context、query_domain/projected/saved | P1 显式有预算物化/lease；P4 root 读取；Author/Saved 与作者 revision/AssetRevision 不混用 |
| 资产与目录投影 | ProjectAssetQuery、Explorer/browser projections、current_catalog | 真正分页 Catalog；先完整授权关系再 scope/page，外部查询不能回退可信全目录 |
| 资源与 Saved 冻结 | saved_publication_snapshot/read_resource_blob/read_saved_publication_blob、ProjectResourceReadPort、ResourceReadPort | root/chunk 在 exact read port 后解析；每个完整身份/role/ACL/Head/digest 仍核；cache 不授权限 |
| owning codecs | 10 个正式 Adapter 的 validate/query/import/package/duplicate/extraction | 新文档根与显式完整 JSON 导入/导出；不能让 generic wrapper 替代 UI/Scene 宿主验证 |
| 保存、历史、恢复 | FrozenSessionSave、OperationHistory、ResourceOperation、RecoveryFrame/restore segments | P3 Entry/HistoryRoot/seed refs；P4 文档/目录根；Preserve/UndoSave、save tail、Unknown reconciliation 不变 |
| 保留与临时根 | project_retention_report、save-flight、Undo/Redo/checkpoint/recovery/import roots | P5 增加所有文档块/目录页与活跃读者 lease；未完整枚举前不启用真正删除 |
| Native/Web 外改 | DesktopProjectWatcher、ExternalChangePlan、ScanCache；WebProjectGenerationChannel | 明确完整 JSON 外改导入和生成 Content 投影含义；块不能被当成独立作者改动；原 hash/dirty conflict 处理 |
| 整项目/多资源导入 | project_import_includes_path、Lifecycle Import、ImportRun/ImportCandidateGraph | 显式 capability/完整根闭包、安全路径和预算；密封暂存是 Unknown 结果的保留根 |
| .cellpack | export_resource_package/export_saved_resource_package + prepared import；SourceEvidence | package codec/version 与 exact pins/Blob roles；Author/Saved 来源明确，元数据来源原合同不变 |
| GUI / CLI / Agent | ProjectController、EditorDocuments/Inspector、CLI local query 与 automation author/import/package | P1 小回执/字段切片；P4 读取/协议 capability；保留共享 Command，不添加 GUI 私有作者写路 |
| 预览与发布编译 | publish::input resolve_main/asset FrozenRunInput、compile::prepare_run、catalog_from_frozen | 冻结 exact 依赖闭包，作者 JSON 显式物化后交原纯编译器；不创建另一套作者运行时 |
| Saved 发行包 | publish::build 与 legacy_release publish_saved_main、PublicationSourceEvidence | 已保存根、交付前 Head/ACL/库存复核；`.cellapp` 格式版本独立于作者内部格式 |
| Player 与运行资源 | RuntimeDescriptor/ApplicationRun、ReleaseReader、资源 runtime_source/scene_release | 消费冻结运行格式，不能打开 dirty author/读最新 Content；项目分块与发行资源分块 schema 独立 |
| Storage | AsyncStorage、DesktopFsStorage、WebStorage/WebHybridStorage | 只提供字节/range/原子替换；不引入领域规则或 Native/Web 平行作品权威 |

导入边界还逐入口登记了 `StaticGltfImport`/glTF/GLB、`ProjectHdrTextureImport`、Effect candidate、
函数包 retained prepare，以及图片、音频、高斯原始文件的 `ImportFiles` 正式接线。
P4 对结构作者正文生成新 root，对原始图片/音频/Gaussian/函数包 Blob 保持实际 role 和原始字节；
不能把所有导入一律当成新文档根，或假定没有 owning schema 的二进制也要进正文 decoder。

本清单没有未知的关键生产入口类别；仍明确保留三项覆盖界限：

1. 未把所有 Arena/examples/脚本、每个 transitive callsite 都列成行；P4 格式开启前必须做整库重扫，
   新的直接读取者与外部客户端不能靠“未在 P0 清单”免责。
2. 动态 widget allowlist 需要正式 Registry 导出与运行时 schema 对照；源 hash/锚点检查不执行 Rust，
   不证明身份/权限或性能正确。
3. Native/Web/Remote 的编译、测试、真实窗口/浏览器、导入/保存重开和发行运行各有独立门；
   本静态清单没有把它们记成通过。

## 机器检查与维护配方

只读源码登记检查：

```bash
python3 scripts/check_large_document_inventory.py
```

正式 Adapter 运行时 fixture 输出后追加精确对照：

```bash
python3 scripts/check_large_document_inventory.py \
  --runtime-schema /Volumes/App/codex/cell-large-document-p0/formal-operation-schemas.json \
  --runtime-ui-properties /Volumes/App/codex/cell-large-document-p0/formal-ui-property-fields.json
```

`--runtime-schema` 接受 `AdapterType -> sorted operation names` 的 JSON 或带
`adapter_operations` 的等价 envelope。运行 fixture 的准确命令、环境、原始输出路径与结果由
独立 QA 记录；上面是本轮实际输出路径。未给运行时 JSON 时检查器明确输出
`runtime exact set NOT checked`，不能当作 P0 完整性已通过。

维护时先审查 schema/dispatcher、字段 allowlist、owning validator 与实际格式消费者变化，
更新逐操作/字段族/闭包/阶段分类，再重跑正式 fixture，最后更新源指纹。
检查器故意不自动接受新 hash，也不从字符串匹配臆测完整 Rust schema。
JSON 与文档变更执行 check_docs、diff --check；本轮诊断产品代码的构建/测试/运行/视觉结果由
主代理与独立 QA 的阶段记录报告。

本轮独立 QA 的两个正式 fixture 测试已通过，运行结果为 10 Adapter / 182 唯一操作精确相等，
77 tag 的 1088 个字段对及完整属性合同摘要精确相等；原始日志为
`/Volumes/App/codex/cell-large-document-p0/logs/inventory-runtime-exact-check.log`。
检查器在隔离副本上的分类漏操作、伪造源码锚点、源指纹漂移三个负例也都明确拒绝，证据为
`/Volumes/App/codex/cell-large-document-p0/inventory-negative-results.json`。
`check_docs`（884 Markdown）与 `git diff --check` 通过。上述结论仅关闭本清单的集合、字段与登记门，
实际 GUI/Command 等价、保存恢复、Native/Web 和性能门仍以各阶段实际证据判定。
