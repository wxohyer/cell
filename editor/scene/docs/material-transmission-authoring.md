# 材质薄片参数作者合同

## 当前能力

`cell_3d::asset::PbrExtensions` 包含 `transmission: PbrTransmission`：唯一当前 profile 为
`PbrTransmissionProfile::ThinSheet`，factor 是默认0、有限 [0,1] 的 f64。中性块省略，
旧 Material 与 ResourceImportDraft canonical bytes 保持；非中性块完整保存 profile/factor。
显式 null、错型、未知 key/profile、重复键和非法数值拒绝，未新增持久 ID 或 schema 代际。
扩展与 transmission 块仅接受对象，不接受位置数组；profile 仅接受字符串，不接受unit enum对象别名。

这是一项作者存储/Command 能力。正 factor 的渲染仍明确 Unsupported；不表示玻璃、介质、
闭合拓扑或 glTF transmission 已执行。factor0 保持既有 opaque。Alpha 继续是覆盖，DS与
roughness/metallic/IOR/specular 仍保存其合法作者值，不在参数确认时隐式调整。

## 一个完整定义与保留字段的旧操作

`MaterialDefinitionEdit::semantic_request` 为 `material.definition_set` 提供完整 base、extensions、
Alpha、double_sided 与至多七个绑定候选。extensions 对象现要求恰好五个命名空间键：
`material.ior/specular_weight/specular_color/transmission/clearcoat`。清漆四字段见
[清漆作者合同](material-clearcoat-authoring.md)；transmission 是恰好
`material.profile/factor` 两键的对象；profile 必须为 Text `thin_sheet`，factor 使用共享严格
数字转换，拒非有限值或不能精确转 f64 的 Integer。完整 Command 输入不采用作者 wire 的
缺字段默认，以防不完整候选丢已确认参数。

旧 `material.pbr_extensions_set` 仍要求恰好三个原键，不接受 transmission 第四键；reducer
只替换前三值并继承当前作者 transmission 与 clearcoat。基础六字段与单纹理绑定操作同样保留它们。
共享 `extension_value` 只用于完整 Snapshot 与 FullDefinition 请求，不能当旧三字段请求builder。

所有输入在 serde 转换前受原 16 KiB/512节点/7层/128数字完整 Definition 预算限制；
旧三字段操作保留原128节点/4层/32数字预算。没有为了嵌套块增加预算。

## 身份、Diff、历史与权限

完整 Asset/root SemanticRef、作者 expectedRev 与 ProjectRevision 沿现 prepare/Session 校验；
权限不由参数自报。Snapshot 始终投影有效 profile/factor；`material.pbr.extensions` 属性包含完整
新块，正反 SemanticDiff 表达实际持久修改。factor0到0无计划/无事务；因子变化即使未来物理
画面相同（例如IOR0极限），也不能吞掉作者 Diff。

`ThreeDResourceAdapter::prepare_material_action` 经唯一 ProjectSession 执行；取消准备候选不写
作者，确认一次事务，Undo/Redo与Save/reopen由现 Project 管理。FullDefinition真实七绑定的
LocalId、用途、顺序、浮动/精确引用与 pins 原样沿既有校验；新增身份仍由 Project nonce 分配。
公开raw apply对需要Project source/context的定义仍明确拒绝，不建立旁路。

## 导入与渲染边界

`three_d_tools::material_extensions::pbr_extensions` 从受支持IOR/specular来源生成中性
transmission，不将 KHR transmission/volume 填到此 profile。未支持required扩展拒绝；optional
保持原始来源snapshot并报告ImportLoss。薄片标量不是glTF单界面base层混合的无损转换。

薄片块没有增加 transmission 纹理、厚度、Beer 吸收、介质栈或 anisotropy 字段；独立清漆
作者块由[清漆作者合同](material-clearcoat-authoring.md)定义。相关物理
实施需要共享Core的独立数学/GPU门禁。feature-off仍可保存作者字段；CPU作者测试不代表
Native控件、浏览器或玻璃画面验收。

## 回归入口

- `three_d/tests/material_extensions.rs`：旧canonical hashes、严格wire/default/range及import draft往返。
- `material_actions_tests.rs`：FullDefinition新块完整正反Diff、旧三字段/基础/绑定保留、nochange与严格预算。
- `tests/support/material_definition_actions.rs`：实际Project单事务、全部七绑定、取消、旧三字段nochange、UndoRedo与保存重开/只读。
- `three_d_tools/tests/material_import.rs`：IOR/specular机械中性默认，KHR transmission/volume required拒/optional loss与来源摘要保留。

以上列出验证入口，执行结果以当次日志为准，不声明手工GUI或GPU已完成。
