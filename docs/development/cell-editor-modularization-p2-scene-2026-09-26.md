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
