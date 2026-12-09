# Material 作者语义操作

> 本页记录基础 PBR 参数和纹理绑定命令的合同及首批实施范围，基线为 `raytrace` / `5b6e4d21`。

本提案落实[光追实施计划 RT5](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-implementation-plan-2026-10-05.md#rt5-正式材质-作者命令与来源保真)
的基础材质作者子阶段，遵守[输入、Command 与作品权威契约](editor-interaction-command-contract.md)。
六个 PBR 基础参数和七个纹理用途使用统一 Project Command 入口。完整材质 Inspector 也支持光学扩展，其分组和输入范围见[材质定义 Inspector](../../frontend/asset_preview/docs/material-definition-inspector.md)。
RenderRecipe 项目资源、HDR 像素格式及高级 BSDF 按[升级设计](path-tracing-upgrade-design.md)的独立边界实施；
本提案提供其可复用的作者合同，不将这些能力并入首批完成标准。

## 1. 当前入口与所有权

| 代码所有者 | 当前实际入口 | 本提案实施责任 |
| --- | --- | --- |
| `cell_3d` | [MaterialAsset / MaterialModel / TextureBinding](../../three_d/src/asset/material.rs)、`MaterialAsset::validate`、[AssetDocument::decode/encode/references](../../three_d/src/asset/mod.rs) | 唯一作者结构、参数与引用纯校验；不依赖 Project、Widget 或 GPU |
| `scene_editor` | [ThreeDResourceAdapter](../../editor/scene/src/resource_adapter.rs) 的 `operation_schema`、`query_snapshot_with_project`、`apply_action`、`referenced_assets`、`validate_document` | 在现有 `cell.resource3d` Adapter 中加入材质 schema、reducer、完整正反 Diff；继续复用导入和精确引用重绑 |
| `cell_semantics` | [SemanticActionRequest / SemanticDiff](../../semantics/src/action.rs)、[SemanticRef](../../semantics/src/identity.rs)、[diff_complete_snapshots](../../semantics/src/diff.rs) | 复用现有协议与完整快照比较，不新增材质私有历史协议 |
| `cell_project` | [ProjectCommand::ApplySemanticAction / CommitWorkingCopy](../../project/src/command.rs)、[validate_domain_request](../../project/src/domain_query.rs)、[ProjectDomainAdapter](../../project/src/domain.rs) | 会话授权、来源读取、并发校验、Transaction、作者版本、dirty、Undo/Redo、保存和恢复 |
| `asset_preview` | [MaterialDocument](../../frontend/asset_preview/src/material_document.rs)、[MATERIAL registration](../../frontend/asset_preview/src/registration.rs)、[PreviewProjectPort](../../frontend/asset_preview/src/project_port.rs) | 材质 Inspector 的展示、完整身份租约与临时 Draft；保留现有预览，作者提交交给 Host |
| `editor_ui_shared` / `eui_components` | [InspectorController / RowKey](../../frontend/shared/src/inspector.rs)、[InspectorPanel](../../eui_components/src/inspector.rs) | 按可见依赖比较展示值，保留同键字段控件。颜色空间和 HDR 范围由材质前端转换。 |
| `cell_editor` | [ProjectController](../../app/cell_editor/src/project_controller.rs)、[material_previews](../../app/cell_editor/src/project_controller/material_previews.rs) | 使用已有唯一 ProjectSession；读取授权作者正文、提交与消费回执、供应依赖选项和 GPU 派生预览 |

`ThreeDResourceAdapter::operation_schema` 与 `apply_action` 已提供 `material.pbr_parameters_set`；
[material_actions](../../editor/scene/src/material_actions.rs) 提供完整 Material 语义投影、正反 Diff 和共享准备入口。
纹理新增、替换和删除使用同一 Adapter。Material Inspector 向工作台提交完整定义，
`PreviewProjectPort` 提供只读预览。

[SceneEditRequest::SetMaterialBinding](../../editor/scene/src/editing.rs)及
[SceneMaterialTarget / SceneMaterialValue](../../editor/scene/src/material_editing.rs)已编辑 Scene 的槽引用。
本提案修改被引用的 Material 正文；Scene 绑定继续沿原操作执行。编辑 Material 不重写引用它的 Scene、Model 或 Prefab。

## 2. 范围、身份与读取基线

首批仅编辑已有 `cell.material` 资源中 `MaterialModel::Pbr` 的基础参数和纹理绑定。
保持 `alpha`、`double_sided`、Unlit、MatCap 及所有未指定作者字段原值；切换材质模型不是本批操作。
资源创建与导入继续采用正式候选资源图。本批不开放任意 JSON 替换、任意属性路径或 Texture 像素写入。

作者目标由以下各层共同验证，不复制一份新的请求信封：

| 层 | 必须固定的信息 |
| --- | --- |
| 会话 / 请求 | 真实 ProjectId、受信任宿主绑定的 Principal、`ProjectCommandRequest.expected_revision`、命令 ID |
| 领域请求 | `ProjectCommand::ApplySemanticAction.asset`、完整 `SemanticRef`、必填 `SemanticActionRequest.expected_revision = Some(author_revision)`、request_id |
| 读取证明 | 授权 `ProjectAuthorDocument` 的 domain、schema、作者正文、作者 revision；来源精确 pin 由 Project 校验所属资产 |
| 交互租约 | 上述 Project/Asset/作者与项目版本、完整字段或绑定目标、view generation、当前字段描述档案 |

`SemanticActionRequest.expected_revision` 是作者文档 revision，不能填入 ProjectRevision 或 AssetRevisionId。
不可变 AssetRevisionId 只服务已保存资源与纹理 pin，不能用来替代作者并发前提。
提交前读取和 prepare 后 apply 都保留原基线，不因取得最新 Catalog 或切换页签重写 expected revision。

根目标复用现有身份：`kind = resource3d.document`，
`SemanticIdentity::DocumentPath { document: Material AssetId.into_raw(), path: resource3d/root }`。
操作还必须确认 Catalog 种类为 Material、正文 schema 为 `cell.material`、model 为 Pbr。
仅凭 kind、路径尾段或碰巧相同 LocalId 不算身份匹配；拒绝 Persistent/Runtime 等替代身份。

绑定目标拟新增 `kind = material.texture_binding`，路径为 `resource3d/textures/<LocalId UTF-8 hex>`；
采用现有 `resource_discovery::segment` 的编码规则，文档身份仍为所属 Material AssetId。
reducer 比较完整期望引用，并验证绑定存在于该 Material。数组位置和纹理用途标签不作为绑定身份。
更新保留 LocalId；删除后重新添加分配新的不透明 LocalId，不复用被退休的 ID。
新 ID 由 Project 准备阶段的既有 `IdGenerator` 分配 nonce，再由领域 reducer 按完整
Project／Material／提交版本编码为 LocalId。add 不接受客户端 `id`；Undo／Redo 恢复既有身份，
不重新分配。作者 revision 会随 Undo 回退，不能充当出生序号；不新增 GUI ID 分配或退休历史库。

## 3. 字段展示合同与参数值

下述 `FieldKindColour`、`FieldKindScalar`、`textureReference` 是本提案的展示描述概念，
当前源码没有这些同名材质 API。实施时以明确领域字段描述投影到现有控件，不要求通用 EUI 拥有材质规则。
实际作品请求使用现有 `SemanticValue`；颜色与纹理对象均由共享领域解析器验证。

### 3.1 六个基础 PBR 字段

| 字段 / 类型 | 作者合同 | 展示与输入要求 |
| --- | --- | --- |
| `base_color` / FieldKindColour | `[f64; 4]`；linear RGB、straight alpha；四分量有限且 0..1 | 颜色选择器可展示 sRGB，必须明确 sRGB→linear 转换；alpha 保持线性，数字输入可直接编辑 linear 值 |
| `metallic` / FieldKindScalar | f64，有限，0..1，无量纲 | 显示滑块与精确数值；滑块不是额外范围校验权威 |
| `roughness` / FieldKindScalar | f64，有限，0..1，沿用既有粗糙度含义 | 允许 0；渲染端 delta 策略不改作者值 |
| `emissive` / FieldKindColour | `[f64; 3]`，linear RGB，有限非负，可大于 1，无 alpha | 三通道 HDR 数字输入；色块是派生展示，不能夹成 8 bit、0..1 或归一化 RGBA |
| `normal_scale` / FieldKindScalar | f64，有限非负，无量纲，沿用现有法线缩放 | 界面步长/初始滑块窗口不增加作者硬上限 |
| `occlusion_strength` / FieldKindScalar | f64，有限，0..1，无量纲 | 维持原 AO 合同，预览能力说明不删除该字段 |

FieldKindColour 必须携带分量数、作者色彩空间、alpha 约定、硬范围和展示转换档案；
FieldKindScalar 必须携带单位、硬范围及精度。所有语义数字保留 f64；显示保留小数位不改变已存精度。
现有共享 `ColorEditController` 以 f32 normalized RGBA 和 0..1 工作，且不做 gamma 转换；
不能直接用于本批 HDR emission 或替换原 f64 正文。实施需保留 f64 候选及明确域转换，未触碰分量原样保留。

### 3.2 七个纹理用途与完整绑定

Material 支持七个用途的任意子集；SpecularWeight 为 Linear/Alpha，SpecularColor 为 sRGB/RGB。新增用途不增加基础 Inspector 数值项。
Occlusion 是独立可选第五槽；metallic/roughness 共用同一绑定，不拆出第二个像素引用权威。

| usage | `color_space` | `channels` |
| --- | --- | --- |
| base_color | srgb | rgba；alpha 不参与 sRGB 转换 |
| metallic_roughness | linear | roughness_green_metallic_blue |
| normal | linear | normal_rgb_positive_y |
| occlusion | linear | red |
| emissive | srgb | rgb |
| specular_weight | linear | alpha |
| specular_color | srgb | rgb |

`textureReference` 不是一个资产下拉框的字符串。完整参数对象必须包括：

- `id: LocalId`：持久绑定和 set 参数为 1–128 UTF-8 字节、禁止控制字符、Material 内唯一。
  add 参数严格不含 id，由 Project 私有 action context 分配；prepare／Applied Diff 返回新身份。
- `texture: { asset, revision }`：真实 Texture AssetId，revision 必须显式 null 或精确 AssetRevisionId；null 追踪当前保存版本。
- `usage`、`color_space`、`channels`：本表明确组合，未知组合和不匹配组合拒绝。
- `uv_set`：整数 0–3。
- `transform: { offset:[f64;2], scale:[f64;2], rotation:f64 }`：所有值有限，rotation 单位弧度，变换沿现有 `offset + rotation * (scale * uv)`；允许当前合同中的零/负 scale。
- `sampler: { wrap_u, wrap_v, min, mag, mip }`：wrap 为 repeat/clamp_to_edge/mirrored_repeat；min/mag 为 nearest/linear；mip 显式 null 或 nearest/linear。

首批维持当前 Texture 像素格式和绑定色彩/通道含义；浮点纹理角色的后续扩展不能复用错误的每像素4字节解释。
同一 Texture 可用于多个用途，按完整 AssetRef 与用途分别形成需求；不能只按资产 ID 去掉 pin 或覆盖采样合同。
UI 下拉选项必须来自当前授权 Catalog，不接受路径、名称、Widget ID、缓存命中或本机 URL 充当资产身份。

## 4. 操作 schema 与实施状态

操作登记在 `ThreeDResourceAdapter::operation_schema`，domain 保持 `cell.resource3d`，
权限沿用 `project.domain.edit`，risk=Reversible，reversible=true。
下表六项后端已实现；基础参数 Inspector 已接线，完整表单的 GUI 验收单独记录。

| operation | target kind | 必填参数 | 原子语义 |
| --- | --- | --- | --- |
| `material.pbr_parameters_set` | resource3d.document | `material.parameters: Object` | 一次替换完整六字段基础参数块；保留其它作者值 |
| `material.pbr_extensions_set` | resource3d.document | `material.extensions: Object` | 一次替换完整 IOR/Specular 三字段；保留六基础字段及全部绑定 |
| `material.texture_binding_add` | resource3d.document | `material.binding: Object` | 新增一个完整绑定；usage 和 LocalId 均不可冲突；追加到现有顺序 |
| `material.texture_binding_set` | material.texture_binding | `material.binding: Object` | 以完整绑定替换该目标的参数；id/usage 必须与现有目标一致；保留原数组位置 |
| `material.texture_binding_remove` | material.texture_binding | 无 | 删除一个存在的完整目标；移除引用和依赖，保留其它绑定顺序 |
| `material.definition_set` | resource3d.document | `material.definition: Object` | 一次确认 base、extensions、Alpha、双面与完整七用途绑定候选；无变化不产生事务 |

完整定义 Command 使用 `scene_editor::MaterialDefinitionEdit`，不引入新持久格式。
`material.definition` 恰好含 `material.base/extensions/alpha/double_sided/textures`；base 与 extensions
沿用上述完整字段。alpha 恰好含 `material.mode` 与 `material.cutoff`：opaque/blend 的 cutoff
必须为 null，mask 为有限 [0,1]。textures 含至多七个完整绑定，其 `material.id` 为原 LocalId 或
显式 null；非空 ID 必须存在于当前作者基线，保持用途与相对顺序，新项只追加。新增 ID 由 Project
nonce、Project/Material/提交版本及用途共同派生；调用方不能通过指定 ID 恢复退休绑定。
完整请求受 16 KiB、512 节点、7 层、128 数字预算限制；旧操作预算保持。全部 refs 在 prepare
期间通过正式 Project 授权来源读取，再由 reducer 核实，最终定义共享 MaterialAsset 校验与
完整正反 Diff／Undo／Redo。取消 prepare、无变化、非法身份／角色／pin 均不新增作者事务。

`material.parameters` 必须恰好包含 `material.base_color`、`material.metallic`、`material.roughness`、
`material.emissive`、`material.normal_scale`、`material.occlusion_strength` 六个带命名空间的键。
列表长度按前述字段固定，不接受稀疏未定义/自动补默认、字符串数字、未知键或模型 tag。
完整块方便颜色/数值一次确认和多字段批量调整；一次只改一个字段时，准备层从冻结授权基线保留其它五个值。
这不是全 Material 替换请求。基础块操作不得重编码删除后续高级扩展。

`material.extensions` 必须恰好包含 `material.ior`、`material.specular_weight`、
`material.specular_color` 三个键。IOR 为有限的 0 或 >=1；weight 为 [0,1]；color 为有限非负
linear RGB，允许大于 1。操作不为缺键补默认，不接受 null、错型、未知键或非有限值。
快照始终用 `material.pbr.extensions` 投影有效三字段值，包括中性默认；该属性可通过本操作修改。
中性 canonical 正文仍省略扩展对象。修改与回到中性各产生单个完整属性 Diff；原六字段操作
与扩展操作都保留完整七角色引用。相同三字段值通过共享准备入口返回无计划，raw Action 返回
既有明确 NoChange，权限校验仍先执行，不产生空事务。

绑定对象严格包含第3.2节字段，包括显式可空值；add 唯一排除 id，set 必含 id。
set 可更换 Texture、pin、UV、transform、sampler，
不能顺带更改角色或 LocalId；角色迁移不在单绑定操作内。完整批量修改使用 `material.definition_set`，不能逐槽提交冒充原子操作。

当前作者结构没有单独 `enabled`。首批“移除/关闭贴图”是 remove，“启用/添加贴图”是有完整合法参数的 add；
不能用只存在于 UI 缓存的旧配置恢复绑定。Undo 可恢复删除前配置。需要持久 disabled 并保留配置时，
应按增量格式另加明确字段与 Diff，不向当前结构暗塞 enabled 或假引用。

### 4.1 请求预算与解析顺序

领域入口增加本批固定预算：单个材质 Action 编码最多16 KiB，arguments 容器最多1个参数，
嵌套对象/列表深度最多4、语义值节点总数最多128、数值分量最多32。数字要求有限；
字符串及 LocalId 保持现有类型解析上限，资产/版本只接受其类型化编码。
解析外部字节前先限字节，转换 SemanticValue 后仍校验深度与节点数；typed输入也不能跳过预算。
Material 正文继续1 MiB描述预算、当前总 textures≤7且 usage 唯一；PBR 最多七绑定。Unlit/MatCap 允许用途不变。

`SemanticValueSchema` 当前仅能表示基础 kind、required、数值范围、allowed 与 item；
`validate_domain_request`负责公开信封/未知顶层参数，**不能代替嵌套对象、列表长度或跨字段校验**。
所有 SemanticValue 对象层的键均带 `material.` 命名空间；第3.2节表格描述的是持久结构字段。
调用方宜使用 `material_texture_binding_add_value/set_value` helpers，不手写另一份嵌套命名规则。
本批共享领域解析器先确认 operation和完整目标，再检查严格对象键、类型、预算和数值，
生成类型化候选，调用 `MaterialAsset::validate` 与 `AssetDocument::encode`。
GUI/Agent/CLI 从同一 schema和解析器取得规则；不复制一套前端业务范围。

## 5. 执行、授权与完整 Diff

默认 Cell Editor 的生产内存作者路径使用 `prepare_session_edit` /
`apply_prepared_session_edit`，传入同一 Material 语义请求及原 ProjectRevision、作者 revision、
完整 edit cursor，确认后返回 `AcceptedInSession`；基础参数与完整定义请求使用同一路径。
显式 Save 才发布，Undo/Redo 使用项目统一历史；保存与历史回执退休旧 Material/RenderRecipe
作者投影，由原授权读取通道刷新。内存接受未知时保留原会话与命令，不制造耐久 outcome ticket，
不使用发布恢复重置历史，也不盲目重试。当前接入见[正式作者接入](../../app/cell_editor/production-authoring.md)。

`ThreeDResourceAdapter::prepare_material_action` 保留为明确 PublishedOnly 调用者的领域准备入口，模式沿用现有
[`prepare_scene_edit`](../../editor/scene/src/editing.rs)：接收原 `ProjectSessionPort`、
完整 Material 目标和读取基线、类型化请求、IdGenerator及OperationContext；
读取 `ProjectAuthorDocument`，校验 Project/Asset/domain/种类/schema/作者版本，准备
`ProjectCommand::ApplySemanticAction`，返回原会话可消费的 `ProjectPreparedCommand`。
返回 `None` 表示已校验的无变化；raw Action 返回精确 `MATERIAL_NO_CHANGE_MESSAGE` 对应的 InvalidRequest，避免空事务。

reducer 在 `ThreeDResourceAdapter::apply_action` / `apply_action_with_sources` 下执行，
用完整作者正文构建隔离候选；未知 operation拒绝。涉及新 Texture 时，复用
`ProjectDomainAdapter::action_source_requirements` 和 `validate_relations` 的来源协议，
Project读取/授权精确描述并验证Texture种类、pin归属及完整依赖；Adapter不读磁盘或GPU。
即便材质基础数值修改没有新引用，候选已有引用也继续由Project验证；缓存不是权限凭据。

`referenced_assets`、`AssetDocument::references`、
[`package_remap::asset_document_exact_resources`](../../editor/scene/src/package_remap.rs)继续是引用/复制正式入口。
修改绑定后Project更新真实依赖边及删除保护；精确revision复制缺映射时拒绝，不回退current。

### 5.1 validateDiff 合同

下述一致性合同由基础参数实现中的完整快照比较执行；没有另设名为 validateDiff 的 API。
Adapter返回现有 `ProjectDomainApplyResult { bytes, diff, reverse_diff }`；
候选发布前必须满足下列条件：

1. 从原正文和候选正文分别构建完整兼容语义快照；快照无scope、无next_cursor、无重复身份。
2. 六字段、model、alpha、double_sided、全部纹理对象值/关系及有序binding ID列表都进入投影。
   根格式身份和schema版本也保持可比较；新增扩展所有持久字段同样进入投影。
3. 用 `cell_semantics::diff_complete_snapshots(before, after)` 计算forward，交换参数计算reverse；
   不能比较分页外部查询、dirty标识、预览状态或仅字段计数。
4. 正文持久语义变化必须由Diff完整表达；未变字段不能伪造变更。语义相等不能通过改JSON空白制造作者修改。
   绑定新增/删除同时表达完整节点、containment、Texture引用/pin和顺序变化；set描述全部实际改变字段。
5. 编码再解码的候选快照等于after；由reverse对应的旧正文恢复后快照等于before。
   这是候选/完整性门禁，Undo实际正文和历史仍由Project管理，不能用局部客户端Diff重建私有作者权威。

完整 Material 快照已在 `material_actions` 提供并接入 Adapter 查询；其它资源保持既有发现投影。
外部只读查询允许Project分页；Adapter内部比较始终完整，纹理对象数量由领域预算约束。
无需在每次Draft Update上编码全文、hash全文或执行Diff；仅确认后的正式候选准备执行这些步骤。

### 5.2 无变化、错误与异步回执

共享类型化准备层对经过完整身份和权限校验的语义相等候选返回无计划，不推进dirty、版本或历史。
当前Project领域事务路径会为一个返回成功的Adapter候选增加作者revision；
因此底层raw Action中的相等候选应返回稳定 `InvalidRequest`（无变化说明），不能成功返回空Diff后创建事务。
GUI/Agent/CLI通过同一准备入口获得无变化结果；直接调用raw语义协议者遵守其明确错误语义。
后续若Project正式加入NoChange结果，三种调用者一起迁移，不能由GUI特判隐藏事务。

错误沿用现有 `ProjectErrorCode`：InvalidRequest（参数/无变化）、InvalidTarget（完整身份/种类/模型不符）、
TargetNotFound（资源/绑定不存在）、BudgetExceeded、RevisionConflict、PermissionDenied、Unsupported。
只读Session由现有端口错误映射；禁止自报Principal成为授权证明。错误保留可说明的字段/绑定上下文，
未知字段、未知操作和未知enum不得夹成可接受值。

dry_run沿现有请求合同返回Validated/预览结果，不创建WorkingCopy、dirty或历史。
取消未提交计划只丢弃候选；已经提交的任务继续消费确定结果。迟到Applied更新原Project的历史和投影，
过期视图只禁止回填当前字段。未知写入结果保留command/request关联并查询或恢复，不自动重试或反向补偿。

## 6. Draft、保存与前端能力对等

人机输入经统一Input/EUI控件解释成Begin/Update/Confirm/Cancel语义意图。
GUI Draft存储冻结目标、版本、六字段或完整绑定基线、当前合法候选及输入缓冲。
无Begin的连续Update拒绝；颜色拖动结束不隐式等于Confirm，IME/text有明确字段确认边界。

| 阶段 | 允许的行为 | Project作者状态 |
| --- | --- | --- |
| Begin | 从授权作者Snapshot建立目标/字段租约 | 不变 |
| Update | 验证临时值，更新合法候选和可重建预览；非法输入保留缓冲/诊断 | 正文、dirty、作者/项目revision、Undo/Redo不变 |
| Confirm | 冻结最终候选，经共享准备层一次prepare/apply；有变化才产生一个逻辑事务 | 由Project接受并发布对应版本/完整Diff |
| Cancel / 失效 | 丢弃未提交Draft；切项目/资源/字段、失焦、权限/基线变化退役租约 | 不发反向作者操作 |

同一有序输入批次的Confirm后Cancel不能撤销已提交事务；旧generation的事件不得落到新Material或新绑定。
等待回执时同一字段的新编辑要明确拒绝/提示，不用最新revision覆盖旧候选；已成功修改不受视图缓存清理影响。
`merge_key`不用于每帧提交再压缩成一条历史。

材质Preview目前读取已保存版本；首批作者预览必须显式区分已保存资源、Project接受的作者状态与Draft覆盖。
使用授权作者正文加已授权纹理生成派生展示，不把旧已保存预览当作最新已确认材质，也不回写临时预览到正文。
预览失败展示来源和错误；正式作者修改的结果按Project回执处理。

保存使用现有 `CommitWorkingCopy { asset, message }`；保存准备同样冻结版本，旧Save不能保存后续编辑。
Undo/Redo、关闭重开和故障恢复全部使用Project，验证保存后的AssetRevision、同一LocalId及精确纹理pin。
不因Material是资源预览页创建新Repository、Session、WorkingCopy容器或Undo栈。
Material没有辅助Blob；Texture像素导入保持完整candidate graph，不把JSON-only保存当作像素发布。

Agent/CLI可直接查询授权schema、构造同一类型化请求并调用共享prepare/apply，
不需要Widget或模拟鼠标。GUI只增加控件到请求的映射与Draft；跨Native/Web/Remote的作品规则相同。
前端权限或文件选择器不同可明确提示能力限制，不能分叉reducer、校验、引用或历史。

## 7. 高级扩展与 feature-off

基础作者闭环通过后，按升级设计增加唯一Pbr的中性可省略扩展块：diffuse roughness，
IOR/specular，随后transmission/volume、coat/anisotropy以及RT7子集。
高级扩展每批冻结硬范围、单位、纹理角色/通道、预算和完整Diff，追加具名操作/字段schema。
保留baseline-1/v1严格generation/schema身份；中性缺省只适用于批准的新扩展块，未知字段继续拒绝。

渲染feature只控制执行/近似能力，不控制作者DTO的编解码、参数校验、引用枚举和保存。
新二进制feature-off仍完整保存、重开、Undo/Redo并再次编辑合法扩展字段。
旧二进制对非中性新字段的明确拒绝按升级设计记录；不恢复旧decoder或LegacyPbr。
基础字段操作、复制/导入重绑与保存必须保留扩展，不能因为当前后端暂不支持而丢弃。
Inspector按材质显示支持/近似/不支持及原因，派生F0、吸收系数和GPU布局不写回作者资源。

## 8. 分段实施和验收

实施按可回退边界推进：完整Material语义投影与reducer → 类型化prepare入口/引用授权 →
Inspector/Draft/作者预览 → GUI与无窗口等价及feature-off。高级扩展、HDR和Recipe另按RT5范围继续。
新字段/纹理操作落地后同步[材质资源格式](../../three_d/docs/asset-format-v1.md)、
[scene_editor README](../../editor/scene/README.md)、
[材质预览说明](../../frontend/asset_preview/README.md#材质预览)与相关frontend导航。

基础参数新增测试及实际 Desktop 项目验收见[实施证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/material-pbr-author-actions/README.md)；
纹理命令、来源与身份见[纹理后端证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/material-texture-author-actions/README.md)。
以下其它测试仍作为后续工作可复用落点，不表示本阶段完成它们对应的全部能力：

| 当前测试文件 | 可复用的现有覆盖 |
| --- | --- |
| [three_d/tests/asset_contract.rs](../../three_d/tests/asset_contract.rs) | material_usage_and_model_ranges_are_explicit、严格未知字段/基线、纹理mip/Blob校验 |
| [three_d_tools/tests/material_import.rs](../../three_d_tools/tests/material_import.rs) | PBR五角色/f64精度/UV/sampler、Unlit、optional损失/required拒绝、精度和像素预算 |
| [editor/scene/tests/document_pages.rs](../../editor/scene/tests/document_pages.rs) | 文档工程分页保存重开、跨资源引用校验与局部块损坏隔离 |
| [editor/scene/tests/asset_resource_snapshot.rs](../../editor/scene/tests/asset_resource_snapshot.rs) | 精确资源版本/授权、纹理需求合并、warm cache权限与缓存复用边界 |
| [app/cell_editor/src/ui/scene_material_tests.rs](../../app/cell_editor/src/ui/scene_material_tests.rs) | 绑定Inspector旧目标拒绝、真实pointer/keyboard一次发布；可参考其身份/回执模式 |
| [app/cell_editor/src/ui/material_preview_tests.rs](../../app/cell_editor/src/ui/material_preview_tests.rs) | 当前Material中央页的形状/模型选择仅改视图 |
| [frontend/asset_preview/src/material_preview/tests.rs](../../frontend/asset_preview/src/material_preview/tests.rs) | 已有材质预览几何、UV、自定义模型、GPU目标复用与错误清图 |
| [semantics/src/diff.rs](../../semantics/src/diff.rs) | 完整snapshot比较拒绝分页/scope/重复identity |

本批必须新增的场景：同基线GUI/无窗口基础字段和完整纹理操作结果、完整Diff、错误和可撤销行为一致；
大量Update零dirty/revision/history，Confirm一次事务，Cancel/无变化零事务；
伪造kind/document/path、跨Material相同LocalId、旧project/author revision、删除后旧target、错误纹理种类/pin均拒绝；
颜色linear/sRGB转换与f64未改分量保真，emissive>1不夹值；绑定id/usage/order/UV/transform/sampler完整往返；
Undo/Redo/保存重开、只读/权限降级、发布失败/未知结果/迟到Applied、扩展字段feature-off保存均有独立证据。

编译、自动化测试、实际Native/Web输入、GPU画面与保存重开分别记录。DTO或源码接线不等于产品验收。
文档变更运行`check_docs`和`diff --check`；实现阶段按validation-matrix冻结工具链和--locked依赖后运行受影响包及共享wasm检查。


### 中性 PBR 扩展的保存边界

`PbrExtensions` 的 IOR/Specular 数值随完整作者描述、Snapshot/Diff 和保存重开保留。
`material.pbr_parameters_set` 与 Draft/Submitted Overlay 只携带六字段 `PbrBaseParameters`，
执行时按字段应用，不能用重新构造的 MaterialModel 擦除扩展。扩展数值仅由完整三键操作修改，
相同基础参数仍是 no-op；新贴图同样走既有 Texture Command、身份、精确引用与历史路径。
当前渲染 CPU 入口对非中性扩展和任意 Specular map 明确 Unsupported；作者范围和
中性省略规则见[Material 格式](../../three_d/docs/asset-format-v1.md#material-与-texture)。
