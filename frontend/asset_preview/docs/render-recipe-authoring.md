# Recipe 作者前端

`registration::RENDER_RECIPE` 贡献独立 `EditorKind::RenderRecipe`、文档 chrome 与
Workbench Inspector Tab。Inspector id前缀为 `rr-`，不复用Material/Scene的控件或作品正文。

## 统一候选

`RenderRecipeInspector` 只有一个完整 `AuthorRecipeDefinition` Draft，包含source、environment
和原camera/trace/output/stage/lighting五组 settings。相机origin保持f64，position/optics等按
原f32合同验证；有限f64到f32越界拒绝，不clamp；宽/高/SPP拒绝小数与越界。
相机origin经已有f64位词codec进入命令。InputNumber显示格式不替代原始作者值；进入编辑
使用EUI已有的完整数值编辑缓冲。未展开参数、显式nullable与自定义完整Stage/Studio不会被重建。

目前可操作：Model和HDR来源选择、固定相机frame/optics、环境强度/旋转、输出二维尺寸/SPP/
曝光、八种Stage与八种Studio预设。预设选择保存完整生成参数，其他修改保留自定义内容。
None来源显式保存，永不制造AssetId；Renderer不支持或尚未接入能力由Host提供说明，表单仍保存合法参数。

## Host API

`RecipeInspectorFrame` 借用当前授权ProjectAuthorDocument，携带Project/Asset/ProjectRevision、
`RecipeViewLease(session_generation,view_generation)`、writable/pending/error、Model/HDR选项、
options_generation与消费capability说明。选项是完整AssetRef+展示label，数组key仅临时控件选择。
Host负责真实kind、权限、exact pin和环境角色；frontend不自报Principal，Domain仍再次验证。
列表上限各256、label512bytes；来源、选项顺序/版本、权限、body owner或视图lease变化均退休旧输入。

`new(BuildOutput)` 从共享Workbench contribution定位容器；`sync` 更新同一UiScene的keyed rows；
`action`只接受UiAction，数值Begin/Update/Confirm建立租约；`cancel_draft`对应统一取消意图。
`outputs_mut`交给Workbench主题更新。稳定author owner只decode一次，完整定义缓存为Arc；
100次同baseline Draft sync不重解码、不重建Widget或写Project。缓存不提供权限与作者权威。

`RecipeInspectorDecision::Apply(RecipeApplyRequest)` 为一次完整确认；请求绑定full root SemanticRef、
Project/Asset/原PR/作者rev/viewlease/options_generation和整个Definition。semantic_request生成唯一
render_recipe.definition_set / render_recipe.definition Object；prepare复用已有SessionPort与原baseline。
Host先重新验证当前Session/View lease与授权选项generation，再prepare/apply，始终消费真实命令回执。

`complete(version,lease,result)`只更新presentation：Applied等待新author，NoChange无候选事务；
同baseline Rejected恢复完整Draft，pending退出不丢候选；目标/权限/版本失效仍退休。
Unknown保留原submitted且禁retry，等Host恢复真实结果。迟到Applied即使complete返回false也必须由Host消费。
取消仅取消未提交Draft，不撤销已确认请求，没有第二份Session/Undo/持久化。

`preview_candidate`只读借用完整合法Definition，显式Author/Draft/Submitted、完整version/lease与
临时generation；数值segment取消恢复整个Definition并增代，Begin/Apply/已知回执的阶段转换、
完整取消、来源/nullable/projection选择和options变代也退休旧candidate。相同version/lease/generation
不会对应不同Definition。Applied尚未取得新author时为None。它不是保存快照、Blob或资源授权。

## Document 与消费边界

`RenderRecipeDocument`提供ViewportTools、独立ExternalImageId、重新读取意图与当前来源反馈。
PreviewProjectPort新增request_render_recipe_author与render_recipe_author_frame，默认返回Unsupported，
retry_render_recipe_author默认转request；显式重新读取走独立retry意图，Host解除缓存错误并重读，
常规sync继续复用request兴趣，避免每frame I/O。
旧Host继续编译。Document不会将Material或旧Saved模型伪装成Recipe输入；读取失败/隐藏时资格清空，
set_candidate只接受当前完整version/viewlease，不读Project、不改作者。

Document现在接入[Recipe光栅预览](render-recipe-preview.md)，复用现StaticSceneRenderer；
Host提供原Session冻结的Model+Env输入与独立完整baseline，前端不新建授权或Project读写。
已支持与未消费参数分别反馈，Renderer实际安装/清除由完整key过滤。CPU paint与离屏GPU不代表
Native/Web窗口验收或配方已经消费全部字段。

## 验证

`cargo test --locked -p asset_preview --no-default-features --lib render_recipe`：完整Definition通过正式
reducer、所有预设、精度/范围、Draft/取消/Rejected/Unknown/late receipt、身份/权限/选项退休，
23数值Widget真实layout与CPU字形绘制、默认Unsupported与Document资格、注册/facade。
受影响的旧PreviewDocument chrome测试也单独检查；共享/Web需wasm check。
实际App、键盘/鼠标、保存重开和GPU/窗口视觉仍需Host独立验收。
