# 三类编辑器基础编辑能力审计

日期：2026-09-12。基线：`fb0abd0`，分支 `codex/scene-viewport-gizmos`，开始时工作区干净。
范围是正式 `app/cell_editor` 的 Blueprint、UI、Scene 画布与 Hierarchy；Arena 和旧独立应用
仅用于追溯已有能力。依据根 README、三个领域 README、正式应用 README、
[强制输入与作品契约](../architecture/editor-interaction-command-contract.md)和实际源码。
本节记录实施前事实，源码审查不等于实际窗口验收；实施与最终证据见[方案](editor-basic-editing-plan.md)。

## 能力矩阵

“部分”表示内核已有但入口、平台或语义不完整，“错误”表示现有入口会执行不同于其名称的操作。

| 能力 | Blueprint | UI | Scene |
| --- | --- | --- | --- |
| 画布单选 / Hierarchy 单选 | 已接通 | 已接通 | 已接通 |
| 点击空白清空选择 | 已接通 | 已接通 | 缺失，空命中被忽略 |
| 多选 | 缺失 | 画布已接通，正式树缺失 | 缺失 |
| 全选快捷键 | 缺失 | 缺失 | 缺失 |
| 矩形框选 | 缺失 | 缺失 | 缺失 |
| 作者删除内核与 Undo | 单节点已有 | 原子批量删除已有 | 子树删除已有 |
| 画布 Delete | 已接通 | 已接通 | 有分支，需实机确认焦点 |
| Backspace / Mac 常用删除键 | 缺失配置 | 缺失配置 | 缺失配置 |
| 正式 Hierarchy Delete | 缺失路由 | 缺失路由 | 焦点比较外层 ID，实际树 ID 不符 |
| Hierarchy 右键删除 | 已接通 | 已接通 | 已接通 |
| 真正 Copy | 错误：直接新增副本 | 部分：只记源 ID | 错误：直接新增副本 |
| Cut | 错误：直接删除，无片段 | 错误：记 ID 后删除，随后无法粘贴 | 错误：直接删除，无片段 |
| Paste | 缺失 | 同文件活源复制，源删除后失效 | 缺失 |
| Cmd/Ctrl+C/X/V | 只服务 Project Browser | 只服务 Project Browser | 只服务 Project Browser |
| Duplicate / Cmd/Ctrl+D | 内核部分，动态 Pin 有缺陷 | 单子树内核已有，正式快捷键缺失 | 内核只复制名字和 Transform，丢内容 |
| Rename / F2 | 右键/Inspector 已有，F2 缺失 | 右键/Inspector 已有，F2 缺失 | 右键/Inspector 已有，F2 缺失 |
| Undo / Redo / Save | 统一 Project 已接通 | 统一 Project 已接通 | 统一 Project 已接通 |
| 只读修改保护 | Command 已拒绝，菜单展示错误 | Command 已拒绝，Copy 也被禁用 | Command 已拒绝，Copy 也被禁用 |
| 文本输入 / UI Preview 隔离 | 已有基础保护，需新路由回归 | 已有基础保护，需新路由回归 | 已有基础保护，需新路由回归 |

## 高优先级缺陷与代码证据

1. **删除快捷键未覆盖实际入口。** [配置](../../app/cell_editor/input/cell_editor.input.ron)
   只含 Delete；[应用更新](../../app/cell_editor/src/ui.rs)中的 Scene 删除比较外层 composite
   ID，实际焦点是 [Hierarchy（现已迁至共享前端）](../../frontend/shared/src/hierarchy_tree.rs) 内部 TreeView。
   旧 Blueprint/UI 自绘 Hierarchy 的键盘分支已经不是正式左侧入口，不能作为已接通依据。
2. **复制、剪切含义错误。** [共享层级处理器](../../app/cell_editor/src/ui/hierarchy.rs)把
   Blueprint/Scene Copy 路由到 Clone，Cut 路由到 Delete；UI 只保存当前源节点 ID，删除后
   Paste 检查源存在必然失败。Copy 应不改变作品；Cut 必须先可靠保存不可变片段。
3. **Clone 内容不完整。** [Blueprint Adapter](../../editor/blueprint/src/project_adapter.rs)复制 Format
   Text 参数数后没有重建相应 Pin inventory；[Scene Adapter](../../editor/scene/src/project_adapter.rs)
   只复制名称和 Transform，忽略子树、组件、禁用状态、Prefab 实例及材质绑定。
4. **全局编辑命令被限定为资源操作。** [命令注册表](../../app/cell_editor/src/command.rs)只
   保存 Browser 选择，正式应用在 `process_input` 拦住其它上下文的 C/X/V。菜单、键盘、
   右键缺少一致的作者操作目标与可用性判断。
5. **选择与只读状态不一致。** Blueprint/Scene 仅单值选择，UI 画布多选却只同步主节点到树；
   Scene 空命中没有清空选择。Hierarchy 所有菜单项统一受 writable 限制，Blueprint 又有
   特判绕过展示门禁，导致“只读能复制”与“只读不能修改”均未正确呈现。

## 可复用基础

- Blueprint `blueprint.node_delete` / 属性 / Pin 断连、UI `ui.widget_delete` 批量参数、
  Scene `prepare_scene_edit` 子树删除都已通过正式 Project Command。继续沿用 prepare/apply
  和统一历史，不在 GUI 循环提交单节点操作。
- UI schema 3 的子树克隆、唯一名称、Grid/Dock 空位与 Slot 校验可复用；根控件不能删除。
- Scene 整资源复制已有 Entity/Component/Prefab 身份和内部引用重映射，可提炼给片段复制。
- EUI 有异步剪贴板请求、窗口/焦点/编辑版本租约和写入失败保护；复用 Host 的 Native/Web
  文本传输，不在领域模块读系统剪贴板。
- 输入配置、真实 TextInput、UI Preview 输入转发及项目 Revision/权限拒绝已有回归基础。

## 文档偏差与验证缺口

正式应用 README 的“层级复制/上移/下移”混入旧 UI Hierarchy 的能力；需要按实际 TreeView
入口重写。Scene 架构旧文档仍有连续 Gizmo 依赖 merge_key 的表述，与已采用的 Draft 契约
冲突，相关说明需同步纠正。

现有层级测试多为直接调用 Controller，未证明真实 TreeView 焦点、Mac Backspace、C/X/V
或 Cut→Paste 正常。最终必须同时提交正式 Input 链回归、无窗口 Command 回归、保存重开、
权限/冲突/剪贴板失败测试及实际窗口走查，不能用菜单显示或单纯编译代替功能通过。
