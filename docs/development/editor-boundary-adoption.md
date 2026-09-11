# Editor 边界收敛记录

> 初始记录：2026-09-10，基线 80e93b5；2026-09-11 复核基线：946fbd1。
> 状态：规则已采纳；EBC-2 的项目创建入口已部分落地，其余迁移/新增门禁仍须逐项验收。
> 本页区分源码落地与契约验收，不把既有功能验证等同于完整架构契约通过。
> 权威规则见 [Editor 输入、命令与作品权威契约](../architecture/editor-interaction-command-contract.md)。

## 已有基础与待对齐事实

| 范围 | 当前证据 | 结论 |
| --- | --- | --- |
| 原始平台输入 | [EuiApplication / Host](../../eui_winit/src/lib.rs)、[InputManager](../../input/src/manager.rs) | 原始 WindowEvent 已由 Host/Input 隔离；不等于所有上层都只接收意图 |
| Scene 视口 | [ImageViewportAction / Gesture](../../eui_components/src/image_viewport.rs) 带主/次拖动、Wheel、PointerButton；[文档宿主](../../app/cell_editor/src/editor_documents.rs)与[交互状态](../../app/cell_editor/src/scene_interaction.rs)解释它们 | 设备映射仍进入 app 上层，需分离窄输入适配和编辑器意图接口 |
| Scene 属性输入 | [SceneUi](../../app/cell_editor/src/scene_ui.rs) 的 begin_input 读取 pointer_down / pressed / released | 应由有序、设备无关的编辑生命周期驱动 Draft，不能以聚合指针状态作为最终用例协议 |
| 项目命令和领域 | [ProjectCommand](../../project/src/command.rs)、[Session Port](../../project/src/session_port.rs)、[Domain Adapter](../../project/src/domain.rs) | 已有正式 prepare/apply/execute 路径；前端能力对等仍需逐操作验收，不能仅靠类型存在证明 |
| 连续 Scene 变换 | [SceneInteraction](../../app/cell_editor/src/scene_interaction.rs)与[Controller](../../app/cell_editor/src/project_controller.rs) | 已有临时预览、最终完整 TRS prepared 提交和 Applied 结果消费基础，输入语义仍待收敛 |
| 项目生命周期 | [ProjectLifecycleCommands](../../project/src/lifecycle.rs) 已将 Create 绑定 Host 主体/策略并委托 Provider；正式控制器、scene-demo、三维验收生成器已有调用 | 创建入口部分落地；删除等其余入口与 GUI/直接调用等价仍待验收。trusted_local 不代表远程身份认证 |
| 作品权威 | [资源工作状态](../../project/src/resource_operation.rs)、[项目历史](../../project/src/history.rs) | WorkingCopy、Revision 与历史已有项目托管；不应另建 Editor 作者栈 |
| 存储和偏好 | [ProjectStoreProvider](../../project/src/store.rs)、[Storage 规范](../architecture/storage-system.md) | 用户状态端口、跨平台字节端口与 Web 镜像边界已存在，应复用 |

这不是所有 Editor/入口的完整合规审计；未列出的调用链不能据此视为通过。路径与符号用于复现本次
观察，不作为永久豁免名单。本轮同时纠正了资源架构文档中“尚无 cell_project”的陈旧说明，及连续
拖动依靠 merge_key 的旧表述。

## 后续里程碑

| 编号 | 状态与责任范围 | 交付边界 | 退出验收 |
| --- | --- | --- | --- |
| EBC-1 | 待实施；Input / EUI / app 输入适配 | 定义设备无关导航与编辑生命周期，先收敛 Scene 视口和 Inspector；复查 Blueprint/UI/Browser 的同类路径 | 上层不解释键鼠；同帧顺序、消费、取消、键盘/指针等价；现有功能回归不退化 |
| EBC-2 | 部分落地；Project / 各领域 Adapter / 前端接入 | Create 已有生命周期命令及 Host 授权；继续核对删除等入口、快照基线和前端能力对等，不能将单个入口落地视为全部完成 | 同基线/权限下 GUI 与直接 Command 的状态、Diff、错误、Undo/Redo 和保存重开一致 |
| EBC-3 | 待实施；领域交互与 Project | 逐编辑器明确 Draft 完成边界；检查版本/权限失效、迟到结果与跨资源事务 | Update 不写权威，确认一次事务，取消零提交，不吞 Applied、不覆盖其他文档 |
| EBC-4 | 待实施；架构门禁与平台适配 | 在依赖检查之外增加输入/写入边界扫描和精确适配器登记，配合契约测试；检查偏好与缓存是否隐藏作者状态 | 新增旁路可被识别；不以全 app 白名单忽略诊断；Native/Web 语义一致与故障恢复有证据 |

这些里程碑记录已落地边界与剩余待办，不承诺尚不存在的 CLI 产品或静态检查器可用。
Create 的 CreatedNeedsOpen / Unknown 已保留发布结果语义，不伪造创建前的 ProjectRevision 或 Undo。
EBC-1 的 Scene 设备映射和 begin_input 聚合指针依赖仍存在；EBC-3/EBC-4 不因这次复核自动关闭。
详见 [2026-09-11 main 审查](cell-project-review-2026-09-11.md)，后续迁移按上述可评审边界推进。

## 当前开发门禁

1. 新增或修改作品能力时，先列出规范要求的数据流、状态所有权和无窗口入口。
2. 新代码不得扩大现有输入/命令/存储旁路；受影响路径应按契约迁移。若较大存量迁移尚未完成，
   关联上表里程碑、写明剩余缺口与影响，不得将其作为已合规能力交付。
3. 按风险执行规范中的契约测试；文档检查和依赖检查只证明它们实际检查的范围。
4. 关闭里程碑时记录代码基线、命令、原生/Web、故障与实际交互证据，更新本页，不改写旧验证结果。
