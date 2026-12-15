# 渲染配方编辑

`RenderRecipeInspector` 编辑一份完整 `AuthorRecipeDefinition` Draft，
通过 `registration::RENDER_RECIPE` 提供独立文档与 Workbench 属性页，不复用 Material/Scene 正文。
源码：[表单](../src/render_recipe_inspector.rs)、[文档](../src/render_recipe_document.rs)。

## 模块与类型

| 类型 | 职责 |
| --- | --- |
| `RecipeInspectorFrame` | Host 提供已授权作者正文、权限、来源选项、代际和消费能力说明 |
| `RecipeAuthorVersion` / `RecipeViewLease` | 项目/资产/修订及会话、视图租约 |
| `RenderRecipeInspector` | 来源、环境及 camera/trace/output/stage/lighting 五组设置的完整 Draft |
| `RecipeApplyRequest` | 冻结原身份、cursor、选项代际和完整定义的一次确认 |
| `RecipePreviewCandidate` | Author/Draft/Submitted 的只读候选，绑定完整版本、租约和候选代际 |
| `RenderRecipeDocument` | 文档工具、来源反馈与预览接入；不负责项目 I/O |

## 字段范围

提供 Model/HDR 来源、固定相机 frame/optics、环境强度/旋转、输出尺寸/SPP/曝光、
光追质量参数及八种 Stage、八种 Studio 预设。修改普通字段保留未展开、自定义及 nullable 设置。
None 来源显式保存，不制造 AssetId；预设保存完整生成参数。

相机 origin 保持 f64，position/optics 等按原 f32 合同验证；越界或非有限转换拒绝，不夹取。
28 个数字控件包含最大反弹 1–32、漫反射/光泽反弹及轮盘起始深度 0–32、
每批像素 1–1048576；宽/高/SPP 和整数质量项拒绝小数，不偷偷取整。
非法编辑恢复最后合法显示，保留已有合法完整 Draft，不让过期数值 segment 卡住后续 Apply。

## 草稿、授权与回执

`sync` 按稳定键更新同一 UiScene；未变 baseline 不重解码或重建控件。
来源选项最多各 256 项、标签 512 字节，真实种类、读取权限、精确 pin 和环境角色由 Host/领域再次验证。
原身份、正文 owner、选项顺序/代际、权限或视图租约变化退役旧输入，不把新来源借给旧候选。

连续输入只改变 Draft。Apply 发出一次 `render_recipe.definition_set`，
Host 使用原 cursor 进入 `prepare_session_edit` / `apply_prepared_session_edit`；
默认先 `AcceptedInSession`，显式 Save 才发布。PublishedOnly 保留正式发布路径。
交互提示可暂停普通自动保存，结束后沿既有静默期恢复，恢复日志照常同步。

Cancel 只取消未提交值；Unknown 保留 submitted、禁止重试，等待原 Session 确定结果。
表单 `Applied` 是完成反馈，不等于耐久发布；迟到回执即使当前表单不接受仍须由 Host 消费。
保存、Undo/Redo 后通过原作者读通道刷新正文、cursor、saved revision 和 dirty。

## 预览与验证

`PreviewProjectPort` 的作者读取/重试/预览方法是窄 Host 边界，旧 Host 默认 Unsupported。
显式重读与每帧 memoized 兴趣分开，避免逐帧 I/O；完整 baseline、候选与租约决定显示资格。
手动重读被拒绝时，工作台通过 Message 提示原因。预览区继续显示当前来源、加载状态和渲染诊断。
配方参数可保存与当前渲染器能消费分别判断；feature-off 仍可编辑光追质量，并明确说明光栅只保留设置。

- [光栅预览](render-recipe-preview.md)：固定相机、Model/HDR 与输出显示。
- [文档光追模式](trace-recipe-document.md)：工具栏、预算、调度与退休。
- [光追生产者](trace-recipe-preview.md)：有限任务编码、回读和来源归属。

```bash
cargo test --locked -p asset_preview --no-default-features --lib render_recipe
```

验证精度、完整请求、取消、Unknown、身份退休和真实控件动作；CPU/离屏结果不代替 App 输入与保存重开。
