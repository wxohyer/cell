# M4D4C public UI constructor：正式命令准备与 GUI 验收配方

日期：2026-10-15。只读代码基线：`9dbdc9d584386bd74830e20d977b963b2058289a`，分支 `codex/blueprint-function-library`；工作区仍有 Root 的 M5 未提交修改。首轮为只读配方审计；随后 Root 明确授权新增指定 QA child/parent，本代理已通过当前 Native Session 正式 Bridge/Project Commands 完成准备并 Save。没有修改源码/仓库文档，没有 Cargo，没有控制 GUI，没有直接创建或改写作者文件。以下配方与末尾真实准备回执仍不代表已经完成 GUI 验收。

## 最短可用方案

在同一工程新建两个独立 UI：`CtorTemplate`（子资源）和 `CtorHost`（父资源）。子资源通过真实已导入的 `author_demo` 目录项获取库类型，正式声明 `CtorSettings`（Settings Record，含 f32/Enum/String/Color/Vector）及可选 `CtorSamples`（List<Record>）公开读写 Property。父 UI 正式引用子资源，Root 在真实“UI 资源组合”面板编辑 constructor override，确认一次、取消零次、Undo/Redo、保存冷重开。全部作者写入走同一运行窗口的 ProjectSession / prepare / apply；不生成一份 `.eui` 正文再导入。

建议使用当前工程已导入的冻结包：package SHA-256 `9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f`，guest SHA-256 `5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22`。此报告只读检查过 `/Volumes/App/codex/cell/blueprint-function-library/m4d/d4b/frozen-release/typed-author.cellfn` 的实际 `nodes.json`；正式请求必须取**当前工程实际 catalog** 的 library/reference/package_source，不能用本地 ZIP 内容替代来源权限或构造 Source。

这条配方不必执行 Wasm。通过 actual catalog 创建 LibraryCall 只是合法导入库声明/类型的窄入口；声明完成后正式删除临时 call，可避免不完整 task 图影响预览。库声明仍被新变量引用，不能删除 import。父资源 constructor 在 child VM 的实际值传递另有自动化门，不能把本次单纯作者/保存验收写成 guest 执行验收。

## 共用 Bridge 执行框架

复用当前有写 grant 的运行实例，不另开 ProjectSession，不重启正在做 QA 的窗口。现有 bridge 通常为 `/Volumes/App/codex/cell/blueprint-function-library/build/debug/cell_editor_bridge`；以 `instances` 核对实际进程与 build 身份，显式 `--instance <启动UUID>`。`state`、当前 catalog、query 返回的 ProjectRevision/DocumentRevision/完整 SemanticRef 才是请求基线。若已换 Session 必须重新 attach，不能复用旧 opaque grant/prepared handle。

带参数的子命令从 stdin 读 JSON。可用已有 QA harness 将 payload/receipt 放本目录；不要把 grant/opaque handle 作为公开证据。每一项写操作严格顺序：

1. `query` 当前拥有者资产；取最新 DocRevision 及完整目标引用。
2. `prepare` 下述 payload；`wait {"operation":"<原prepare操作ID>","timeout_ms":30000}`，读取实际终态及完整 review Diff。
3. 审阅后 `apply {"prepared":"<原opaque prepared>"}`；再 wait 原 apply ID。
4. 只在确定成功后读取新基线；消费/保存回执后 `ack {"operation":"<原操作ID>"}`。Pending/Unknown 不 ack、不重放。
5. 普通作者操作的 `AcceptedInSession` 不等于耐久保存；最后 `save` / `saveall` 走正式保存操作并检查终态。

完整 query 输入：

```json
{"query":{"schema_version":1,"asset":"<实际AssetId>","query":{"scope":null,"kinds":[],"include_descendants":false,"cursor":null,"limit":null}}}
```

完整语义操作的 `prepare` 外壳（后面的各行只替换 target/operation/arguments）：

```json
{"command":{"command":"apply_semantic_action","asset":"<拥有该Definition或Widget的实际AssetId>","request":{"request_id":"semreq:<新UUID>","target":{},"operation":"behavior.ensure","arguments":{},"expected_revision":0,"dry_run":false}},"label":"准备公开构造资源","expected_revision":0}
```

