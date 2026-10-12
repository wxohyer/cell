# 材质清漆标量作者合同

## 作者范围

`cell_3d::asset::PbrExtensions::clearcoat` 保存 `PbrClearcoat`：weight、roughness、ior 与
线性 RGB tint 共六个 f64。默认值为 `0 / 0 / 1.5 / [1,1,1]`；字段范围、严格 wire 规则和
中性省略见[资源格式](../../../three_d/docs/asset-format-v1.md#清漆标量作者块)。沿用
当前 schema 1，没有新资源引用、持久身份、纹理用途或迁移入口。

权重 0 关闭清漆并保留其它已设置值；只有所有参数精确等于默认值时才省略块。作者校验
接纳的 IOR=0 是既有无限 IOR 约定，未来消费者可以明确拒绝其不支持的组合，不能重写作者值。

本合同规定参数编辑、Command、历史与保存能力。软件光追按已实现的清漆 profile 验证
BSDF 及组合范围，光栅预览包含标量清漆 direct 高光与 IBL。具体范围见
[路径追踪](../../../render/docs/path-tracing.md)和
[静态预览](../../../render/docs/static-scene-preview.md)；没有独立清漆 normal 或 maps。
运行 Session 和渲染缓存不拥有作品正文。

## 完整定义、旧操作与预算

`MaterialDefinitionEdit::semantic_request` 继续构造 `material.definition_set`；extensions
要求完整的九个命名空间键：`material.ior/specular_weight/specular_color/transmission/clearcoat/volume/anisotropy/sheen/subsurface`。
其中 clearcoat 必须是恰好 `material.weight/roughness/ior/tint` 四键的对象；tint 是三个数值的
List。沿用严格 f64 数字转换，非有限值或不能精确转 f64 的 Integer 拒绝。完整 Command
不使用作者 wire 的缺字段默认，防止不完整候选丢失已确认值。

旧 `material.pbr_extensions_set` 仍只接收原三个键，reducer 保留当前 transmission 与
clearcoat/volume/anisotropy/sheen/subsurface；基础六字段和单纹理绑定操作也保留它们。完整 Snapshot 与正反 Diff 通过同一
`extension_value` 投影全部参数，不能用它替代旧三键请求 builder。关闭状态下的参数变化
仍是作者修改，必须产生实际 Diff；所有字段相同才是 no-op。

沿用完整 Definition 的 16 KiB / 512 节点 / 7 层 / 128 数字预算，旧三键操作预算不变。
Source、权限、SemanticRef 完整身份、expectedRev、ProjectRevision 和七种已有纹理引用的
资格仍由既有 Project Adapter 校验；无新旁路或作者副本。

## Draft、事务与重开

清漆六个表单控件沿用 `MaterialDefinitionInspector` 的 Draft / Apply / Cancel。连续编辑
只更新临时候选；取消不改作者，确认经同一 Material 语义请求提交一次 Project Command。
默认生产会话使用 `prepare_session_edit` / `apply_prepared_session_edit` 接受作者修改，
显式 Save 才发布；PublishedOnly 保留 `ThreeDResourceAdapter::prepare_material_action` 入口。
Undo/Redo、保存与只读重开归 ProjectSession。
控件和 CPU 回归存在不等于 Native 输入或浏览器验收完成。

## 来源与渲染

受支持的 glTF IOR/specular 映射只附中性清漆块，不新增来源身份。`KHR_materials_clearcoat`
仍属未支持扩展：required 拒绝，optional 保留来源 snapshot 并报告 ImportLoss；本片不提供
partial scalar 映射，也不宣称来源 Exact。清漆 weight、roughness、IOR、tint 的 Cell 作者能力
不能替代对完整来源扩展和贴图角色的支持。

存储的 `is_neutral` 比较完整块；`is_enabled` 只判断 weight。`requires_pbr_extensions`
允许只有休眠非默认清漆的基础材质走原有能力，active 清漆必须明确支持或拒绝。材质进入
renderer 时先校验作者，再校验消费者能力；不使用忽略参数的 opaque 画面伪造通过。

## 回归入口

- `three_d/tests/material_extensions.rs`：中性 canonical、休眠值往返、严格对象、默认与范围。
- `editor/scene/src/material_actions_tests.rs`：完整定义、完整 Diff、旧三键保留与缺字段拒绝。
- `editor/scene/tests/material_actions.rs`：准备后取消、单事务、no-op、Undo/Redo、保存与只读重开。
- `editor/scene/tests/support/material_definition_actions.rs`：清漆与七项真实绑定一起保留。
- `frontend/asset_preview/src/material_definition_form.rs`：六控件唯一、f64 Draft 与 Inspector Cancel。
- `three_d_tools/tests/material_import.rs`：可选来源 loss、required 拒绝与输出中性清漆。
- `render/src/three_d/scene.rs`：休眠参数保留，活动标量清漆派生至实时 direct/IBL；实际像素回归在 `render/tests/material_preview_gpu.rs`。

执行记录以当次日志和源码身份为准；CPU 作者回归与渲染数学、GPU 画面、Native/Web 手工验收分别报告。
