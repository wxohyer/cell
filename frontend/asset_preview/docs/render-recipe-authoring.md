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
曝光、五项光追质量参数、八种Stage与八种Studio预设。预设选择保存完整生成参数，其他修改保留自定义内容。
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

`has_unconfirmed_draft` 只报告临时字段segment、完整Draft或尚未确定完成的submitted请求。
Workbench 用此提示暂停普通自动保存，避免其他已确认修改的定时发布推进当前表单基线、
间接退休尚未确认的配方候选；结束交互后沿共享静默期恢复自动保存。恢复日志仍照常同步，
显式保存、授权、身份校验和实际 Command 回执仍由 ProjectSession 决定。提示不形成作者正文或历史。

`RecipeInspectorDecision::Apply(RecipeApplyRequest)` 为一次完整确认；请求绑定full root SemanticRef、
Project/Asset/原PR/作者rev/viewlease/options_generation和整个Definition。semantic_request生成唯一
render_recipe.definition_set / render_recipe.definition Object；prepare复用已有SessionPort与原baseline。
Host 先重新验证当前 Session/View lease 与授权选项 generation；默认 Cell Editor 以原作者 cursor
调用 `prepare_session_edit` / `apply_prepared_session_edit`，始终消费真实命令回执。
确认返回 `AcceptedInSession`，显式 Save 才发布；PublishedOnly 仍使用其正式发布计划入口。

`complete(version,lease,result)`只更新presentation：Applied等待新author，NoChange无候选事务；
同baseline Rejected恢复完整Draft，pending退出不丢候选；目标/权限/版本失效仍退休。
此处 Applied 是表单完成反馈，也用于 Host 已确定的 AcceptedInSession，不代表耐久发布。
Unknown 保留原 submitted 且禁 retry，等待原 Session 的确定结果；会话接受未知不制造 durable
ticket，也不能使用发布恢复重置历史。迟到接受/发布回执即使 complete 返回 false 也必须由 Host 消费。
取消仅取消未提交Draft，不撤销已确认请求，没有第二份Session/Undo/持久化。
保存及 Undo/Redo 后，Host 的原作者读取通道重新取得正文、cursor、saved revision 与 dirty 状态，
使仍打开的表单刷新到实际作者版本。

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
28数值Widget真实layout与CPU字形绘制、默认Unsupported与Document资格、注册/facade。
受影响的旧PreviewDocument chrome测试也单独检查；共享/Web需wasm check。
实际App、键盘/鼠标、保存重开和GPU/窗口视觉仍需Host独立验收。

## 光追质量参数

原23个数值索引保留，追加最大反弹数（1–32）、漫反射反弹数（0–32）、光泽反弹数（0–32）、
轮盘起始深度（0–32）和每批像素数（1–1048576），合计28个数字控件。轮盘0沿现正式作者
validator合同，不修改schema或把原0改成1。整数显示、step=1，但文本输入不会被偷偷取整。

新增五控件不设置会先clamp输入的Widget min/max；Inspector 的设备无关数值意图先检查finite、fract和
字段范围，非法值明确拒绝；确认仍经正式领域reducer校验。非法ValueChanged保留最后合法Draft；Widget已结束的非法
EditConfirmed对全部28个数值字段结束对应segment并恢复最后合法显示，保留先前合法完整Draft，
不让后续Apply或其它字段因过期segment卡住。尺寸/SPP小数、相机范围和五项质量参数共享
这一恢复合同；非法ValueChanged仍保持本次编辑租约。真实Widget、正式reducer及双端实际
操作见[审查修复记录](../../../docs/development/path-tracing-audit-fixes-2026-10-18.md)。

所有质量参数沿同一完整DefinitionDraft与一次definition_set确认。不自动联动反弹数或轮盘
深度，不代用户提高参数，不改相机/source/environment或未展开设置。feature-off仍允许
编辑并保存；caption明确“这些参数用于光追；光栅预览保留设置。”新增控件不代表薄片或
透射渲染已实现。消费能力由Host/Renderer如实提供。

CPU回归覆盖真实Widget一次update的所有actions按序分发（包括EditStarted/Changed/
Submitted/Confirmed）、小数/越界拒绝后恢复和再输入确认、合法轮盘0与最大batch、完整
领域reducer输出与编码重解码、28真实bounds/数字字形、100次新质量scalar更新复用rows/已解码作者、
取消/身份退休/Unknown保提交。GUI实际输入和保存重开仍由App独立验收。
