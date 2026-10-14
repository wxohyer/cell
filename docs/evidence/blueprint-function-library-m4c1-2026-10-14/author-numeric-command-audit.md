# M4C 作者 numeric：Command 候选接纳审计

2026-10-14，只读检查 `/Volumes/App/worktrees/09ff/Cell` 当前工作树（HEAD `d5d42afd03b013364614c153cf96de14aa63f6fd`，包含正在进行的 M4B/M4C 未提交更改）。本次不修改源码、不执行 Cargo、不提交。下列行号为审计快照，父代理持续编辑可能使其移动；函数/operation 名称是定位锚点。

## 结论

把 `Definition.normalize_author_value` 放在每条 operation 的“新 AuthorValue 已解析/类型已决定、尚未写入 candidate”之间。变量、local、inline slot、Shared slot、选择 Shared source 的批量 initial values、UI public constructor literal 都有独立写点。不能只在 Widget 中归一，也不能在 shared snapshot/validate/save 时遍历改写整份 Definition。现有最终 pure Definition/Slot 验证继续负责统一不变量；新值的 canonical 持久形式由 Command 候选接纳负责。

## 1. 已定位的写点与最窄接入

| 正式入口 | 当前行为 | 最窄接入点 |
| --- | --- | --- |
| `editor/blueprint/src/behavior.rs`，`apply_content_request`，`behavior.variable_create`，审计约2916–2932 | parse `behavior.value`；缺失调用仅按 PinType 的 `default_value(ty)`；直接push VariableDeclaration | 决定ty后，显式值先normalize；缺失值调用带Definition的合法 suggested/default builder（Named不能退None）；得到合法canonical候选后才push |
| 同函数 `behavior.variable_set`，约2980–3035 | 取before/next_type；parse或convert_author_default；仅validate_type；写type/default，必要时转换slot override | 候选 `next_default` 在插入前按真实Definition+next_type normalize。仅当value提供或type发生变化时归一该候选；只改name且type/value均未提供时原default直接保留。若type变化且有该变量slot override，只转换+归一这一项，不能扫整个slot |
| 同函数 `behavior.slot_initial_set`，约2965–2971 | 根据VariableId直接insert parse_author_value；最终slot validator再查变量 | 先查真实variable以取得data_type，再parse+normalize新值，最后insert。`remove`只删override，不生成0/新default |
| `editor/blueprint/src/local_authoring.rs::apply`，local_create，约180–195 | explicit literal mandatory，parse后push | parse后、push前调用Definition.normalize_author_value(value,ty)。维持“explicit literal default required”；不用fallback填值隐藏缺参 |
| 同函数 local_set，约221–251 | 候选type/default parse或convert，validate_type后写local | 在拿mutable local之前归一新/类型转换后的default；name-only不改原default。成功后现有signature configure与整体validate仍执行 |
| `editor/blueprint/src/attachment_authoring.rs::apply_attachment_request`，Shared `behavior.slot_initial_set`，约818–826 | 从slot path末尾parse VariableId，在candidate.slot直接insert parse值 | 使用 `resolved.definition` 与真实VariableDeclaration确认id/ty；不要用调用者端点Definition或Widget SlotTypes。先normalize新值再insert，最终validate_attachment_content照常 |
| 同文件 `apply_attachment_request_with_sources` 的选源/attach批量 `behavior.initial_values`，约560–617 | 已由完整variable SemanticRef核对 `source.definition.variables`，随后parse直接insert | 现已有 `variable` 与 `source.definition`，正是最窄调用点：normalize parsed row with variable.data_type，然后insert。每行只处理此次提供的值；same-code已有slot未覆盖项只做最终验证 |
| `editor/ui/src/resource_actions.rs::apply_resource_request`，`ui.constructor_property_set`，约99–116 | 从ui.value反序列化UiConstructorProperty，检查export/完整Ref后直接instance.properties.insert | 在insert前对这一property.value归一，必须有实际/随后核实的signature类型合同；Null reset只移除override。详见第3节来源路由 |

所有上述 mutation 已位于外层 candidate clone / Project prepare路径内，失败应维持原正文、slot、历史。不要在解析通用 `parse_author_value` 时就按数值规则归一：它只知道字面形状，不知道 owning Definition/PinType/成员numeric。

