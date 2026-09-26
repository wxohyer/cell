# Cell Editor 补全施工 P5：UI 声明式文档切片

承接 [P3 稳定动态字段基础](cell-editor-modularization-p3-2026-09-26.md)。
P5a 把 UI 编辑器的实时文档三层结构写入
[`frontend/ui/ui/document.eui.xml`](../../frontend/ui/ui/document.eui.xml)：
`ViewportTools` 内容为原 `UiAuthorCanvas` 叶，顶层 `AnchorPanel` 承载原
`UiAuthorToolbar` 浮动工具叶。`UiDocument` 在当前 Workbench 主题下实例化
已解析模板，每个 Tab 保留独立的控件 ID、作者预览资源和模板元数据；
`cell_editor` 现在只装配该前端文档实例及授权回执。

当前 Apple M4/Metal、1600×1000 夹具通过 GPU validation。P0/P5a 同一画面
中，UI 文档视口 621,256 像素、左侧组件区 170,940 像素、选中 Button 时
右侧 Inspector 283,200 像素逐像素一致。
`ui_editor_frontend` 58 项通过/1 项显式忽略，`cell_editor` 文档 Tab/分屏
14 项、层级操作 6 项通过，wasm 目标编译通过。

本切片只声明外层结构：UI 工具按钮仍在 `UiAuthorToolbar` 专用叶内，
Hierarchy/组件库与父 Slot Inspector 的动态字段也待转成可阅读模板；
P5 未完成。真实 Native/Web 输入、IME 与响应长尾仍按各平台门禁验收。
