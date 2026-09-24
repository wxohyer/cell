# Cell Editor 模块化 M3：UI 前端视图下沉

2026-09-25。M0 的[当前运行画面](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)
仍是唯一 UI 外观基准。本切片把已有 UI 作者视图和预览原样迁入正式前端包，
不根据历史设计稿改动控件布局或颜色。
先迁 UI 是因为其视图仅经共享输入意图和字体回执接宿主，能先验证跨 crate 的模板、
焦点和回执边界；Blueprint、Scene 子阶段随后按各自输入与渲染依赖继续。

`frontend/ui` 现在持有 UI 作者画布、Hierarchy、组件库、Inspector、Slot 编辑交互、
预览 UiScene 和相关测试，并向 Shell 输出 `UiAuthorAction`。预览的资源仍由宿主注入的
共享字体与图片图集提供。`frontend/shared::input_intent` 持有 Blueprint/UI/Scene 共用的
设备无关指针、滚轮与按键意图；Shell 的 `editor_input` 仅保留项目快捷命令映射和
Scene 帧级输入策略。`UiFontReceipt` 定义迁入 UI 前端，ProjectController 通过公开
类型给预览递送已接受的回执。

`app/cell_editor` 仍持有 ProjectSession、UiAuthorSnapshot/选择状态、Project Command
执行与回执，以及 `UiAuthorAction` 到这些命令的现有适配。该适配并未复制作者正文；
后续 M5 在统一 Session Port 稳定后收薄。UI 前端不能直接写项目、创建自己的 Undo，
也不拥有 GPU Device。场景/Blueprint 前端仍待各自切片。

验证：`ui_editor_frontend` 55 通过、1 ignored；`editor_ui_shared` 1 通过；
`cell_editor` 524 通过、27 ignored，三者合计仍是迁移前的 579 通过/28 ignored。
M0/M3 相同 Apple M4 Metal、1600×1000 夹具生成的 UI 和 Blueprint PNG 均字节一致；
GPU validation 通过。`cargo check --locked --target wasm32-unknown-unknown -p cell_editor`
及文档/依赖检查通过。离屏像素与编译不替代原生窗口及 Web 端焦点、拖动、保存重开，
这些仍进入 M7 真实交互验收。