两个 revision 均替换为本次真实值；request 内是 DocumentRevision，外层是 ProjectRevision。`request_id` 使用新 `semreq:UUID`，不是 Bridge operation UUID。不要把 typed AssetId 去前缀后拿来自己拼 SemanticRef；目标从 query 原样复制。

## A. 正式创建子 UI 和实际类型闭包

### A1. 新建独立子资源

对当前 ProjectRevision 执行 `prepare`：

```json
{"command":{"command":"create_asset","parent":{"entry":"project","id":"<当前ProjectId>"},"name":"CtorTemplate","kind":{"custom":"ui"}},"label":"创建公开构造子UI","expected_revision":0}
```

完成 apply 后，从 actual catalog 取得新 AssetId（由 adapter 创建当前 UI baseline，根为 OverlayPanel）。不要自行加文件、写 JSON/XML 或猜扩展名。

对该 UI query 出来的 `behavior.owner` 执行 `behavior.ensure`，arguments `{}`。成功后 fresh query：记录 `blueprint.definition` 引用、`blueprint.main_event_graph` 的 Reference、实际 DefinitionId。`fresh_author_behavior()` 已正式创建 main graph，不需要另造图。

### A2. 从 actual package catalog 创建临时合法 LibraryCall

`function-package-catalog` 输入：

```json
{"project":"<当前ProjectId>","expected_revision":0}
```

CLI实际返回 `packages:[{descriptor,name,source}]`，不是直接返回 `LibraryCatalogEntry`。选择 actual package descriptor（确认package_digest=9155和module_sha=5ba35），在其 modules[].entries 找function_id=author_demo；依照正式 `FunctionPackageDocument::catalog_entries()` 的只读投影生成下述 reference候选：identity.library={descriptor.library 的id/namespace/version}，identity.function_id/contract_version/contract_digest复制entry；implementation={kind:"wasm",package_digest:descriptor.package_digest,module_digest:module.sha256,entry_key:entry.entry_key,abi_version:module.abi_version,profile:module.profile}。library=descriptor.library，package_source=package.source。该投影不新增身份、不计算伪digest；正式reducer仍重验actual来源。对上一步返回的 main graph Reference：

```text
operation: blueprint.library_call_create
arguments:
  blueprint.library_spec  = T(JSON.stringify(entry.library))
  blueprint.callable_ref  = T(JSON.stringify(entry.reference))
  blueprint.package_source = T(JSON.stringify(entry.package_source))
  blueprint.position_x = N(240)
  blueprint.position_y = N(120)
```

`T`/`N` 是下面 helper 定义的真实 SemanticValue。三个 JSON 只作为候选元数据；正式 source-aware reducer 仍以当前授权 descriptor 检查来源，不因传了字符串而授信。成功后 query actual `blueprint.library_import`：`behavior.declaration` 是 JSON Text，解析出实际 import ID；同时记录新 call 的完整 NodeRef。

### A3. 从 actual callable defaults 生成变量请求，保留所有 stable IDs

这里用 Python helper 只构造**请求参数**，不生成作者正文。把 actual catalog entry 的 `library` 解码为 `library`，把上一步实际 import ID 赋 `import_id`。`fn = next(f for f in library['functions'] if f['id']=='author_demo')`。实际导入值若 `entry.library` 已是对象，直接使用；不要重复 JSON decode。

