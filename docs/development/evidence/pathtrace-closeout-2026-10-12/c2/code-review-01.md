# C2 最小代码差异独立只读审阅 01

审阅基线HEAD `e2fb532c22b7ced42edec129deab691d16f4fbb7`，下列SHA是审阅中的源码快照，owner仍在补CPU/布局；不是最终封存证书。没有修改源码，未执行Cargo/GPU/UI。范围仅提示来源、错误优先和状态区布局，无架构扩展。

## 发现

### P2：固定状态区不足以容纳新文本，长行也没有自动换行

位置：`frontend/asset_preview/src/material_document.rs:88`、`:265`；`frontend/asset_preview/src/render_recipe_document.rs:79`；`frontend/asset_preview/src/render_recipe_data.rs:113`。

Material成功文本新增到至少4行（参数、一个近似、贴图/EV、导航和来源）。Label font11采用默认line_height约1.571与上下padding6，4行需要约75px，固定72px已不足。可合法保存的多个活动作者块会生成更多行。Recipe底部固定112px，模型可能同时包含Solid、Thin、Aniso、Sheen、SSS五类不同材料：近似最多5行，加候选/能力基础3行需要约144px。未引入基于内容的尺寸或滚动。`eui/src/widgets/label.rs:135/278`的TextLayoutOptions未传max_width（默认None，`eui/src/font.rs:62`），状态文本不会因窄窗口自动换行。结果可能在状态区外溢或受父级裁剪，长错误/featureoff文案也可能横向不可读；仅增高不足以保障状态区可读。

现新增测试`material_document_overlay_tests.rs:160`丢弃返回的真实Widget树，仅断言document.message行数，不证明实际挂载高度/滚动/窄宽可见。`render_recipe_preview_tests.rs`为数据层文本测试，也不覆盖布局。

**最小建议已发Root/owner：**仅在两个Document底部用现有`eui::widgets::ScrollView::with_content(Box::new(status))`，保留Label id及固定有限bottom高度，set_padding(Vec2::ZERO)；双轴默认允许，Label改文字时保证scroll measurement invalidated。现接口在`eui/src/widgets/scroll_view.rs:84/125/151/188/211`，无须修改公共Label/UI框架。补真实挂载窄宽/多行overflow滚动范围断言，实际Native/Web短验观察即可。发现已交owner修复，此01不宣称已关闭。

## 源码核对通过的边界

- **Material选择当前事实：**`:250`优先仅接受`source_status.eligible`的overlay.metadata，Definition overlay为当前完整候选metadata；Scalar overlay只改base参数，其原metadata扩展不变。无可用overlay才用effective_input根metadata，不重新读Project、JSON或写作者字段。`preview_source_status`事前校验actual input/lease/root/render source，失败先reason；新增提示不跳过校验。
- **错误优先：**Material `:215–228`的source reason、read error、render error、resourcePending分支都在成功近似提示之前。Recipe `raster_capability_text`仅在原capability.ready后追加，不改变`capability()`任何判据；Document原preview_error及actual renderer错误反馈路径不变。未发现本次diff隐藏Unsupported或把错误改成成功的P1。
- **提示用途：** helper只观察冻结MaterialAsset已有活动块；沿原is_enabled关闭语义。所有文字常量bounded并去重（Solid/Thin各一、Aniso/Sheen/SSS各一），无用户自由字符串复制或第二渲染/权限规则。不是admission入口，不清Missing。
- **作者字段：**App变更只有frame.capability文案与纯状态回归；Renderer/shader/Command/Definition未修改。缺feature明确Trace不可用；有feature说明GUI只执行Off，保存OIDN不自动改写。README分别说GUIOff与NativeCLI可选OIDN，未授GUI OIDN/导出/普通视口Trace。
- **测试缺口（建议，不另立重大风险）：**新增Material测试只覆盖Saved根；应至少追加eligible完整Definition overlay在base无活动但Draft活动/关闭时的提示切换与原根不改断言，防止将来提示退回baseline。当前实现对该事实选择是正确的，不把缺单测当生产bug。

## 验证范围

当前CPU仍由owner执行；本代理不宣称任何新增测试pass。除P2布局外未发现新的P0/P1阻断。owner修复后须针对最终source复核并更新证书，现快照不能冒充最终候选。无必要扩大344/901/GPU矩阵，原shader/作者质量门保持。

## 审阅源码SHA快照

- `app/cell_editor/src/project_controller/render_recipe_author.rs`: `131da7e1d1bb0a202132179a052e437a6e118e054f435f322b2c1c5b63e71404`
- `app/cell_editor/src/project_controller/tests/render_recipe_author_tests.rs`: `04f51bf8ba07449c5099073566e0669521bad3ef67700e6d2d558d5092723691`
- `frontend/asset_preview/src/material_document.rs`: `12accaf3f68b0213c2a36a7bdae6c963e6247ea805238fea15b1354d679e5197`
- `frontend/asset_preview/src/material_document_overlay_tests.rs`: `3798cb1d37f104c0f0409121b801b0b4044869a60898731b2bad82c6d7f30590`
- `frontend/asset_preview/src/render_recipe_data.rs`: `494a911c587e51a3f22fce70123a3e2e4bd6e67c3e1023df448c0d2be47d6809`
- `frontend/asset_preview/src/render_recipe_document.rs`: `e1a9e866d1a440e36966af86e380b628e7bc7e354a5aff97e28113f28166b486`
- `frontend/asset_preview/src/render_recipe_preview_tests.rs`: `d61f733a113d85cf46cac868dde72c543bd99e26f227d239ab1ea60c39fca33b`
