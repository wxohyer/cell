# Cell Editor 补全施工 P2：Scene 固定界面与所有权纵切

承接 [P1 三层文档与主工具栏](cell-editor-modularization-p1-2026-09-26.md)。
P2 的第一可回退切片将当前 Scene 的变换条、视角条、导航与显示设置固定工具区
放入 [`frontend/scene/ui/document.eui.xml`](../../frontend/scene/ui/document.eui.xml)
的同一个 `AnchorPanel`。每个工具的大小、边距、锚点与叠放顺序现在都能从文档
模板读取；其专用动作与绘制仍由 Scene 前端叶控件负责。原先仅供程序式添加
固定条的 `scene_tools::add_strips` 已删除，工具条 ID/动作继续绑定到每个文档实例。

P0/P2a 同一 Apple M4/Metal、1600×1000 Scene 夹具通过 GPU validation。
主工具栏 98,550 像素、显示设置条 9,735 像素、整个视口 621,256 像素，
以及变换/视角条裁剪区均逐像素一致。直接从新文档模板搭出的禁用工具
悬停/指针回归通过，保留禁用提示与画布不抢相机拖动的行为。
`scene_editor_frontend` 23 项通过/1 项显式忽略、`cell_editor` Scene 49 项和
文档 Tab/分屏 14 项通过，wasm 目标编译通过。

本切片尚未迁移 Scene Inspector 的 app `SceneUi`、Hierarchy/特效绑定对话框、
领域命令请求规划或文档生命周期 provider；P2 完整退出需要后续独立阶段。
真实 Web/macOS 输入和性能长尾也不能由离屏截图代替。

## P2b 显示设置表单结构

Scene 的“显示设置”折叠组、滚动区域、各行标签、Select/InputNumber/Checkbox
与状态文字已写入 [`frontend/scene/ui/display.eui.xml`](../../frontend/scene/ui/display.eui.xml)
及 [CSS](../../frontend/scene/ui/display.eui.css)。解析后的模板由 Scene 前端复用；
每个 Scene 文档保留自己的控件 ID、动作映射与主题元数据。`DisplayIntent` 的范围
校验与预览请求语义未变，Host 只继续提供单一 Scene 预览和资源读回。

折叠状态的完整 Scene 视口与 P0 截图逐像素一致，Metal 验证通过。新增的
[展开态当前程序截图](evidence/cell-editor-modularization-p2-2026-09-26/display-expanded.png)
显示预设、着色、直接光与曝光等原字段在原位置的可滚动面板；P0 没有展开态
截图，因此这张图是本切片的可视检查，不能声称相对旧展开态逐像素一致。
真实窗口的滚动、输入和 IME 仍需 Native/Web 验收。
`scene_editor_frontend` 23 项通过/1 项显式忽略，`cell_editor` Scene 49 项与
文档 Tab/分屏 14 项通过，wasm 目标编译通过。