```python
import json, uuid

def T(x): return {'kind':'text','value':x}
def N(x): return {'kind':'number','value':x}
def I(x): return {'kind':'integer','value':int(x)}
def O(x): return {'kind':'object','value':x}
def L(x): return {'kind':'list','value':x}
def R(x): return {'kind':'reference','value':x}
NULL = {'kind':'null'}

def pin_semantic(x):
    if isinstance(x, str): return T(x)
    if isinstance(x, dict):
        return O({'behavior.'+k:pin_semantic(v) for k,v in x.items()})
    raise ValueError('unexpected PinType encoding')

def qualify_pin(x):
    if isinstance(x,dict) and set(x)=={'named_type'}:
        return {'library_type':{'import':import_id,'type_id':x['named_type']}}
    raise ValueError('expected actual library-local Named type')

def author_semantic(x):
    kind=x['kind']; value=x.get('value')
    if kind=='number': v=N(value)
    elif kind=='integer': v=I(value)  # exact decimal string -> i64, never JS Number
    elif kind=='boolean': v={'kind':'bool','value':value}
    elif kind in ('string','text','name'): v=T(value)
    elif kind in ('color','vector'): v=L([N(n) for n in value])
    elif kind=='none': v=NULL
    elif kind=='struct':
        v=O({'behavior.type':pin_semantic(qualify_pin(value['ty'])),
             'behavior.fields':L([O({'behavior.id':T(k),
                                    'behavior.value':author_semantic(a)})
                                  for k,a in sorted(value['fields'].items())])})
    elif kind=='array':
        v=O({'behavior.type':pin_semantic(qualify_pin(value['ty'])),
             'behavior.items':L([author_semantic(a) for a in value['items']])})
    elif kind=='enum':
        v=O({'behavior.type':pin_semantic(qualify_pin(value['ty'])),
             'behavior.variant':T(value['variant'])})
    else: raise ValueError('not a persistent supported literal: '+kind)
    return O({'behavior.kind':T(kind),'behavior.value':v})

def variable_arguments(display_name, port):
    vt=port['value_type']
    assert vt['kind']=='named'
    return {'behavior.name':T(display_name),
            'behavior.type':pin_semantic(qualify_pin({'named_type':vt['type_id']})),
            'behavior.value':author_semantic(port['default'])}

settings=next(p for p in fn['parameters'] if p['key']=='settings')
samples=next(p for p in fn['inputs'] if p['key']=='samples')
settings_args=variable_arguments('CtorSettings',settings)
samples_args=variable_arguments('CtorSamples',samples)
# For each command: copy CURRENT DefinitionRef and revisions; never batch stale revisions.
# Emit json.dumps(..., ensure_ascii=False, allow_nan=False) to a Q request payload.
```

对实际子 DefinitionRef 先后执行 `behavior.variable_create`，arguments 分别为 `settings_args` 与可选 `samples_args`。这不是定义一套 SDK 值协议：恰是 `behavior::author_value_semantic()` 的现成投影。Record 的字段必须用 `{behavior.id, behavior.value}` 列表，不能直接将 `bpfield:*` 当 SemanticName key。每个嵌套 Struct/Array/Enum 都须重 qualify；只改最外层会失败。

9155 包的核对点（只用于确认选对实际包）：Settings `bptype:f771ac94-f2b5-5bde-b5fa-5cdebfcc9e17`；Samples `bptype:6cd873a5-557c-58b4-a8f6-4ac6f44e65e8`；State `bptype:17498b8c-ce0f-50d4-97e3-f813fec06719`。Settings 默认五字段为 scale=1、caption=“复合默认值”、offset=[0,0.5,0]、accent=[0.25,0,1.5,1]、mode=实际Ready variant；Samples 默认1条 Sample。所有 FieldId、VariantId 和实际默认均取目录，禁止按此文本重建身份。

### A4. 声明 public 读写 Property，移除临时图节点

fresh query 找到刚创建的实际 `blueprint.variable` Ref。对实际子 DefinitionRef：

```text
operation: behavior.interface_create
arguments:
  behavior.name = T("CtorSettings")
  behavior.kind = T("property")
  behavior.mode = T("read_write")
  behavior.visibility = T("public")
  behavior.variable = R(<CtorSettings actual variableRef>)
```

可选对 Samples 再做一次，名称 `CtorSamples`，变量引用取实际对应值。**省略** `behavior.inputs`/`behavior.outputs`，由正式 reducer 根据已绑定变量类型分配不同稳定 PortId。不要自行发明 public_signature/required_types/declaration_source。

