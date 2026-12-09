# Scene 编辑器前端

`scene_editor_frontend`（`frontend/scene`）提供场景编辑的文档视图、层级、工具栏和组件属性面板，
将用户交互转换为有目标、版本和权限上下文的编辑意图。

## 职责与边界

- **负责**：界面注册、实体选择与层级投影、Transform/组件参数草稿、材质选择、特效绑定和展示偏好。
- **复用**：`scene_view` 的三维预览、拾取、Gizmo 与辅助图形；Player 的运行来源、仿真和运行呈现。
- **不负责**：作者正文、领域合法性、ProjectSession、保存、Undo/Redo、资源授权或 GPU 队列提交。
  `editor/scene` 提供领域能力，App/Host 提供授权快照、执行正式 Project Command 并消费结果。

编辑过程只更新本地 Draft，确认后形成一次命令；取消不补偿已提交请求。
变换面板的位置、旋转和缩放字段可左右拖动调整，松开时确认当前值。
切标签页或关闭视图可退役本地交互，但 Host 仍须处理已发送请求的最终结果。
统一约束见[输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)。

## 功能模块与核心类型

| 功能模块 | 核心类型 / 入口 | 作用 |
| --- | --- | --- |
| [模块注册](src/lib.rs) | `DESCRIPTOR`、`REGISTRATION` | 接入 Scene 资产，贡献属性和层级模板 |
| [文档视图](src/scene_document_view.rs) | `SceneDocumentView`、`SceneViewFrame`、`SceneCanvasIds` | 管理每文档模板、预览、工具命令与视图同步 |
| [属性协调](src/scene_ui.rs) | `SceneUi`、`SceneUiFrame` | 将授权只读帧投影到属性面板，协调草稿与类型化决策 |
| [组件属性](src/inspector_components.rs) | `ComponentInspectors`、`ComponentInspectorFrame` | 按真实组件身份保留动态属性组及其输入租约 |
| [变换编辑](src/inspector_transform.rs)、[变换行](src/inspector_transform_rows.rs) | `TransformDraft`、`TransformEditState` | 按轴订阅变换值，处理旋转、比例缩放、重置与一次确认 |
| [材质绑定](src/inspector_material.rs) | `MaterialEditState`、`MaterialBindingRows`、`MaterialDecision` | 每组件的材质槽引用、继承/覆盖、精确版本与选择反馈 |
| [参数编辑](src/inspector_parameters.rs) | `ParameterControls`、`ParameterIntent` | 灯光、相机的类型化字段与草稿 |
| [形体、相机控制器与声音](src/inspector_parametric.rs) | `ParametricControls`、`ControllerControls`、`AudioControls` | 参数几何、曲线点、控制器配置及音源/监听器面板 |
| [剖切](src/inspector_section.rs) | `SectionInspector`、`SectionDecision` | 实体及子树的局部剖切候选与明确应用 |
| [特效绑定](src/effect_binding_dialog.rs) | `EffectBindingDialog`、`EffectBindingHost` | 特效资源、锚点、时钟和 Clip 绑定草稿；Host 执行确认 |
| [工具与层级](src/scene_tools.rs) | `SceneToolStrip`、`DisplayControls`、`SceneHierarchyMove` | 工具选择、显示偏好与层级拖放请求 |

先读 `SceneDocumentView` 理解文档视图，再读 `SceneUi` 理解属性交互；
新增组件字段主要进入 `ComponentInspectors` 及对应 `inspector_*` 模块。
组件分组、身份、草稿与回归要求见[属性面板合同](docs/inspector.md)。

## 界面与主要能力

生产界面位于 [`ui/`](ui/inspector.eui.xml)：`document.eui.xml` 声明视口和工具层，
`toolbar.eui.xml` 声明工具命令，`inspector.eui.xml` 与 `inspector_component.eui.xml` 声明属性结构，
`hierarchy.eui.xml` 声明层级挂载点；材质、显示和特效绑定使用各自模板。
模板按 UI 线程复用解析结果，每份文档/动态字段保留自己的 Widget 身份和命令元数据。
属性页外壳、组件模板、变换行和材质槽行使用统一 Inspector 样式，字段通过
`InspectorRow` 共用左侧标签与右侧编辑列。

