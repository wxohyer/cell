# C2 能力提示与作者链只读审计

基线观察HEAD23a34645，预算WIP单列；本审计没有编辑仓库、测试、GPU或CUA。范围限定能力提示与一项目作者操作闭环，不扩材质/导入/CPU资格。

## 提示现状

| 项目 | 当前事实 | 结论 |
| --- | --- | --- |
| Material Unsupported | material_document.rs:215–225优先显示source/读/renderer详细error；MaterialDefinitionInspector只显示作者状态、readonly/pending/基线 | 具体core原因会呈现（常为英文profile字串）；不能声称有统一中文能力分类面板 |
| Material/Raster Approximate | material_document.rs:228–267成功仅PBR金属/粗糙/贴图/EV与saved/author/draft来源 | 实时玻璃、Aniso IBL、Sheen LTC环境与SSS包裹余弦没有成功状态近似提示 |
| Recipe Raster能力 | render_recipe_data.rs:150–190列stage/灯组/diagnostic/catcher/grounded/env/camera不可用；成功文字称光栅执行模型/环境而仅保存SPP等 | 实现具体不执行说明；仍没有根据已冻结材质事实指出高级材质实时近似 |
| Feature off | render_recipe_document.rs:57–69根本不创建Trace按钮；controller/render_recipe_author.rs:535–540称采样/追踪质量仅保存 | 功能行为正确；文字未明确“此版本未提供光追预览”，可补一行避免用户找按钮 |
| GUI Off-only | trace_recipe_data.rs:192–199明确拒绝非Off，document trace状态传递error；Inspector capability称当前Off | 已有具体OIDN未接GUI说明，作者值仍允许保存；CLI独立支持不应外推GUI |
| layer组合 | core material_layers.rs:5–20给具体互斥理由，经Material/Recipe预览error展示 | 当前细节可见；中文友好标签可作为提示修饰，不应在UI另复制cap rules |
| 导入Approximate fidelity | Material/Recipe frame无ImportRecord fidelity字段；material_document没有fidelity/loss读取 | 未找到这两页展示import Approximate/loss的证据。导入精度和实时近似须分开；本C2优先实时近似提示，不能推断导入Exact |

最小候选修复（待Root分配）：frontend/asset_preview/src/material_document.rs +对应tests添加基于已接受材质事实的实时近似说明；render_recipe_data.rs/document.rs +对应tests用现冻结Model材质摘要提示同类近似；controller/render_recipe_author.rs把featureOff文案改为明确不可用。GUIOff-only已有提示，仅补明确“保存值不改变，界面不执行”。不新读Project、不新renderer判据、不改变Apply资格。

## 作者链证据

- GUI走ui/material_author.rs:83–96的apply_material_definition，与无窗口controller测试同入口；ui/render_recipe_author.rs把Apply交同controller；controller prepare后执行原prepared command，不直接写作者正文。material_author.rs:731–802与render_recipe_author.rs原prepared写回确认完整baseline/ticket。
- mountedInspector测试证明100次Draft不发Apply、Cancel恢复、一次完整DTO；Workbench tests证明真实EUI输入到Draft/Apply/Save/reopen；Controller与Domain tests证明一次事务、NoChange零历史、Undo/Redo、stale revision/lease/options/cursor、未知/迟到Applied不重放、readonly拒绝。关键文件material_definition_inspector_tests.rs、render_recipe_inspector_tests.rs、ui/material_author_tests.rs:58/345、ui/render_recipe_author_tests.rs:202、project_controller/tests/material_full_author_tests.rs:36/108与render_recipe_author_tests.rs:116/174/275；editor/scene/tests/support/material_definition_actions.rs有真实Undo/Redo/readonly重开。
- 原集成有这些自动组有效运行证据（material-composition.md:104–118、full-acceptance README完整Host901）；本次没有重跑。
- Native历史实际三材质关闭/启用Apply+Save/reopen已通过（material-composition.md:115–117）；V05P实际Recipe X3→3.125 Draft Cancel/Apply/Save/reopen通过（accumulation-precision evidence README）。已有材料质量收尾那次仅保存既有Recipe，不当新参数写入。
- Web实际三材质Raster/Trace64与保存既有项目/销毁页面/reopen/export包比较已通过；full-acceptance README明确没有新增编辑/Apply。后续Web lifecycle也只运行/取消/切换，没有新作者Apply。因此Web新Material+Recipe作者写入、Undo/Redo与重开仍需C2实际闭合。
- 撤权：找到readonly Session实际拒绝，以及frame writable=false、版本/lease/选项改变退休测试；未找到Material/Recipe live Policy revoke→GUI Apply 的直接证据或现有权限编辑动作。不能把只读/换tab/退lease称为真实live撤权；这一细项应限定为现有readonly/lease合同或明确未验，避免新权限UI。

## 一个项目最小Native/Web动作

使用原PR27副本，保留canonical不改；Native与Web各一份可写QA副本/独立profile。两侧做相同行为，不需新增材质或sampling override：

1. 打开AnisotropicMetal材料与Recipe，确认成功状态/近似提示；切Raster/Trace完成原128²64SPP，记录状态。FeatureOff构建只检无Trace按钮与明确文字，不重做GPU。
2. 材料rotation小幅合法Draft，确认author/cursor/history不变，Cancel恢复；同参数再Draft/Apply，确认一次事务。Undo/Redo恢复/重做该唯一作者变化（Save的独立历史项不要混算）。
3. 在该材料Draft增加Sheen活动权重，确认具体互斥Unsupported与原作者保留，Cancel；无需把不支持组合加入正式作品。
4. Recipe exposure或camera.x Draft→Cancel；再camera.x3→3.125 Apply一次。临时选择OIDN显示GUI仅Off的明确不可用与作者值保真，Undo回Off后继续原64；不把GUIOff-only失败当CLI未支持。
5. Draft未Apply时通过原Project Command创建临时目录使PR变化，确认旧Draft退休或旧Apply拒绝、没有第二材质/Recipe修改；Undo目录。readonly reopen确认编辑/Apply拒绝。没有现成live revoke UI就不伪造这项通过。
6. Save，正常退出/销毁Web页面与WASM，正式重开同项目而非重新导入；确认两个预定字段、原材质九块/七贴图/模型与环境引用完整。Web正式export前后应出现这两作者字段及合理publication/history变化，不能要求新编辑包仍与canonical字节相等。

如果Root只需最小缺口补验：Native已有编辑证据，重检提示与一次Material/Recipe写回即可；Web必须执行上述新写入闭环。冲突/readonly与迟到/unknown outcome可以引用现自动证据，不新增复杂后台场景或权限编辑器。

## 可复用现有QA

- canonicalPR27：/Volumes/App/codex/Cell-raytrace-qa/rt6/advanced-materials-integration-01/native-project/enabled-checkpoint-01/AdvancedMaterialsEnabled.cell（实际10资产、3材质/Model/Recipe+HDR，原128²64seed0深度32/Off）。
- 原Native已编辑副本：/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05p/native-observed-02/AdvancedMaterialsNative.cell（Recipe.x已3.125，不能当x3基线）。
- Web同原171file fixture：/Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01/fixture/AdvancedMaterialsEnabled.cell；manifest同目录父级fixture-manifest-01.json。
- 现成strictCORS读取server脚本：/Volumes/App/codex/Cell-raytrace-qa/rt6/web-shared-promise-queue-closure-01/serve-fixture-01.py，原18110 fixture URL；这里只核实文件存在，未启动server或浏览器，不宣称端口当前在线。
- 本C2新运行输出建议全部放此目录native/web子目录，canonical/checker/原质量门不改。