成功后 query 应显示 actual `behavior.public_signature`（有真实 source/required_types，非 public_reason 错误）。对子图临时 call 的 actual NodeRef 执行 `blueprint.node_delete`，arguments `{}`。再次 query 确认无 call 且 import/variables/interfaces 均仍存在。该删除路径删除图节点而不删被变量引用的 library_import；若实际新版本拒绝，应保留原错误并报告，不改正文绕过。

`save` 输入 `{"asset":"<子UI AssetId>","expected_revision":<当前ProjectRevision>}`；读确定完成终态，保存独立前后 query。子保存成功后再创建引用，可减少 pending child source 干扰。

## B. 正式创建父 UI 实例

用 A1 的 create_asset 外壳创建 `CtorHost`。fresh query 取得**实际 root ui.widget Reference**。对 root 执行：

```json
{"operation":"ui.resource_instance_create","target":"<此处替换为完整root Ref对象>","arguments":{"ui.resource":{"kind":"object","value":{"ui.asset":{"kind":"text","value":"<子UI typed AssetId>"},"ui.pinned_revision":{"kind":"null"},"ui.expected_kind":{"kind":"object","value":{"ui.custom":{"kind":"text","value":"ui"}}}}},"ui.name":{"kind":"text","value":"PublicCtorInstance"}}}
```

将 operation/target/arguments 置入前述正式 prepare 外壳；本片段不是另一个可直接发送的 Request。省略 `ui.slot`，adapter 使用实际 OverlayPanel 默认 slot。public Property refs 与 actual constructor exports 由 query 返回；不要直接改 child 私有 subtree。也可由 Root 在“UI 资源组合”真实资源选择器选择 CtorTemplate 后点击创建，作为额外 GUI create evidence。

正式打开父资源的 `view` 输入：

```json
{"intent":{"intent":"activate_document","asset":"<父UI AssetId>"}}
```

wait 到完成，然后 Root 在层级中选中 PublicCtorInstance，打开活动“UI 资源组合”（activity key `ui-resource-author`，sidebar标题“资源组合”）。不要将 Bridge `preview.perform` 用于作者 Inspector：该 API 是运行态预览，不是公开的作者控件写接口。

## C. Root 实际 GUI 验收与证据

当前面板是现成 SlotInspector：entry 下拉选择 CtorSettings/CtorSamples，path 下拉选择嵌套字段；Record/Array 本身不可输入自由 JSON，Array 通过添加/删除项，Enum 通过 choice，Color/Vector 文本是逗号分隔有限数（分别4个f32、3个f64）。使用真实鼠标/键盘语义并截图。

**无 override 的首屏不是 child 的原声明 default。** `install_ui_constructor_form()` 现使用 `slot_inspector::default_value(types,ty,0)` 生成合法建议；有 override 时才 clone property.value。因此“复合默认值”可能只在 child variable query 中，不能以表单首屏是否显示此字符串判断来源失败。先保存子默认 query 与父空 properties，再记录首屏建议；点击“恢复声明值”是删除 override，运行时回到 child 声明值，不应宣称表单建议等于 child default。

推荐一步组覆盖全部复合能力：

1. 保存父 P0 query（实际 resource_instance.properties 空）、DocRevision/ProjectRevision、可观测 history/cursor。选择 Settings；修改 scale 为 `0.1`、caption 为 `CtorGuiConfirmed`、offset 为 `0.125, 0.5, -2`、accent 为 `0.2, 0, 1.5, 1`，mode 下拉选一个有效 variant。切 path 只是同一 Draft；每个 path 改完不要确认。
2. 输入后 query Pdraft：作者 payload 与 P0 完全相等，revision/history 无变化。点“取消”再 query Pcancel，仍等于 P0。这才是 GUI cancel0。
3. 重复输入 Settings 五项，只点一次该 SlotInspector 的“应用”（普通模式 slot-apply，声明模式文案可能“暂存默认值”）。等真实作者操作终态后 query P1：恰一个父 ResourceInstance constructor Property 写入，子 default 不变，history一次、document revision一次；其 signature 来源保持 actual child/export/library closure。scale 保存为 f32 提升 f64 的 `0.10000000149011612`；Color 0.2同样为约 `0.20000000298023224`；Vector 0.125精确且不走 Number32截断。展示scale可为最短 `0.1`。
4. 可选 Samples：先将1条原建议或新增条目填成有效 Sample（gain `0.1`、count `2`、position `0, 1.25, -2`、color `0.2, 0, 1.5, 1`），添加第二条后确认一次。记录 Array item counts、字段稳定 ID、两个gain canonical。不要把每个path的编辑次数当事务数。
5. Undo 一次恢复确认前，Redo 一次完整恢复已确认值。点“恢复声明值”并确认/等回执后父 override 应删除，子声明仍保留；Undo恢复已确认 override。若只需最小验收，可将 reset列为独立追加门，别漏保存最终期望值。
6. 使用正式 SaveAll，完成后 query已清洁；退出原应用再冷重开同工程，重新选择父instance/面板，query恢复同样完整 signature+AuthorValue，实际 GUI 复显。新Session执行grant需要重新确认不影响作者coldreopen，不能复用旧grant。

