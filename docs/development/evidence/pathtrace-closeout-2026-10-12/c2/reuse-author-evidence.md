# C1/C2 作者链证据最短复用清单

只读核验，基线观察 `e2fb532c`；没有运行 UI、Cargo、GPU或修改源码。JSON记录来源实际SHA及原证据范围。

## 能复用什么

| 证据 | 已有真实覆盖 | 当前有限收尾边界 |
| --- | --- | --- |
| C1 `schema-feature-off-01.log` | 当前15项纯作者schema，包括九扩展、七用途引用、禁用保值、透射/体积字节往返 | 不是正式应用feature-off编辑保存重开 |
| `rt5/runtime-source-admission/native/native-proof.json` | features=[]，实际HDR配方Raster、重读、正常退出 | 没有新作者Apply/Undo/保存重开记录 |
| `rt5/material-draft-host/native/native-proof.json` | 正式GLB cutout导入；普通PBR roughness草稿、IOR Unsupported/Cancel；精确base_color Texture、Mask/UV/双面Apply、保存重开 | 包features=[pathtrace]；不能称feature-off包验收 |
| `rt6/advanced-materials-integration-01/native-project/{disabled,enabled}-checkpoint-01/*-acceptance-proof.json` | 三材质分别权重关闭保存重开PR23、恢复启用保存重开PR27，完整作者比较 | “材质关闭”与“编译feature-off”是两回事；无普通PBR贴图作者声明 |
| 原Domain/Controller/Workbench回归 | 一次事务、NoChange零历史、100 Draft更新不动History、Cancel、旧基线/lease/options/cursor冲突、UndoRedo/只读保存重开 | 真实Native/Web设备输入仍与CPU分列，不重跑全901/344 |
| 原Web full-acceptance保存重开 | Save既有值、销毁页面后重开同一IndexedDB项目、包全字节不变 | 原文明确无新参数Apply；C2若含Web新作者需一条实际闭环 |

## 正式入口和当前项目能否加普通PBR贴图

**已有正式选取/新增绑定UI。** `material_definition_form.rs:5/71/437/607`七用途都有来源Select（如`ma-texture-base_color-source`），可无贴图、当前浮动或固定保存pin；首次选来源在Draft加入`existing_id=None`，Apply由Project分配持久ID。`material_author.rs:973`只列当前授权`AssetKind::Texture`，并核PR/cursor；`ui/material_author.rs`把完整候选交同一`apply_material_definition`。GUI无需编辑JSON或手写ID。

**当前CloseoutMaterials只有一个rgba16_float HDR环境纹理，三Material绑定均空。** 该HDR不满足普通PBR rgba8/sRGB baseColor显示路径（`render/src/three_d/material_updates.rs:257`），三个活动高级材质也不能作为任意纹理支持证明。可保存合法引用与可渲染是不同资格；不能靠选环境HDR授普通贴图成功。

**“导入图片”入口确实存在，但导入PNG/JPG得到Image。** `command.rs:102/156`及`project_controller/images.rs:151`走正式`ProjectCommand::ImportFiles`；`project/src/transaction.rs:1061`明确SourceImage仍`AssetKind::Image`，非`Texture`。因此普通图片不会出现在Material Texture候选；未找到直接PNG/JPG→celltexture的普通PBR转换按钮或创建Material/Texture专属菜单。不能误称图片导入可完成该链。

**最短现成选择：**打开已有`/Volumes/App/codex/Cell-raytrace-qa/rt5/render-recipe-app/RecipeAuthorQA.cell`的独立QA副本；cutout导入资源位于`Content/import-01a118be9cec7e61b8f5ffddd455ebd7/import-01a1198ae6c878f1a98e64fb05781c52/`，`resource-0000.celltexture`、`resource-0001.cellmaterial`、`resource-0002.cellmodel`现存。原native-proof的base_color精确pin与UV0.25已被正式保存，避免重新造来源。若必须在当前项目添加，正式File→导入GLB会生成普通Texture/Material，再打开该普通Material、选Texture精确保存版即可；本次没有启动该动作。

## 最短实际缺口

1. Native feature-off当前包：同扩展项目Raster、一个合法Draft→Cancel→Apply→UndoRedo→Save/退出/重开；确认改动字段以及未改扩展/引用/身份。不能只借15schema授界面往返。
2. 贴图若要求当前实窗：复用cutout项目副本，一用途固定pin选择→Cancel再Apply→UndoRedo→Save重开，核pin/新绑定ID/UV/sampler；普通Material展示即可，保持原高级材质质量项目/门限不动。无需七用途全部重跑。
3. Web新增作者闭环若仍属C2：一Material+一Recipe新字段Apply/UndoRedo/Save，销毁页面后正式打开注册项目；旧save-only证据不能代替。冲突/readonly优先复用现CPU回归，无live撤权UI不制造新权限研究。

### 精确回归落点

- `app/cell_editor/src/ui/material_author_tests.rs:58`：100Draft更新与Cancel不增加History，Apply增加一次；`:152`正式Workbench确认、Save与History；`:345`完整Optics/Alpha/双面一次确认重开。
- `app/cell_editor/src/project_controller/tests/material_full_author_tests.rs:36/108/138`：完整作者DTO、NoChange零历史、旧lease/options/指纹/cursor拒绝、Unknown保留ticket不重放。
- `editor/scene/tests/support/material_definition_actions.rs:45`：七用途完整引用/身份/顺序、正反Diff、UndoRedo、Save/只读重开；`:386`身份/预算/取消原子。
- `docs/development/evidence/material-draft-preview/README.md`、`render/docs/material-composition.md:104`和完整Host901日志是历史实际执行来源；本轮未再跑。

保持原11项Missing及产品扩展边界，本清单不授完整RT5/RT0–RT9完成。