`AuthorValue::Binding` 的顶层例外保持现有规则；normalize helper不能把Binding解析为数值或把任意nested Binding接纳。Named/LibraryType/ImportedLibraryType必须沿 `type_declaration` / `qualify_child` 完整地址查合同。

## 2. 增量路径与已应用 Diff 投影

`editor/blueprint/src/incremental_adapter.rs::Working::prepare_member` 约1218–1288另有 `behavior.variable_set`快路径。它接受same-type primitive default；changed compound/default discriminant变化返回None走完整路径。这里没有成员numeric，因为变量本身裸scalar目前不携带该合同；库numeric包在nominal value里，现compound正好回落full handler。因此最窄策略是保留此拒绝/回落边界，不为M4C扩大增量支持。

若父实现让nominal compound进入增量路径，则prepare_member必须取得完整Definition类型表并调用同normalize；`apply_member`约1050–1120和UI/Scene的`blueprint_incremental.rs` apply delta都必须校验canonical和合同，不能只validate_type。更安全的本轮选择是继续compound回落正式完整Command；必要时加显式条件拒绝类型表合同需新normalization的delta。

`editor/ui/src/blueprint_incremental.rs:225–243`及Scene同模块约223–241明确拒Binding/Array/Struct/Enum增量default、仅scalar validate_type。不要误认为这些模块是第二套compound编辑入口。`app/cell_editor/src/project_controller/blueprint_author.rs`约2088–2135从已Applied semantic Diff更新author投影，是显示同步，不是新的作者授权入口；不可在这里再归一出与已Applied正文不同的值。它必须使用Command产生的canonical Diff值。

变量name-only、node move、连线、类型name-only等普通操作不能因全局normalize触发额外value Diff。最终完整snapshot校验可扫描现有值以检验不变量，但校验应只读。

## 3. public literal的真实来源与Command位置

当前实际持久constructor literal入口在UI：`UiConstructorProperty { signature, value }`。没有找到Scene资源constructor property的同等AuthorValue写点；不能凭Prefab名字推定它存在。

`editor/ui/src/resource_relations.rs`约320–397已经从授权descriptor解析实际endpoint/Shared definition，检查Property可写、实际export、完整Project/DeclarationSource、真实signature==缓存signature，再调用 `def.validate_author_value(property.value, export.inputs[0].data_type)`。这是必须保留的信任门。cached signature有纯类型闭包、能支持候选值转换，但不自行成为trusted source。

当前 `UiProjectAdapter::apply_action_with_sources`（`editor/ui/src/project_adapter.rs:304–317`）仅对behavior/blueprint操作把descriptors传入，constructor操作回落 `apply_action`，最终 `layout_adapter::apply` → `resource_actions::apply_resource_request` 没有sources参数。要直接使用已核实的实际Definition进行normalize，最窄调整是给 `ui.constructor_property_set`增加source-aware Command分支：

1. 在该分支解析candidate property/ref/resource并保持既有identity检查；
2. 提取/复用resource_relations现有endpoint与Shared resolver，返回实际Definition/export/type（或封装 `normalize_constructor_property_with_sources`）；
3. 使用真实Definition的normalize helper只改本次property.value；
4. 继续既有layout validation、完整关系校验、Diff和encode流程。

不能在只读 `validate_relations` 中偷偷改已编码bytes；不能让GUI绕过此路由直接改property。若采用先按候选signature闭包纯归一、后由实际relation完整比对的设计，必须明确它只是candidate conversion，任何cached signature不匹配/缺source仍整条Command拒绝，不获得运行Source。直接用actualDef路径更易保证与slot/variable helper一致，但source descriptor准备时序需沿Project当前relation requirements复核。

`frontend/blueprint/src/slot_inspector.rs::SlotTypes::from_public_signature`只是Inspector Draft/展示投影。`editor/blueprint/src/public_interface.rs::remap_public_value/remap_public_literal_value`和`remap_imported_literal`负责复制身份，不是编辑接纳；它们应保留已经canonical值，不在复制时改变数值。

## 4. 本地类型编辑会丢失numeric的实际位置

`editor/blueprint/src/type_authoring.rs::apply`：

- Array分支审计约256无条件 `element_numeric: None`。编辑同一Array名字或max_items即可抹掉既有Some。
- Struct分支审计约317无条件 `numeric: None`。完整旧FieldRef只用来保FieldId，却在重建StructFieldDeclaration时丢metadata。仅rename字段或reorder也会变成None。
- Schema目前只允许 `behavior.name/type/field`，没有numeric编辑参数；Array也没有element_numeric参数。因此GUI/Headless目前无法把Some再次表达回来。