冲突保成功修改的最窄可测入口：本文件引用的 App 真实资源表单测试已有同时 resource-name Draft 阻止 constructor确认、取消资源Draft后再确认的路径。Root 可 GUI：保留已成功Settings P1，再制造资源名称Draft，尝试确认另一个constructor Draft，检查P1未丢；取消名称Draft后才重试。真正 revision/source conflict可由第二个正式Command修改同资产形成陈旧基线，必须记录真实rejection，不得直接改文件；无需为最短GUI成功环强行制造来源退休。失败后保留已确认值且Draft可修正，不能称拒绝等于成功。

UI“运行预览正常”只能表明实例能加载。若还要**可见值效果**，需额外用正式行为图命令从 child 的 `ui.mount`（以 owner事件目录实际发现为准）读取真实 CtorSettings变量、StructGet实际caption字段，连接PrintString，或绑定实际Label公开文本目标。模板 kind、symbol ref、field ref、Host operation版本与pin均通过discover查询配置再连接；本只读任务没有准备该附加图，也没有验证caption实际运行效果，不将“写入默认值”自动当成“child VM已消费”证据。

## D. 无窗口同源对照 JSON（不代替 GUI 操作）

GUI最终使用的正是 `ui.constructor_property_set`：target=父实际ResourceInstance WidgetRef；`ui.export`=R(actual child interface fullRef)；`ui.value`=`UiProjectAdapter::constructor_property_value(UiConstructorProperty{signature:actual exported signature,value:AuthorValue})`。该DTO不是 behavior literal。JSON递归字段使用 `ui.` 命名空间；遇 `bpfield:*` 这类非法SemanticName mapkey，必须使用 `ui.map_entries` list，每项 `{ui.key:T(originalKey),ui.value:<recursiveValue>}`，不能把作者字段ID直接拼成 `ui.bpfield:*`。

可用以下现成编码规则生成同源 headless 请求（只用于对照/诊断；不要在GUI前先应用目标值冒充GUI确认）：

```python
import re
# Equivalent to layout_adapter::typed_semantic for this DTO's keys.
def ui_semantic(v):
    if v is None: return NULL
    if isinstance(v,bool): return {'kind':'bool','value':v}
    if isinstance(v,int): return I(v)
    if isinstance(v,float): return N(v)
    if isinstance(v,str): return T(v)
    if isinstance(v,list): return L([ui_semantic(x) for x in v])
    assert isinstance(v,dict)
    # Exact SemanticName predicate is authoritative; these DTO keys are ASCII.
    normal=all(re.fullmatch(r'[a-z][a-z0-9_.-]*','ui.'+k) for k in v)
    if not normal:
        return O({'ui.map_entries':L([O({'ui.key':T(k),'ui.value':ui_semantic(x)})
                                     for k,x in v.items()])})
    return O({'ui.'+k:ui_semantic(x) for k,x in v.items()})
# constructor_args = {'ui.export': R(actual_interface_ref),
#   'ui.value': ui_semantic({'signature':actual_signature,'value':persistent_author_value})}
# reset_args = {'ui.export':R(actual_interface_ref),'ui.value':NULL}
```

