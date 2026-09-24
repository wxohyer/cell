# Editor 边界收敛记录

> 日期：2026-09-11；源码审计基线：ad2fd7f。
> 状态：Cell Editor 的第一轮输入语义迁移已完成；Project Command、领域 Draft 和新增门禁仍按后续里程碑推进。
> 权威规则见 [Editor 输入、命令与作品权威契约](../architecture/editor-interaction-command-contract.md)。

## 已有基础与待对齐事实

| 范围 | 当前证据 | 结论 |
| --- | --- | --- |
| 原始平台输入 | [EuiApplication / Host](../../eui_winit/src/lib.rs)、[InputManager](../../input/src/manager.rs) | 原始 WindowEvent 由 Host/Input 隔离；Cell Editor 在首帧前加载并校验独立 RON 配置 |
| Cell Editor 配置源 | [`cell_editor.input.ron`](../../app/cell_editor/input/cell_editor.input.ron)、[Host 配置加载](../../eui_winit/src/lib.rs) | Cell Editor 的绑定已从 Rust 内嵌字符串移到独立 RON，并在首帧前由 InputManager 校验；其它应用仍可使用默认 `input_config()` 兼容路径 |
| Editor 事件适配 | [editor_input.rs](../../app/cell_editor/src/editor_input.rs)、UI/Blueprint/Hierarchy 视图 | UI/Blueprint/Hierarchy/Palette/Scene 工具统一经过窄适配器；预览转发保留通用事件路由，未再解释设备按钮或平台键名 |
| Scene 视口 | [ImageViewportAction / Gesture](../../eui_components/src/image_viewport.rs) 与 [ViewportIntent](../../eui_components/src/image_viewport.rs) | 文档宿主消费 Orbit/Pan/Zoom/Activate 等语义意图，设备按钮映射留在适配层 |
| Scene 属性输入 | [SceneUi](../../app/cell_editor/src/scene_ui.rs) 的 begin_input 接收 [SceneFrameInput](../../app/cell_editor/src/editor_input.rs) | 场景生命周期由有序语义帧驱动；连续 Draft/确认事务仍由 SceneInteraction 与 Project Command 负责 |
| 项目命令和领域 | [ProjectCommand](../../project/src/command.rs)、[Session Port](../../project/src/session_port.rs)、[Domain Adapter](../../project/src/domain.rs) | 已有正式 prepare/apply/execute 路径；前端能力对等仍需逐操作验收，不能仅靠类型存在证明 |
| 连续 Scene 变换 | [SceneInteraction](../../frontend/scene_view/src/scene_interaction.rs)与[Controller](../../app/cell_editor/src/project_controller.rs) | 已有临时预览、最终完整 TRS prepared 提交和 Applied 结果消费基础，输入语义仍待收敛 |
| 项目生命周期 | [ProjectStoreProvider](../../project/src/store.rs) 已提供类型化创建/删除等请求 | 仍需核对并纳入统一 Command 接入合同，不能把 Provider 方法天然视为已满足前端能力对等 |
| 作品权威 | [资源工作状态](../../project/src/resource_operation.rs)、[项目历史](../../project/src/history.rs) | WorkingCopy、Revision 与历史已有项目托管；不应另建 Editor 作者栈 |
| 存储和偏好 | [ProjectStoreProvider](../../project/src/store.rs)、[Storage 规范](../architecture/storage-system.md) | 用户状态端口、跨平台字节端口与 Web 镜像边界已存在，应复用 |

这不是所有 Editor/入口的完整合规审计；未列出的调用链不能据此视为通过。路径与符号用于复现本次
观察，不作为永久豁免名单。本轮同时纠正了资源架构文档中“尚无 cell_project”的陈旧说明，及连续
拖动依靠 merge_key 的旧表述。

## 后续里程碑

| 编号 | 状态与责任范围 | 交付边界 | 退出验收 |
| --- | --- | --- | --- |
| EBC-1 | 已实施第一轮；Input / EUI / app 输入适配 | 独立 Cell Editor RON 配置、SceneFrameInput、ViewportIntent，以及 Blueprint/UI/Browser/Hierarchy 的事件适配 | 受影响回归通过；剩余 `UiEventKind` 判断仅用于通用路由或测试夹具，需在新增路径审查时保持边界 |
| EBC-2 | 待实施；Project / 各领域 Adapter / 前端接入 | 建立作品及项目创建/删除等生命周期操作到统一 Command 的映射，保留快照基线并验证无窗口调用；收敛 GUI 独占入口 | 同基线/权限下 GUI 与直接 Command 的状态、Diff、错误、Undo/Redo 和保存重开一致 |
| EBC-3 | 待实施；领域交互与 Project | 逐编辑器明确 Draft 完成边界；检查版本/权限失效、迟到结果与跨资源事务 | Update 不写权威，确认一次事务，取消零提交，不吞 Applied、不覆盖其他文档 |
| EBC-4 | 待实施；架构门禁与平台适配 | 在依赖检查之外增加输入/写入边界扫描和精确适配器登记，配合契约测试；检查偏好与缓存是否隐藏作者状态 | 新增旁路可被识别；不以全 app 白名单忽略诊断；Native/Web 语义一致与故障恢复有证据 |

这些里程碑是明确待办，不是对尚不存在 API、CLI 产品或静态检查器的可用性承诺。本次用户授权是
建立架构规则；代码迁移应作为后续工作按上述可评审边界推进。

## 当前开发门禁

1. 新增或修改作品能力时，先列出规范要求的数据流、状态所有权和无窗口入口。
2. 新代码不得扩大现有输入/命令/存储旁路；受影响路径应按契约迁移。若较大存量迁移尚未完成，
   关联上表里程碑、写明剩余缺口与影响，不得将其作为已合规能力交付。
3. 按风险执行规范中的契约测试；文档检查和依赖检查只证明它们实际检查的范围。
4. 关闭里程碑时记录代码基线、命令、原生/Web、故障与实际交互证据，更新本页，不改写旧验证结果。
