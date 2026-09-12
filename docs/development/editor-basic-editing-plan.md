# 三类编辑器基础编辑补齐方案

日期：2026-09-12。实施前缺口见[审计统计](editor-basic-editing-audit.md)。
本轮由用户授权完成审计、方案与实现；不改变作者文件 schema、项目存储或历史权威。

## 交付行为

Blueprint、UI、Scene 的当前画布及当前 Hierarchy 使用一致的基础操作：选择/多选/全选、
清空选择、Delete/Backspace、Copy/Cut/Paste、Duplicate、Rename，以及已有 Undo/Redo/Save。
多选删除/复制/粘贴以完整选择为目标；Inspector 和 Scene Gizmo 继续以主选择为编辑目标。
本轮不改变现有空白拖动画布手势；矩形框选与多对象 Gizmo 变换记录为后续独立交互增强。

| 操作 | 快捷键 | 语义 |
| --- | --- | --- |
| 删除 | Delete / Backspace | 删除当前选择及领域规定的子树/关联边，一次历史 |
| 复制 | Cmd/Ctrl+C | 写入复制时的不可变片段，作品和历史不变 |
| 剪切 | Cmd/Ctrl+X | 剪贴板写成功且目标租约仍有效后，执行一次删除；失败保留作品 |
| 粘贴 | Cmd/Ctrl+V | 新身份导入片段；原对象已删除或修改仍可粘贴复制时内容 |
| 生成副本 | Cmd/Ctrl+D | 直接复制当前选择，不覆盖剪贴板，一次历史 |
| 全选 | Cmd/Ctrl+A | 选择当前领域可编辑对象；UI 排除作者根节点 |
| 重命名 | F2 | 打开主选择的真实名称输入框，确认走现有属性 Command |
| 取消/清空 | Escape | 优先取消输入、菜单和 Draft；空闲作者视图再清空选择 |
| 撤销/重做/保存 | 现有标准组合键 | 继续复用 Project 统一历史与保存 |

## 统一输入与命令入口

1. 根据实际焦点确定文本输入、UI Preview、Project Browser、作者画布或 Hierarchy，不能把
   “当前打开的文档”自动当成所有快捷键的目标。菜单显示使用同一可用性判断。
2. 键盘绑定留在 `cell_editor.input.ron` / 窄 Input Adapter；按钮、右键与快捷键最终构造
   同一种设备无关作者意图。保留目标 Project/Asset、Revision、选择与焦点租约。
3. 文本、重命名输入框、搜索框、Preview 和模态层保留输入优先权；同一删除不能同时被
   旧画布分支和共享路由执行。切文档、切焦点或旧 Revision 的迟到操作拒绝改写其它目标。
4. 选择是视图状态；正式多选集合与主选择同步到真实 TreeView，UI/Blueprint 绘制反馈保持
   一致。新选择不创建作者版本；既有 Blueprint 平移缓存仍不因仅平移而重建。

## 不可变片段与平台传输

- 三个领域分别拥有有预算的片段结构、提取、验证和插入逻辑。共享应用信封带版本、领域、
  来源项目/资产和片段负载；系统剪贴板只承载该文本，不承载历史、会话或可写权威。
- Copy 提取当前授权快照。应用使用已有 EUI/Host 剪贴板协议；Cut 只在成功写入后确认删除。
  异步完成要在当前输入和焦点变化处理后验证，失败、失焦、切项目或版本冲突不删除原内容。
- 支持同项目、同领域跨文档粘贴；不同领域或项目明确拒绝，避免猜测资源引用。复制后删除
  或编辑源对象不影响快照。重复粘贴分配不同新 ID。
- 父子同时选中按最外层子树去重。Blueprint 保留片段内部连线并重映射 Node/Pin；UI 保留
  内部有序 ChildLink/Slot 并按目标父容器规则分配新父边；Scene 保留完整组件、子树、
  Prefab 实例、材质及资源引用，重映射全部内部 Entity/Component/Instance 身份。
- 跨 Scene 的片段外实体引用无法安全解析时整体拒绝。无效、超预算或容量不足的片段不得
  部分插入，不能先删除源对象再尝试复制。

## 作品写入映射

```text
Input / 菜单 / Hierarchy → 捕获目标的作者意图
  → 只读片段提取或可取消的输入缓冲
  → ProjectCommand::ApplySemanticAction
  → 领域 Adapter 验证候选、身份、引用与预算
  → ProjectSession prepare/apply → 一次 Transaction → 完整 Diff / Revision
```