签名里的 declarationsource/required_types 必须原样保留 actual查询值，不得复制另一工程/缓存/forwarder的namespace。当前 source-aware setter 会从授权 descriptors 重建actualUI/Inline或Shared Definition、校验cached ABI，再在真实Definition上归一，同保存重开gate保持；报告此处无新的生产实现缺口。

## E. 对应源码与已有证据边界

- `app/cell_editor/docs/automation.md`：Bridge生命周期、正式语义外壳、typed IDs、同Session author/save分离；`docs/function-libraries.md`：真实包目录及执行权限边界。
- `app/cell_editor/src/ui/ui_resource_author.rs:781`：actual exports → SlotTypes → SlotInspector；`:1330`附近：GUI请求解析AuthorValue，wrap实际signature，送同ProjectCommand。
- 同文件 `real_resource_form_stages_slot_name_and_inserts_one_instance_through_project_command`：真实App/EUI意图创建实例、public变量/属性正式设置、Draft不写/冲突保护、确认/重置及Undo/Redo；现成例是普通Number，不能替代此次compound产品窗口验收。
- `editor/blueprint/src/behavior.rs:1732` fresh graph；`:2916` variable create normalize；`interface_parameters()` read_write自动稳定ports；`function_library.rs` source-aware目录创建与闭包引入。
- `editor/ui/src/resource_actions.rs:65` actual constructor set/reset；`resource_relations.rs:244` normalize_constructor_property；`layout_adapter.rs:138` DTO编码（非法mapkey entries处理在 typed_semantic）。
- `editor/ui/tests/constructor_compound_authoring.rs`：真实Session Inline/Shared、持久归一、完整Diff/history/coldreopen、badcachedscope/latemember拒绝、整正文/fragment绕过拒绝。`constructor_forwarded_authoring.rs`：actual forwarding library根；这些是Native/Chrome自动化来源，不是本次产品GUI。
- `frontend/blueprint/src/slot_inspector.rs`：复合path/Array/Enum现成控件、Color/Vector逗号解析及Draft确认；本任务没有新测试或新运行。

建议证据均存 `/Volumes/App/codex/cell/blueprint-function-library/m4d/d4c/`：操作前后真实Bridge receipts、actual catalog选择摘要、child默认/publicsignature、parent P0/Pdraft/Pcancel/P1、GUI五类字段和确认截图、Undo/Redo、SaveAll、关进程与coldreopen后query/GUI。每个阶段记录真实Host/build/Project/Session身份；不能把此配方本身标为验收通过。

## F. 已实际完成的正式准备（Root 后续 GUI 接手点）

Root 后续授权指定的两项 QA 资产已经全部通过当前 Native实例 `8e9d9511-234e-49da-bbe4-b7e0ae03e2ad` / PID78268 / `dev.cell.blueprint.typed.d4c` 的唯一Session正式创建并保存。Project `project:01a13d71-20f4-7551-a426-a76339b9d179`（NativeTypedReleaseQA）。没有调用 view/preview.perform/CUA，没有Cargo或源码修改。

| 项 | 实际结果 |
|---|---|
| 子 UI | `Typed Constructor Component.eui`，`asset:01a13d80-335c-7851-b5bb-d7a1cbc4b381` |
| 子 Definition | `bpdefinition:01a13d81-0680-7483-8e42-a84cba3dda7e` |
| actual library import | `bplibraryimport:01a13d81-ad07-7421-ac70-3d52785aa47f`；actual package source copied catalog |
| Settings public export | `bpexport:01a13d83-5e2f-7b43-b457-6ee9be0c5613`，真实read_write Property/actual stable ports，变量默认保留五字段 |
| Samples public export | `bpexport:01a13d83-6298-78c1-8379-840fd08044bc`，真实read_write Property，默认1条Sample |
| 子保存 | clean，document_revision7，saved `revision:01a13d83-66f9-7173-a63a-b20c62452c9b` |
| 父 UI | `Typed Constructor Host.eui`，`asset:01a13d83-b428-7721-82b1-d5016fdf9ea6` |
| 实例 | PublicCtorInstance，`uinode:01a13d83-b679-7fa3-aaeb-d0a07b58c0e8`，`uiinst:01a13d83-b67a-7d81-93c5-428741529f9f`，指向actual子UI，无override |
| 父保存 | clean，document_revision1，saved `revision:01a13d83-b7cd-7a80-82a3-34a555ce21f8` |
| 最终基线 | ProjectRevision11；author cursor seq12；作者历史14（包括原工程已有历史及各正式操作/save） |
| 范围核对 | 原函数包和原New Blueprint.bp的actual catalog entry逐字段与准备前相等，保存revision未变；没有SetEntrypoint/main请求 |

