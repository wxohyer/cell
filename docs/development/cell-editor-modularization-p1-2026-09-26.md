# Cell Editor 补全施工 P1：静态模板与模块合同

承接[P0 当前运行基线](cell-editor-modularization-p0-2026-09-26.md)。P1 拆成两个
可单独回退的切片：P1a 建立已有 EUI Builder 的挂载/主题基础，P1b 让 Scene
文档工具层成为第一个生产模板消费者。未完成的模块生命周期/Inspector provider
合同继续在后续切片中核验，不因共用类型出现就提前标记 P1 完成。

## P1a 静态解析与同场景主题基础

`editor_ui_shared::ParsedTemplate` 持有一份不可变 UiDocument/StyleSheet 与模块、
模板、版本身份；同一份解析结果可构建两个独立 View 的 `TemplateInstance`。
实例继续使用 EUI `BuildOutput` 保留局部 XML ID、命令和绑定，并在当前 Workbench
主题下构建。EUI 的 `set_theme_with_mounted_outputs` 先为主输出和所有挂载输出预检
token/样式，成功后统一更新同一 UiScene；未引入另一个运行时或 CSS 实现。

验证：`editor_ui_shared` 3 项、`eui` 534 项通过/1 项显式忽略；双实例同名 XML
ID 对应不同 WidgetId，命令不串，挂载后深浅主题都更新；同值 TextInput 绑定保留
光标。`cargo check --locked -p cell_editor --target wasm32-unknown-unknown` 通过。
这些测试未覆盖跨文档选择的活动 IME、动态行增删和真实窗口，分别留 P3 与 P9。

P1a 只提供基础能力，尚没有生产 Scene 文档调用 `ParsedTemplate`。

## P1b Scene 主工具栏生产接入

Scene 文档当前实际运行的主工具栏按钮、时间轴、片段时间、倍速与循环选择已写入
[`frontend/scene/ui/toolbar.eui.xml`](../../frontend/scene/ui/toolbar.eui.xml) 和
[`toolbar.eui.css`](../../frontend/scene/ui/toolbar.eui.css)。模块按线程缓存解析后的
`ParsedTemplate`，每个文档在当前 UiScene 主题下实例化一次，保留命令/绑定元数据；
原浮动 `EditToolbar`、变换/导航锚定区及显示设置区仍复用现有 `ViewportTools`。
通用 `EditToolbarButton` 工厂继续调用与旧 Rust 建树相同的按钮样式，按钮顺序、
图标与命令现在由 XML 明确列出。

Scene 首个生产模板不改变作品状态、Author Command、Tab/分屏或 GPU 提交。
`EditorDocuments` 只注入活动主题、保留每文档模板，并使用模板命令元数据核对主
工具栏路由。下一切片继续把 `ViewportTools` 外层与其它锚定工具声明到文档模板；
当前 P1 仍不具备完整的注册工厂/Inspector provider 生命周期。

当前代码的 Metal/1600×1000 Scene 夹具通过 GPU validation。P0/P1b 同一画面解码后，
主工具栏 x=324–1053/y=75–209 的 98,550 像素和显示设置条 x=985–1279/y=195–227
的 9,735 像素均逐像素一致。首次对比发现时间标签由旧 `Label::new` 的白色变为
声明式主题文字色；在 Scene CSS 显式保留原白色后复测为零差异。
`scene_editor_frontend` 23 项通过、1 项显式忽略；`cell_editor` 场景回归 49 项与
文档 Tab/分屏 13 项通过。wasm 目标编译通过。真实 Native/Web 输入及三域
长尾响应仍按 P9 门禁验收；离屏图不代替真实窗口。

## P1c Scene 三层文档模板

[`frontend/scene/ui/document.eui.xml`](../../frontend/scene/ui/document.eui.xml)
现声明 `ViewportTools` 的 Content、ToolLayer `AnchorPanel` 和主浮动工具区。
`SceneViewport` 与 `SceneToolbar` 是接入实际外部图像和已解析工具栏的专用叶；
每次打开 Scene 生成独立图像/WidgetId，Host 保留文档和工具栏的模板命令元数据。
变换条、导航和显示设置仍用同一个 `ViewportTools` 上的现有锚定接口追加，
它们的进一步声明及模块生命周期/Inspector provider 留后续纵切。

当前源码的完整 Scene Metal 截图夹具通过 GPU validation。P0/P1c 同一像素
对照：主工具栏 98,550 像素、显示设置条 9,735 像素和整个视口矩形
621,256 像素均零差异。`scene_editor_frontend` 23 项通过、1 项显式忽略；
`cell_editor` Scene 49 项及原文档 Tab/分屏 13 项通过，wasm 目标编译通过。
新增双 Scene Tab 主题切换回归通过：两个文档保留各自工具 ID、声明式时间标签颜色
和正确的导入命令路由。真实窗口输入与长尾性能仍未在此切片验证；离屏图只证明
静态渲染和现有夹具下的绘制。
