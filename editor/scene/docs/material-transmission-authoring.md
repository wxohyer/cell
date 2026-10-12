# 材质透射与体积吸收作者合同

## 当前作者数据

`cell_3d::asset::PbrExtensions` 保存 `transmission: PbrTransmission` 和
`volume: PbrVolume`。作者合法范围与渲染能力分别校验。

| 字段 | 作者含义与范围 | 默认 |
| --- | --- | --- |
| `transmission.profile` | 字符串 `thin_sheet` 或 `solid` | `thin_sheet` |
| `transmission.factor` | 透射混合量，有限 f64 [0,1] | 0 |
| `ior` | 原有共享 IOR，0 或有限值 ≥1 | 1.5 |
| `volume.attenuation_color` | 衰减距离处的 linear RGB 透过率，有限 [0,1] | 白色 |
| `volume.attenuation_distance` | 有限且严格大于零，使用场景世界单位 | 1 |

`ThinSheet` 是零厚度光学薄片；`Solid` 是由真实闭合几何界面定义的实体。玻璃粗糙度
复用基础 PBR `roughness`，不新增第二个玻璃粗糙度或人为厚度字段。实体内的行程与
内部反射决定吸收长度。Alpha 保持覆盖语义，不表示折射或体积吸收。

全默认的 transmission/volume 块省略，旧中性 Material 与 ResourceImportDraft canonical
bytes 保持。factor=0 时，Solid profile、volume 和其他合法作者值仍保存；能力查询不因此
要求活动玻璃渲染支持。此查询不改正文，也不省略非中性作者块。IOR/specular 的实际变化
及活动清漆仍独立要求其对应能力。保存参数不表示指定渲染器已实现全部参数范围。

显式 null、错型、未知 key/profile、重复键和非法数值拒绝。扩展、transmission 与 volume
只接受对象；profile 仅接受字符串，不接受 unit enum 对象别名。没有新增持久 ID 或
schema 代际。作者可保存零吸收色、极端合法距离等参数，当前 GPU profile 可以明确
Unsupported，不能在准备时夹取或替换它们。

## 一个完整定义与保留字段的旧操作

`MaterialDefinitionEdit::semantic_request` 为 `material.definition_set` 提供完整 base、
extensions、Alpha、double_sided 和至多七个绑定候选。extensions 对象要求恰好九个
命名空间键：`material.ior/specular_weight/specular_color/transmission/clearcoat/volume/anisotropy/sheen/subsurface`。
清漆四字段见[清漆作者合同](material-clearcoat-authoring.md)。transmission 恰好包含
`material.profile/factor`；volume 恰好包含
`material.attenuation_color/attenuation_distance`。数字使用共享严格转换，拒非有限值或
不能精确转 f64 的 Integer。完整 Command 不采用作者 wire 的缺字段默认，防止不完整
候选丢失已确认参数。

旧 `material.pbr_extensions_set` 仍要求原三个键，不接收额外 transmission/volume 键；
reducer 只修改 IOR/specular，继承当前作者 transmission、clearcoat 和 volume。基础六字段
与单纹理绑定操作同样保留这些块。共享 `extension_value` 用于完整 Snapshot 与定义请求，
依据实际 profile 输出字符串，不是旧三字段请求 builder。

输入维持 16 KiB、512 节点、7 层、128 数字的完整 Definition 预算；旧三字段操作仍为
128 节点、4 层、32 数字。没有为这次扩展取消预算。

## 身份、Diff、历史与权限

完整 Asset/root SemanticRef、作者 expectedRev、ProjectRevision 及读取权限沿现有
prepare/Session 校验。Snapshot 投影完整 profile、factor 与 volume，正反 SemanticDiff
描述真实持久修改。保持 factor=0 时改变 profile 或吸收参数仍是作者修改，不能因为画面
暂时不变吞掉 Diff；完整定义无变化才返回无计划／无事务。

默认生产会话以相同语义请求执行 `prepare_session_edit` / `apply_prepared_session_edit`，
显式 Save 才发布；`ThreeDResourceAdapter::prepare_material_action` 保留给 PublishedOnly。
两者均经唯一 ProjectSession 与相同领域规则执行；取消准备不改
作者，确认一次事务，Undo/Redo、保存和重开由 Project 管理。纹理的 LocalId、用途、
顺序、浮动／精确引用与 pins 沿既有规则保持。公开 raw apply 对需要 Project source/context
的定义仍明确拒绝，不建立第二条写入路径。

## 导入与渲染边界

`three_d_tools` 当前不把 `KHR_materials_transmission/volume` 转换到 Cell 的 ThinSheet 或
Solid。未支持的 required 扩展拒绝；optional 保持来源 snapshot 并报告 ImportLoss。
尤其不丢弃 `thicknessFactor/thicknessTexture` 后宣称无损导入实体玻璃。

软件光追的受控薄片与实体玻璃各有独立材质、几何、数值、设置与来源资格。实体玻璃
当前能力、世界尺度和有限验证限制见[实体玻璃渲染](../../../render/docs/solid-glass.md)。
静态 Raster 提供[实时折射与吸收近似](../../../render/docs/raster-transmission.md)；
feature-off 可以保存这些作者字段。CPU 作者测试
不证明 Native 控件、浏览器或玻璃画面通过。

## 回归入口

- `three_d/tests/material_extensions.rs`：canonical 字节、strict codec/default/range、inactive 参数保留与能力查询。
- `src/material_actions_tests.rs`：完整定义正反 Diff、旧操作保留、no-change、严格输入和预算。
- `tests/support/material_definition_actions.rs`：真实 Project 单事务、取消、历史、保存／只读重开与 IOR 单独修改保留 volume。
- `three_d_tools/tests/material_import.rs`：KHR required 拒绝、optional loss 和来源保留。

以上是验证入口，执行结果由本次日志与实施记录给出。