前端 `frontend/blueprint/src/author_members.rs`约1092–1110加载Array只取element/max_items，RowDraft只保存name/ty/reference；约1991–2010发type_set也不携带numeric。不能仅修改前端并期待所有Command使用者保留Some。

本轮最窄保护规则：既有type_set同kind Array且element不变时clone old.element_numeric；Struct既有完整FieldRef匹配、data_type不变时clone该old.numeric。改name、capacity、成员次序均保Some。new field/new array可None。类型变化与Some不兼容时明确NeedsRebind/拒绝；如果没有正式显式numeric清除/替换意图，不可默默清None。由完整FieldRef决定旧metadata归属，禁止按新name或位置借用其它字段numeric。

如果需要开放本地numeric作者编辑，扩展Project schema/strict argument parsing，让Headless与GUI均能显式设/清合同；省略参数=保原值，显式清除有独立明确动作或Null reset policy。Library类型仍只读，不允许type_set编辑库声明。

type_set改合同影响已有defaults/slots时，最后纯validate按候选types检查并拒绝不合法现有正文，不应全库normalize将用户已有值偷偷变更。本轮没有显式default迁移意图时，保留现“NeedsRebind”边界。

## 5. 默认建议值、Draft和保存重开

前端 `slot_inspector.rs::default_value_bounded` 的Record递归分支要把field.numeric传给叶子建议；Array初值空不受element_numeric影响，但“新增元素”约837的default_value必须同时读取element_numeric。只改Record初值会漏Array add。变量/local form通过 `author_members.rs::current_default/default_types`（约822–845及type切换约1697）调用相同Slot default builder，继承合法建议值；Widget文本parse也要用同合同做即时错误反馈，但最终接纳仍在Command。

建议值0合法才选0；范围排除0选经同normalize确认合法的近0边界；Number32要处理区间无binary32可表示值。失败保未完成Draft，禁止提交非法0，不主动改作者历史。连接值非法不回退default；reset删除override而非填0。

现共享不变量入口已存在：

- `blueprint_definition::BlueprintDefinition::validate` 在behavior.rs约295/313分别调用local/variable `validate_author_value`；
- `validate_behavior_slot`约614对每项initial value按真实variable.ty调用同validator；
- `attachment_authoring::validate_attachment_content`解析实际Inline/Shared Definition，再 `validate_resolved` 和 `validate_behavior_parts`；
- UI public constructor关系检查沿actual Definition调用同validator。

这些保存/重开入口只读消费numeric；Command新写值持久化canonical f32/-0。当前 `validate_author_value` 中 `numeric.normalize(...)`结果被丢弃，说明“通过validation”不会自动使持久值canonical，不能用它替代写点normalize。若设计要求Some numeric的持久值必须本身canonical，需要额外明确bits级canonical检查（-0不能用PartialEq），并确保所有新写点先normalize；不要在读取/保存时为了通过检查自动改写正文。普通numeric=None旧Definition继续原字节/行为。

## 6. 最小回归门（未运行）

1. 同Record(u8 min1/f32)值分别经variable_create/set、local_create/set、inline slot set、Shared slot set、attach-source initial row，结果persisted numeric bits一致。f32边界溢出/rounding跨min-max/u8越界时Command原子拒绝，正文/history/已有slot不变。
2. primitive快速变量修改仍可增量；nominal修改回落full且canonical Diff与完整路径一致。rename-only、move、未改变type的name-only不改任何default/slot。
3. actual public Property constructor samecontract归一成功；cached numeric/source/DeclarationSource不符或缺descriptor拒绝，Null reset只删项；GUI/Headless相同Command后保存退出冷重开仍同bits/值。
4. 本地Array name/capacity编辑、Struct field rename/reorder均保Some metadata；相同完整FieldRef换不兼容data_type拒绝，newField保持None；外部Library类型只读。
5. Record min>0生成合法建议；Array add element同规则；不可表示Number32区间保Draft不确认；取消无历史，确认一次transaction。
6. numeric=None旧Definition golden不变，保存/重开与Command同validation，不借全局normalize改无关旧值。

以上为源码审计和实施建议，尚无测试、Native/Web运行或GUI验收证据。
