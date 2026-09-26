# Cell Editor 模块边界与声明式界面缺口审查

审查基线：`main@49c67bdc`，工作区干净。依据当前 Cargo/source、三个前端 README 和
[已批准的功能模块方案](../architecture/cell-editor-refactor-plan-2026-09-24.md)。本次为静态审查，
没有运行编译、窗口或性能测试；界面外观继续以[M0 当前程序截图](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)
和后续实际运行截图为准，旧设计图不作为验收标准。

第二轮走查的补充、身份合同修正及逐阶段退出条件见
[模块化与声明式界面补全实施计划](cell-editor-modularization-implementation-plan-2026-09-26.md)。

## 结论

用户观察成立。`app/cell_editor/src` 现有 72 个 Rust 文件、50,057 行，包含大量集成测试，
不能只以行数判断是否臃肿。实质问题是 `cell_editor` 仍编排 Blueprint/UI/Scene 作者请求、
维护领域展示状态与解释领域交互；三个前端已拥有不少画布代码，却没有各自完整的声明式
编辑界面。M5 的“仅装配/Session/Host/路由”和 M6 的动态字段声明式化退出条件均未满足。

| 界面部分 | 当前实现 | 与获批目标的差距 |
| --- | --- | --- |
| Workbench 外壳 | [应用 XML/CSS](../../app/cell_editor/ui/cell_editor.eui.xml) 声明侧栏、文档区及 Inspector 槽 | 外壳已有声明式基础，但文档视图仍运行时装配 |
| Blueprint | [Inspector XML](../../frontend/blueprint/ui/inspector.eui.xml) 只有 `Tab` 与 `BlueprintInspector` 叶节点；[工具栏](../../frontend/blueprint/src/document.rs)在 Rust 中逐个创建 | 缺文档、工具栏、层级/节点库模板；[节点族字段](../../frontend/blueprint/src/blueprint_surface.rs)仍由保留式视图逐行布局和绘制 |
| UI | [Inspector XML](../../frontend/ui/ui/inspector.eui.xml) 只有 `Tab` 与 `UiAuthorInspector` 叶节点；[UI 视图](../../frontend/ui/src/author_view.rs)绘制动态 Slot/字段与工具栏；[Host](../../app/cell_editor/src/editor_documents.rs)仍装配其 `ViewportTools` | 缺完整文档/工具/组件库/层级模板和按父 Slot 稳定更新的字段结构。被编辑作品的声明式 UI 预览不等于编辑器自身界面声明式化 |
| Scene | [Inspector XML/CSS](../../frontend/scene/ui/inspector.eui.xml)已声明固定 Transform 和材质区；[文档工具](../../frontend/scene/src/scene_document_view.rs)与[显示控件](../../frontend/scene/src/scene_display.rs)仍在 Rust 中建树 | 固定 Inspector 是实际进展，文档/工具/层级模板和动态材质槽仍未达到完整声明式目标 |

[共用 `TemplateInstance`](../../frontend/shared/src/lib.rs) 目前只保留一次构建的 `BuildOutput`、
命令和绑定；生产前端尚未使用它装配文档，也没有稳定 field key 的动态子树协调、模板缓存
或选择 generation 管理。EUI 的声明式 `ViewportTools/ToolLayer` 已存在，三个前端没有采用。
不能把当前的自定义叶节点插入 XML 认定为“完整声明式编辑界面”。Canvas 绘制、Gizmo、
渲染器与高频交互求解仍应作为专用叶实现；要求声明的是外围结构、工具层、普通属性行与
动态字段的身份和布局，不是把 GPU 绘制写成 XML。

## `cell_editor` 中仍需分离的职责

- [ProjectController](../../app/cell_editor/src/project_controller.rs) 同时持唯一 Session/任务宿主、
  Browser/预览状态和三域 `scene`、`ui_author`、`blueprint_author` 状态。保留唯一 Session、授权、
  任务完成与回执调度；前端产生领域意图，供 GUI/CLI/Agent 共用的命令规划与校验归
  领域核心/Adapter，不能各建 Session。
- 审查时 [SceneUi](../../app/cell_editor/src/scene_ui.rs) 解释 Transform、材质槽、字段 Draft、
  Inspector 回显与确认动作；现有展示/Draft 已下沉
  [Scene 前端](../../frontend/scene/src/scene_ui.rs)。审查时
  [特效绑定对话框](../../frontend/scene/src/effect_binding_dialog.rs)
  也在 App 中包含 Scene 专属交互，现已迁至所链的 Scene 前端模块。Host 只提供授权快照与提交端口。
- 审查时 [HierarchyViews（现为共享 TreeView）](../../frontend/shared/src/hierarchy_tree.rs) 和
  [层级动作分发](../../app/cell_editor/src/ui/hierarchy.rs) 横跨三个领域；前者已在后续
  阶段迁入共享层，各域树投影与放置规划也已下沉，剩余动作装配仍待继续。
- [EditorDocuments](../../app/cell_editor/src/editor_documents.rs) 的类型化文档路由可作为 Host
  保留；其中 Scene 手势、动画、预览帧和资源行为应通过窄文档生命周期/视图端口迁出。
  不为减少 `Surface` 枚举或行数而引入反射、复制状态或重建视图。
- 缩略图和模型预览的请求/取消/缓存策略仍部分在
  [Controller 子模块](../../app/cell_editor/src/project_controller/asset_thumbnails.rs)；
  可复用策略归 Browser/Preview，平台读取和设备提交仍由 Host 注入。

## 修正施工顺序与退出条件

1. **补共用模板机制。** 在现有 `TemplateInstance`/EUI 构建器上增加每文档稳定作用域、
   模板解析缓存、命令/绑定挂载和按 `(View, 完整目标身份, 字段, 编辑器模板类型)` 协调的动态行。
   作者 Revision、选择/焦点 generation 只校验编辑租约与回执，不作为普通值更新的控件重建 key。
   更新字段值不重建 TextInput/InputNumber，不丢焦点、光标、IME 或 Draft；测试同一模板多 Tab、
   选择切换、取消/冲突、主题与键盘焦点。只在具备多个消费者的机制进入共享层。
2. **按领域纵切声明界面。** 每个前端逐步提供 `document.eui.xml`、`toolbar.eui.xml`、
   `inspector.eui.xml`、Hierarchy/Palette 模板和 CSS。先用已具固定 Inspector 的 Scene
   验证 `ViewportTools` 三层与动态模板挂载，再做 Blueprint 节点族字段，最后做 UI 父 Slot
   字段。每切一域删除旧建树路径，保持当前程序的布局、命中和 Widget 身份。
3. **按领域纵切 Host 状态。** 从一域的授权快照 → 前端展示/Draft → 领域意图 → 唯一
   Project Command → Host 回执完整走通，再迁下一域。优先收敛 `SceneUi` 与领域层级，
   随后拆 `ProjectController` 中的三域请求构造与预览/缩略图策略；不搬走唯一 Session、
   Workbench、平台 Picker、GPU submit 或跨模块路由。
4. **逐阶段门禁。** 每个切片单独提交；以当前运行 UI 截图/实际 Web 与 macOS 窗口核对，
   验证 Draft/确认一次事务、Undo、保存关闭重开、Tab/分屏、焦点/IME/触控板和长尾响应。
   普通属性回显不得解析模板或重建整个 Inspector；热切换不得重读已驻留资源。没有完成
   这些证据前，不将 M5/M6/M7 标为完成或请求最终手工验收。

这份审查是对既有获批方案的**完成度纠偏**，不另立并行架构或改变作品格式。
