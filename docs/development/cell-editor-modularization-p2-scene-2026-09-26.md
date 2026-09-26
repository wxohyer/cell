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

## P2c Transform 交互状态归位

Scene Inspector 的变换 Draft、同帧输入租约、已提交姿态覆盖、取消和失效手势门禁
现由 [`scene_editor_frontend::inspector_transform::TransformEditState`](../../frontend/scene/src/inspector_transform.rs)
持有。app 的 `SceneUi` 提供已授权的 Scene/选择/版本状态，按原流程确认目标、
调用唯一 Project Command 并消费结果；前端状态不持作者正文或 Undo。

前端回归验证：位置与缩放不重算未改四元数；提交中的姿态跨普通资源加载进度
保留，直到同一作者操作完成并读到权威快照才退休；取消手势不产生候选提交。
`cell_editor` Scene 49 项、Tab/分屏 14 项及 wasm 编译通过，覆盖九轴输入、
同帧确认、取消、旧选择、Gizmo、Undo 和只读行为。本切片没有更改控件树，
真实 Native/Web 的光标/IME 与保存关闭重开仍在总验收清单内。

## P2d 材质槽展示与选择状态归位

Scene 前端的 [`MaterialEditState`](../../frontend/scene/src/inspector_material.rs)
现在持有按授权快照版本缓存的槽位/材质选项、稳定目标选择、展示 generation
和同帧输入租约。Host 仍按需提供授权项目材质列表，并在确认时复核完整 Scene、
实体、槽位、权限与原作者基线，调用唯一 Project Command；前端不保存材质资产。

前端回归验证可用状态变化只改变可用性，不误增展示 generation；槽位内容变化
令旧帧选择 key 失效，取消执行清理旧输入。当前 `SceneUi` 仍负责将该展示模型
安装到声明式 Inspector 的控件并提交命令，后续纵切继续迁这部分展示适配。
本切片没有改变控件树和资源读取方式。
`scene_editor_frontend` 25 项通过/1 项显式忽略；`cell_editor` Scene 49 项、
文档 Tab/分屏 14 项及 wasm 编译通过。

## P2e 材质槽动作解释归位

材质槽切换、材质选择、固定版本与启用覆盖的 UI Action 现在由前端
`MaterialEditState::action` 解释，返回 `MaterialDecision` 类型化结果；
app `SceneUi` 只提供当前授权版本/选择/编辑能力，按结果更新提示或提交原有
Project Command。前端的同帧 generation、准确槽位目标和版本门禁继续防止
迟到的旧选择写向新对象；ProjectController 仍会在准备命令时验证目标和权限。

新增前端回归验证旧作者版本拒绝写入，合法材质选择返回完整目标和资源身份，
并在发出一次绑定意图后退休旧帧展示。此切片也不更改作者格式或控件树。
`scene_editor_frontend` 26 项通过/1 项显式忽略、`cell_editor` Scene 49 项、
文档 Tab/分屏 14 项及 wasm 编译通过。

## P2f 材质状态与来源文案归位

材质区的只读/忙碌/预览失败状态、有效与继承材质名、固定版本提示和空槽原因
现由 Scene 前端的 `MaterialTextSummary` 生成。Host 仅提供当前授权/任务状态并
将结果写入原声明式 Inspector 绑定；相邻版本后缀仍显示不同的 8 位身份。
只读 Mesh/高斯摘要的派生缓存也由 Scene 前端 `MeshSummaryCache` 管理，按
Scene 作者与资源驻留版本失效；Host 只提供已授权快照。
前端材质回归和应用材质专项 7 项通过，wasm 编译通过。此切片没有改控件树，
也没有增加新的材质作者规则。
加入 Mesh/高斯摘要缓存迁移后，`scene_editor_frontend` 27 项通过/1 项显式忽略，
`cell_editor` Scene 49 项及 wasm 目标编译通过。

## P2g 材质控件展示适配归位

材质槽/材质下拉项、版本 pin、旧格式启用按钮、Tab 状态及绑定文字的
局部 Widget 更新现由 Scene 前端 `sync_widgets` 管理。app `SceneUi` 只传
授权状态、当前展示模型和稳定 Widget ID；前端在选项身份变化时先关闭旧弹层，
再安装选项并恢复可编辑性。仍由 Host 通过 ProjectController 提交最终命令。

`scene_editor_frontend` 27 项通过/1 项显式忽略、`cell_editor` 材质专项 7 项
及 wasm 编译通过。与 P0 同一 Metal 夹具比较，右侧 Inspector 区域
283,200 像素和 Scene 视口 621,256 像素均逐像素一致。

## P2h Scene Inspector 控件映射归位

九轴 Transform 输入、Scene 属性 Tab、场景工具可写按钮的控件 ID 和局部回显现由
[`inspector_widgets`](../../frontend/scene/src/inspector_widgets.rs) 管理。app `SceneUi`
只把当前授权快照、选择、提交中状态和版本变化投影成 `SceneInspectorWidgetState`；
前端据此保留输入框身份、取消过期编辑并展示视口临时草稿。

`SceneUi` 从本轮最初约 898 行收敛至本切片约 392 行；行数只是迁移趋势，
最终仍以职责和功能门禁为准。`scene_editor_frontend` 27 项通过/1 项显式忽略，
`cell_editor` Scene 49 项及 wasm 编译通过，覆盖九轴编辑、Gizmo、取消、只读与 Undo。
文档 Tab/分屏 14 项也通过。

## P2i 材质控件身份收口

材质 Tab、槽位、材质 Select、版本 pin 和升级按钮的声明式 Widget ID 现在由
Scene 前端 `MaterialWidgetIds::new(BuildOutput)` 一次解析并保留。app 只持有该
展示组件的句柄，交给同一前端的 `sync_widgets` 与 `MaterialEditState::action`；
不再重复解析一组领域字段 ID。`scene_editor_frontend` 27 项通过/1 项显式忽略，
`cell_editor` 材质专项 7 项与 wasm 编译通过。

## P2j Scene 层级拖放意图

`HierarchyPlacement` 作为领域无关的 Inside/Before/After 意图下沉共享前端。
Scene 前端的 `hierarchy_intent::plan_drop` 从授权的不可变 Scene 文档计算
父实体、移除后的插入序号与同父重排标志；app 只解析输入身份并通过
ProjectController 调用既有 `scene_move_entity`。同父向后与跨父放入的纯规划
回归、应用层级 6 项和 wasm 编译通过。共享层级 TreeView、本地选择与
UI/Blueprint 操作路由仍在 app，未将其误报为已完成的三域迁移。

## P2k Scene 层级树投影归位

Scene 前端的 [`hierarchy::roots`](../../frontend/scene/src/hierarchy.rs) 从已授权
Scene 文档按作者顺序生成实体 TreeNode，保持完整实体 key、子节点顺序和
原 `cell/resources/component` 图标身份。app 不再持有 Scene 专属树遍历函数，
只把当前快照交给前端投影和现有共享 TreeView。纯投影测试、应用层级 6 项与
wasm 编译通过。公共 TreeView 生命周期仍待后续 Host 收薄。