批删、片段粘贴和批量副本均一次事务；不循环执行 N 次单项 Command。领域片段函数和
语义 Action 可由无窗口调用者使用，GUI 不拥有独占写入。沿用现有保存重开不变量、权限、
错误和 Applied 结果消费；不新增存储格式迁移或 Editor Undo 栈。

## 实施阶段与所有权

| 阶段 | 范围 | 退出条件 |
| --- | --- | --- |
| B0 审计与方案 | 文档/源码矩阵、正式入口、缺陷与命令映射 | 当前两份文档先于生产改动落盘 |
| B1 领域能力 | Blueprint/UI/Scene 片段、完整克隆、原子批删/粘贴、选择接口 | 无窗口身份/原子性/历史/重开回归通过 |
| B2 共享交互 | 真实 Hierarchy 多选、焦点路由、快捷键、菜单、可靠剪贴板 | 三编辑器实际入口和文本/Preview隔离回归通过 |
| B3 整合验收 | 全链路测试、Native/Web 构建、实际窗口、文档更新 | 完成功能报告，明确自动化与视觉证据及未验项 |

领域修改与共享 Hierarchy/EUI/应用路由由独立子任务负责，禁止并行改同一文件。
主代理统一构建、复核证据、运行实际应用并提交可解释的边界。

## 验收矩阵

- 各编辑器：画布与实际树分别经过正式 InputManager 触发 Delete/Backspace、C/X/V/D/A、
  F2；菜单/右键执行同一能力。空白取消选择、修饰键多选、父子重叠集合符合约定。
- Copy 零作品变化；Cut 写失败不删、成功后可 Paste；源改动/删除后仍粘贴旧快照；重复
  Paste 身份独立；完整子树/组件/Slot/内部连线保真；多选操作一次 Undo/Redo。
- Blueprint 动态 Pin、UI 根节点/布局容量、Scene Prefab/外部实体引用分别做明确回归。
- 文本输入、Inspector、节点值、重命名、搜索、Preview、模态层不误操作作者对象；旧目标、
  只读、Busy、切项目/分屏和异步乱序不改错文档。
- GUI 与无窗口 Command 比较实际语义 Diff 和历史；保存/关闭/重开恢复相同身份及内容。
- `--locked` 构建与受影响测试、fmt、docs、依赖边界、wasm32 检查。实际原生窗口逐项走查；
  构建不替代视觉验收。新增选择反馈不得破坏刚完成的 Blueprint 平移缓存不变量。

## 后续独立交互增强

矩形框选、多对象 Scene Gizmo 枢轴/变换、独立连线选择后 Delete、跨项目资源依赖搬运，
需要各自明确命中、坐标和引用策略；本轮记录缺口，不把它们冒充已交付基础快捷操作。

## 实施记录

- B0：完成三类编辑器正式入口审计，纠正“有删除内核”等同“快捷键可用”以及 Copy
  实际执行 Clone、Cut 实际只 Delete 的文档偏差。
- B1：Blueprint/UI/Scene 均已增加不可变有预算片段、原子批删/副本/粘贴及完整身份重映射。
  Blueprint 动态 Pin、UI Slot/CSS、Scene 组件/Prefab/材质和内部引用有专门回归。
- B2：真实 TreeView 支持主/次多选、Shift 范围、Cmd/Ctrl 切换和空白清空；画布、层级、
  原生菜单共用焦点路由。Delete 与 Backspace、C/X/V/D/A、F2 已进入统一输入配置。
  Cut 等待平台写入成功再删除，焦点/Revision/文档变化会取消迟到完成。
- B3：相关 `cell_editor` 库测试 309 项通过（其后新增的真实 InputConfig 快捷键回归另行
  通过），EUI 518 项通过、eui_components 220 项通过；三个领域的库、集成、Undo/Redo、
  保存重开测试通过。`cell_editor` wasm32 检查及两个 Blueprint GPU 图层对照通过。
  Computer Use 在隔离项目中验证 Blueprint 文本/数值/选择和原生菜单 Copy→Paste；
  UI/Scene 本轮以自动化与源码证据为主，未把它们冒充逐项原生窗口验收。

矩形框选、多对象 Scene Gizmo、跨项目资源搬运仍属于下节的独立增强，不在本轮完成范围。