实际顺序：CreateAsset child → ensure → actual author_demo call → Settings variable → Samples variable → 两个public interfaces → 删除temporarycall（import保留且无fakeDefinition）→ Save child → CreateAsset parent → resource_instance_create → Save parent。最终图没有临时call，父properties为空，留Root真正GUI确认。

完整输入/prepare review/apply/query/save/ack回执在 `formal-preparation/`；汇总、actual defaults/interfaces/source及逐文件SHA-256在 `formal-preparation/preparation-manifest.json`。

准备中保留了真实已知失败：`09-child-ensure-review-wait` revision_conflict（自动保存推进publishedlease）、`23-settings-variable-apply` original author lease changed、`27-samples-review-wait` busy。只在确定失败后重新查询新基线/新request；无Unknown写重放。一次本地review检查过窄（未计两个自动生成interface_ports）停在prepare后，没有apply；后续按真实三个新增节点检查完成。正式元数据和值门未放宽。

### 当前真实阻断，Root须先修复再GUI验收

`40-parent-saved` 全query给 `ui.resource_contract={ui.omitted:true,ui.bytes:62679}`。进一步**完全沿资源表单的相同入口**执行 scoped query（scope=actual instance fullRef、limit1、include_descendants=false），`42-parent-exact-form-contract` 仍返回同一omitted对象，next_cursor=null、PR11/doc1。子root `ui.constructor_exports`也以62532B被裁。该事实来自正式运行会话回执，不是孤立构造器预测。

根因是 `editor/ui/src/project_adapter.rs::bound_ui_query_projections` 对 ui.constructor_exports/ui.resource_contract等属性无条件16KiB裁剪；完整来源感知snapshot已经裁剪后，Project query才按scope筛选，缩小scope无效。`ui_resource_author::consume_ui_resource_read`只寻找contract内的ui.constructor_exports；不会读omitted并恢复，故这两项真实复合接口预计显示“该资源没有可修改的公开构造属性”。本代理没有操作GUI，**尚未目视验证此文案**。只保留一个Property也不能合理证明绕过，且不删除授权创建的Samples来掩盖产品预算缺口。

应由Root修复正式公开查询/表单的完整有界合同读取，再对同一个已保存资产重查。不能绕开ProjectQuery让GUI从作者文件读取、不能用fake signature、不能将预算无界调大。此次代理不改生产实现。

Root接手后：在资源浏览器双击 `Typed Constructor Host.eui`，层级选 `PublicCtorInstance`，打开左活动“UI资源组合”/“资源组合”。修复前先保存当前GUI原始文案与scoped query错误形态；修复后等待actual form读取，entry应有Settings/Samples，按C节完成真正GUI Draft/cancel/confirm+save/coldreopen。CLI准备和当前clean状态均不算GUI作者验收。

## G. 后续授权修复状态

Root在F节真实阻断后授权了窄生产修复。当前源码已保留完整有界constructor合同并对App omitted/畸形显示错误，UI Native8、actualChrome8、Appfocused Native5均通过。完整文件/预算/命令/失败历史/SHA见 `ui-constructor-contract-validation.md` 和同名manifest。F节记录的是修复前原始Native实际观测，原件不重写。尚未重建Native/Web产品bundle或操作已保存QA资产的GUI；Root仍须实际复合编辑与coldreopen，不能将本次代码测试标为产品GUI验收。
