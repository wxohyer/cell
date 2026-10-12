# 正式 RenderRecipe 作者合同

`RenderRecipeProjectAdapter` 接入 `AssetKind::Custom("cell.render_recipe")`。
纯正文为 `cell_3d::render_recipe::RenderRecipeAsset`，显式当前 envelope：
`cell.render_recipe` / 1；不重复 Catalog AssetId。
无来源的 `source: {kind: none}` 是合法作品，`require_bound_source` 拒绝其渲染。

## 参数与引用

`ProjectRecipeSettings` 只聚合已有 camera、trace、output、stage、lighting 五个 DTO，
使用现有单位、有限值、范围、profile 和可空字段校验。准备后的材质表 index 不进入作者
正文；`material_overrides` 是未知字段。camera origin 保持三个 lowercase f64 位词。
参数、Stage/Studio 自定义内容、显式 nullable 和算法请求在任何渲染 feature 关闭时仍完整保存。

Source 仅 None / Model{model: AssetRef}。Environment 为 None、Builtin{profile}、
Texture{texture: AssetRef, mapping}。每个 AssetRef 必须显式提供 asset 和 revision；
revision:null 浮动到冻结 Catalog 的保存版，非 null 精确 pin 不回退 current。
Builtin 唯一 profile `cell.neutral-studio-v1` 是线性 Rec.709/D65、1×1 的 `[0.04;3]`
常量辐亮度，不含灯组。Environment Texture mapping 唯一值为
`equirectangular-linear-rec709-radiance-v1`。强度和旋转只有 trace 一份作者权威。

## 共享动作

`render_recipe.definition_set` 以 `render_recipe.definition` 接受完整
`AuthorRecipeDefinition { source, environment, settings }`；一次表单确认同时改变三个组，
仍只形成一次 Command／Transaction 和完整正反 Diff。Update／Cancel 只留在前端 Draft，
不以连发三个局部命令代替一次确认。下列原局部操作继续可用。

- `render_recipe.source_set` / `render_recipe.source`：完整 Source 对象。
- `render_recipe.environment_set` / `render_recipe.environment`：完整 Environment 对象。
- `render_recipe.camera_set` / `render_recipe.camera`：完整固定 RecipeCamera。
- `render_recipe.settings_set` / `render_recipe.settings`：完整五组 settings。

参数均为 SemanticValue::Object；每层 JSON field `kind`、`model`、`asset` 等分别对应
`render_recipe.kind`、`render_recipe.model`、`render_recipe.asset` 等 SemanticName。
列表、显式 Null、Bool、Text、Integer 与有限 Number 按纯 DTO 原类型转换；不得自加局部 ID、
纹理路径或 prepared index。无法精确转为共享 f64 的 Integer 被拒绝，u32 等数值继续验证范围。

完整目标由 `render_recipe_root_ref(asset)` 构造，kind=`render_recipe.document`、document=
真实 AssetId、path=`render_recipe/root`。必须提供 expected author revision，dry_run 交给
Project 而不由 reducer 写入。ProjectRevision 由 ProjectCommand/prepare 的冻结参数提供。
完整 Diff 投影包含 envelope、source、environment 和全部 settings；正反比较用完整快照。

默认 Cell Editor 将相同 `render_recipe.definition_set` 请求交给原 SessionPort 的
`prepare_session_edit` / `apply_prepared_session_edit`，在准备前后核对原作者 revision 与完整
edit cursor，确认一次 `AcceptedInSession` 后由统一作者历史管理，显式 Save 才发布。
保存与 Undo/Redo 后，现有读取通道自动重新取得作者正文及 cursor/saved revision/dirty 投影。
会话接受 Unknown 保留原 Session/command/version/lease，不制造 durable ticket，不以
发布恢复重置历史，也不能盲目重放。

`RenderRecipeProjectAdapter::prepare_render_recipe_action` 为明确 PublishedOnly 的调用者复用已有 ProjectSessionPort，
校验 Project/Asset/Kind/Domain/原 ProjectRevision/作者 Revision，统一 prepare 授权后返回计划。
合法无变化返回 None；raw Action 返回公开 `NO_CHANGE_MESSAGE`，不会创建空事务。
Bridge 不用最新 PR 替换调用方的原基线，不创建 Session/Undo/作者缓存。

GUI/Agent/CLI 的相同语义请求使用同一领域规则及其选定的正式会话入口。连续编辑的 Draft
由调用者保存，更新不写作品；确认一次计划、取消丢 Draft。迟到 AcceptedInSession 或 Applied
均由原会话消费，两者的耐久含义不能混用；未知写入结果遵循统一 Project 契约。

## 预算、关系和包

正文 decode 上限 256 KiB、16 层、8192 JSON 节点；streaming admission 在 typed collection
分配前拒绝重复键、布局超限，typed serde 拒绝未知/缺失字段。SemanticAction 在转 JSON
Value 前检查同一字节/节点/深度上限：字符串先累计，再用有上限 Write 统计实际转义编码大小，
不分配完整 encoded request。纯参数校验还限制 lights/parts 各32等已有领域预算。

Project 读取真实来源 descriptor：Model 必须为 Model；环境必须为 Texture 且描述为
Rgba16Float / TopLeft。精确 pin 校验完整 owner + revision。Descriptor 关系校验不读取像素；
非负 RGB、half finite typed proof、像素/卷积预算由环境读取桥在安装前验证。一个合法普通
RGBA8 Texture 不能作此环境，但拒绝不会删除或改写它的作者资源。

复制与 package remap 通过 `ProjectDocumentIdentityMap.remap`；集合外 pin 保留；集合内 pin
缺原 owner/revision 的真实映射即拒绝。Package 要求 source 与环境均在完整包映射内，正文无
Blob 或作者 alias。普通 import 仍拒绝 bindings。包专用入口允许 Project 提供的
current `asset:pinFlag` 与 historical `source.i` 引用提示；非空提示须一对一匹配完整
IdentityMap 映射后的真实 source/environment asset+exact pin，错 slot/owner/pin、额外
引用、同一引用的重复提示均拒绝。Model/Texture role 保持在 typed 正文，由原 Project
关系检查验证实际目的描述 kind；提示本身不提供资源 kind 权威。
两个引用的映射先全部成功再赋值；第二个 pin 缺映射时，整个候选保持不变。
没有自分配持久 ID 或外部文件 locator。

## 当前范围

已提供纯正文、独立 Adapter、公开准备入口与正式 Cell Editor 的 Recipe Document/Inspector
接入；当前应用能力见 [Cell Editor](../../../app/cell_editor/README.md#渲染配方作者编辑)。
本次会话接口说明不新增 GUI、光栅/光追画面或 Native/Web 输入验收结论，历史证据保持原范围。
