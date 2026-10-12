# 材质各向异性作者合同

## 参数与存储

`cell_3d::asset::PbrExtensions.anisotropy` 使用 `PbrAnisotropy` 保存两个 f64 作者值。

| 字段 | 默认值 | 作者含义与校验 |
| --- | --- | --- |
| `strength` | `0` | 各向异性强度，有限值 [0,1]；0 关闭 |
| `rotation` | `0` | 各向异性方向旋转角，单位为弧度，有限值 [-π,π] |

旋转角使用弧度；π/2 表示旋转 90°。作者校验不把超出范围的旋转角自动绕回，也不在保存时
降低为 f32。缺失块或块内字段使用默认值；显式 null、错型、未知键、重复键和非法数值拒绝。
只有 `strength=0` 且 `rotation=0` 时省略整个各向异性块。强度为 0 时仍保存非默认旋转角，
再次启用时保留原方向；其它扩展非中性也不影响默认各向异性块的省略。

`requires_rendering_extensions` 忽略仅因关闭的各向异性块而保留的旋转角；`strength>0` 才
需要对应的渲染能力。能力查询不会重写正文、清零角度或吞掉作者 Diff。其它扩展的能力判断
仍独立生效。该块没有新增资源引用、持久 ID、纹理用途或格式代际。
资源字段与严格信封见[资源格式](../../../three_d/docs/asset-format-v1.md)。

## 独立操作与完整定义

`material.pbr_anisotropy_set` 只接受一个参数 `material.anisotropy`，其对象必须恰好包含
`material.strength` 和 `material.rotation` 两个键。完整参数是一次确认边界，不接受缺字段
补默认或额外参数。数字沿共享严格转换校验；非有限值、越界值及不能精确表示为 f64 的整数
均拒绝。该操作只修改各向异性，保留基础 PBR、其它扩展、Alpha、双面及全部纹理引用。
它复用基础／扩展操作的 16 KiB、128 节点、4 层和 32 数字请求预算。

`material.definition_set` 的 `material.extensions` 对象要求恰好九个命名空间键：
`material.ior`、`material.specular_weight`、`material.specular_color`、
`material.transmission`、`material.clearcoat`、`material.volume`、`material.anisotropy`、`material.sheen`、`material.subsurface`。
其中 `material.anisotropy` 同样必须完整提供 `material.strength/material.rotation`。
`MaterialDefinitionEdit::semantic_request` 构造包含该块的完整候选；Command 输入不采用
作者 JSON 的缺字段默认，防止不完整候选覆盖已确认参数。完整定义继续使用原来的
16 KiB、512 节点、7 层和 128 数字预算。

旧 `material.pbr_extensions_set` 保持恰好三个 IOR/specular 键，只修改这三个字段并继承
当前作者各向异性。基础六字段与单纹理绑定操作也保留各向异性，不用新的独立操作扩大旧
请求 schema。完整 Snapshot 与正反 SemanticDiff 包含该块的两个有效值；强度为 0 时改变
旋转角仍然是作者修改。只有完整候选无变化才返回无计划／无事务。

## Project 与 Inspector

独立操作和完整定义均经现有 ProjectSession Command 与同一领域解析器提交。
默认生产会话使用 `prepare_session_edit` / `apply_prepared_session_edit`，显式 Save 才发布；
PublishedOnly 保留 `ThreeDResourceAdapter::prepare_material_action` 入口。
完整 Asset/root SemanticRef、作者 revision、ProjectRevision、
授权与资源来源检查沿用同一边界。取消准备不改作者与历史；确认应用一次事务；Undo/Redo、
保存和重开由 Project 管理。保留的纹理绑定维持真实 LocalId、用途、相对顺序和精确 pin。

完整 Material Inspector 使用 `ma-author-anisotropy-strength` 和
`ma-author-anisotropy-rotation`；旋转控件明确标注“弧度”。两个 InputNumber 对有限越界
输入按各自范围夹取，typed/Command 仍严格拒绝非法值。连续输入只更新既有临时 Draft，
Apply 发送一次完整 `material.definition_set`，Cancel 丢弃未提交 Draft。关闭强度不联动
旋转角、metallic、roughness、Alpha、清漆、透射或纹理。
完整前端基线、预览来源和未知回执规则见[完整 Material Inspector](../../../frontend/asset_preview/docs/material-definition-inspector.md)。

## 首版渲染准入

作者可保存全部合法字段组合。首版启用各向异性的材质渲染准入同时要求：

- `strength>0`，且为 `metallic=1` 的纯金属；
- Alpha 为 `Opaque`；
- 清漆权重与透射因子均为 0；
- 基础 PBR `roughness` 在 [0.1,1]；
- 没有纹理绑定。

不满足这些条件的活动各向异性材质由 renderer 明确拒绝，不能静默夹取粗糙度、改成金属、
去掉贴图或回退到各向同性画面。`strength=0` 沿既有渲染路径，其余作者字段和渲染能力仍
按原有规则验证。上述条件是首版能力边界，不能据此推断 Raster 与 Trace 的画面完全一致，
也不表示 Native、Web 或 GPU 视觉验收已完成。

## 回归入口与证据

- [领域测试](../../../three_d/tests/material_extensions.rs)：默认省略、严格编解码、范围、关闭时保留旋转及能力查询。
- [作者 reducer 测试](../src/material_actions_tests.rs)：独立／完整请求、完整正反 Diff、旧操作保留、no-change 与严格预算。
- [Project 测试](../tests/material_actions.rs)及[完整定义 fixture](../tests/support/material_definition_actions.rs)：取消、单事务、命令等价、Undo/Redo、保存与只读重开。
- [Inspector 测试](../../../frontend/asset_preview/src/material_definition_inspector_tests.rs)：连续 Draft 更新、Cancel/Apply、参数精度、非法值、来源失效及命令载荷。

以上是验证入口与覆盖要求；实际编译、测试、应用运行及视觉结果分别由本次执行证据记录。
文档与 CPU 作者检查不代替真实控件输入或渲染验收。