- **变换**：位置、旋转、缩放各占一行，XYZ 并排显示，复用共享 Inspector 挂载和原生 EUI 数字输入。
  旋转以度显示，比例缩放和分项、整体重置沿用原命令。折叠变换组时卸载三行并取消轴订阅，展开后读取当前值。数值按轴独立更新。
- **组件参数**：灯光、Camera、Orbit/PlanarMove/Fly、参数化 Mesh/Curve、AudioSource/AudioListener。
  仅真实存在且有能力的组件显示可写字段，缺少专用编辑器时显示只读概况。
- **材质槽**：在 MeshRenderer、PrefabInstance 或支持材质的参数几何组件下选择该槽的绑定与精确版本。
  打开 Material 资源可编辑其[完整 PBR 定义](../asset_preview/docs/material-definition-inspector.md)。
- **参数几何**：控制点选择是视图状态；形体参数、曲线手柄、NURBS 配置通过领域纯校验。
  尺寸、分段、UV 等字段在同一行显示标签和输入控件。
  圆转换与闭合等分配持久点身份的操作使用正式命令；大几何不在字段更新时同步生成。
- **声音**：使用授权资源名称与精确版本；试听/停止是独立运行意图，不改作者历史。
  实际播放和三维范围辅助线由 Host 接入。
- **剖切**：继承/启用/禁用、局部法线、偏移及保留侧；“应用剖切”才确认，零法线拒绝，不生成封口。
- **特效绑定**：动态字段按完整组件/Clip 目标复用，切目标退役旧输入；跨目标租约及原生 IME 仍需相应验收。

## 依赖与共享运行

| 主要依赖 | 使用范围 |
| --- | --- |
| `scene_editor`、`cell_3d` | 作者快照、实体/组件类型、领域参数与投影数据 |
| `editor_ui_shared`、`eui`、`eui_components` | 模板、稳定字段行、控件、组合输入与主题 |
| `scene_view` | Scene/Prefab 共用三维视图、交互几何及预览 |
| `cell_player`（`scene`） | 共享运行驱动与运行呈现；本包只保留兼容入口 |
| `cell_project`、`cell_semantics`、`db` | 项目/资产身份、版本与语义意图 |
| `editor_resources`、`effect_render_shared`、`cell_storage` | 已授权资源的准备与适配 |
| `render`、`wgpu`、`eui_winit`、`cell_graphics`、`math` | GPU 帧编码、图像与几何；最终提交归 Host |

`scene_execution`、`scene_execution_view` 和 `runtime_overrides` 均重导出 Player，
不是第二套执行会话。`ApplicationRun` 负责 Run/Owner 生命周期；共享运行来源提供不可变帧，
renderer 不推进仿真。运行相机使用显式 `RunCameraPlan`：有效主 Camera 优先，否则需要最后成功
呈现的编辑视角；失效主引用不能静默退回默认相机。绘制失败保留首条诊断、暂停并等待明确恢复。

可选 `pathtrace` 转发到 `render`/`scene_view`；`pathtrace-denoise-oidn` 在此基础上启用 OIDN。
特性及依赖以 [Cargo.toml](Cargo.toml) 为准，不表示所有平台均已验收。

## 验证入口

从工作区根目录执行，构建前先按[验证矩阵](../../docs/development/build-and-test.md#验证矩阵)检查环境：

```bash
cargo test --locked -p scene_editor_frontend
cargo check --locked -p scene_editor_frontend --target wasm32-unknown-unknown
python3 scripts/check_docs.py
```

作品修改还须验证 Cell Editor 中真实交互、草稿取消/冲突、Undo/Redo 和保存重开；
GPU、声音、原生窗口与 Web 实体交互分别记录，不能用编译代替运行验收。
