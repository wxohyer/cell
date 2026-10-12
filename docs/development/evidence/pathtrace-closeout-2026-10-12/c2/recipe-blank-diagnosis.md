# Recipe 空白的最小定位与修复

基线 e2fb532c + C2 candidate-02。Root Native 实测：未保存 Aniso Material Apply/Undo/Redo 后，打开浮动引用该材质的 Recipe，配方作者正常、读取已消费、Raster空白；重新读取及Recipe Draft/Apply不能恢复；Save后恢复。这一窗口事实由Root记录，本代理没有操作UI/GPU。

## 根因与保留边界

`app/cell_editor/src/render_recipe_input.rs::floating_clean` 明确拒绝浮动模型/材质/纹理有未保存作者修改；只有完整依赖闭包的保存版可供本预览消费。原错误为“浮动模型/材质/纹理依赖有未保存作者修改；本预览仅消费保存版，作者状态保持”。全引用闭包（包括固定Model内的浮动Material子引用）执行同一检查。`actual_project_floating_dirty_dependency_unavailable_but_explicit_pin_is_preserved` 通过真实Project Command制造dirty，断言Unsupported且作者状态不变，并核真正显式pin仍使用保存版本。

feature-off CPU入口、异步读取、Controller安装、Document身份/候选匹配、Raster encode均没有被pathtrace cfg排除；两条feature-off正式Workbench作者/Draft/Cancel与浮动Model/HDR CPU测试通过，见 recipe-blank-diagnosis-01.log。

真正显示缺陷：`RenderRecipeDocument::sync`先接收读取错误并invalidate预览，而Host随后同帧`sync_recipe_candidate`调用`set_candidate`，无条件以当前配方/capability覆盖错误。用户只看到空白与泛化文本。

## 最小修复

`RenderRecipeDocument::set_candidate`在Raster分支追加现有`preview.error()`（失败或准备状态）；不额外查询Project、修改资格、自动保存、修改作者值或采样。Trace模式不追加Raster旧状态。已有Document CPU回归增加same-frame错误保留、候选/作者仍存在、无可显示key，以及成功清理后不留下粘滞错误的断言。

同时修复既有feature-on Workbench测试对旧提示“光追模式执行”的过时断言，改为当前明确的GUI原始采样/Off文字。没有改动Trace逻辑。

测试命令/结果见 recipe-feedback-fix-result.json 和 recipe-feedback-fix-01.log；最终重建后须由Root实际验证未保存依赖错误可见、Save后恢复，以及原Native/Web作者闭环。candidate-02不能作为此次新提示修复的运行验收来源。
