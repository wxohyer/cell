# Scene 属性面板合同

Scene 属性面板按真实实体和组件投影字段，维护本地编辑草稿；作者修改统一交给 Host 的
Project Command。整体入口与依赖见[Scene 前端](../README.md)。

## 模块与核心类型

| 入口 | 核心类型 | 职责 |
| --- | --- | --- |
| [`scene_ui`](../src/scene_ui.rs) | `SceneUi`、`SceneUiFrame` | 协调授权快照、组件组、草稿和确认决策 |
| [`inspector_components`](../src/inspector_components.rs) | `ComponentInspectors` | 按完整组件身份创建、复用、退休字段组 |
| [`inspector_transform`](../src/inspector_transform.rs) | `TransformDraft`、`TransformEditState` | TRS 编辑、比例缩放、重置与提交反馈 |
| [`inspector_transform_rows`](../src/inspector_transform_rows.rs) | `TransformRows` | 保留变换字段的控件身份，并按轴投影作者值与视口草稿 |
| [`inspector_material`](../src/inspector_material.rs) | `MaterialEditState`、`MaterialBindingRows` | 每组件的材质槽、来源、覆盖和版本选择 |
| [`inspector_parameters`](../src/inspector_parameters.rs) | `ParameterControls` | 灯光、Camera 参数及预览候选 |
| [`inspector_parametric`](../src/inspector_parametric.rs) | `ParametricControls` | 参数化 Mesh/Curve 字段及持久控制点目标 |
| [`inspector_camera_controller`](../src/inspector_camera_controller.rs) | `ControllerControls` | 相机控制器参数和类型替换意图 |
| [`inspector_audio`](../src/inspector_audio.rs) | `AudioControls`、`AudioClipOption` | 音源/监听器配置与授权声音目录 |
| [`inspector_section`](../src/inspector_section.rs) | `SectionInspector` | 实体子树剖切草稿及明确应用 |

## 分组、身份与输入

- Scene 使用共享属性面板外壳。实体、变换、剖切以及每个实际组件各自成组。组件标题使用组件名，
  同类型多实例分别成组。实体名称显示在面板顶部，无选择时显示提示。
- 实体、变换、剖切以及组件的数字、文本、选择和开关字段复用 `InspectorRow` 的双列布局。
  变换和剖切法线各行内使用 `AxisTripleField` 并排显示 XYZ。外壳和独立挂载的字段共用
  `inspector_styles!`，场景样式补充轴间距和菜单按钮。
- 组件字段、提示、状态、菜单都位于本组。材质槽按对应 MeshRenderer、PrefabInstance 或
  参数化组件以及具体槽身份挂载。Prefab 内部投影通过所属实例定位可用槽。
- [`inspector_component.eui.xml`](../ui/inspector_component.eui.xml) 按项目、Scene、实体、组件完整身份复用组。
  普通作者修订和资源驻留更新不改变 Widget 身份；切实体、删除组件后旧输入不能重定向新目标。
- 折叠只改变视图。变换组收起时退役控件与订阅，展开时从当前作者值或视口草稿恢复显示。
  展开时以精确值比较定位各轴，只把变更发给对应轴的数字控件。只读组件概况按作者及资源驻留版本缓存。
- 数值使用有序开始、更新、确认、取消动作。Update 仅改 Draft，确认按冻结目标和作者基线发一次命令；
  同批先确认后取消不能撤销先前确认。等待回执时不静默换新基线；非法候选留在字段并给出诊断。
  草稿预览不写作品，取消、失焦或版本失效后旧拖动不能绑定新修订。

## 各类组件行为

| 组件/功能 | 关键规则 |
| --- | --- |
| 变换 | 位置、旋转、缩放分别使用一行紧凑 XYZ，旋转显示角度，小数展示保留存储精度。比例缩放基于手势初始比例，分项和整体重置沿同一确认路径 |
| 灯光与 Camera | 完整参数组指向精确 ComponentId；sRGB/线性转换在 UI 边界完成，正文存线性 RGB；预览只临时覆盖本场景 |
| 参数化 Mesh/Curve | 细分整数不自动舍入；只显示支持的法线/端盖；统计读取已生成正式几何，未生成和临时候选明确标“预计/待生成/预览” |
| 曲线控制点 | 选择是视图状态，数值带冻结帧的持久点 ID；切点退役旧租约；手柄模式、NURBS 次数由领域纯求解器处理 |
| Generated 表面 | Mesh/Tube 使用正式 Generated 目标与稳定 `surface` 槽；Line 仅有线性颜色和像素宽度，不伪造 Model 资产 |
| 剖切 | 继承/启用/禁用及局部平面；明确“应用剖切”才确认，零法线拒绝，不生成几何封口 |

剖切的数字键入和 IME 组合文本在进入面板数值候选之前就属于未确认草稿，会阻止 Run；
仅聚焦或选择文本不算草稿。Enter 只把有效数值交给面板，仍需“应用剖切”才发出一次作者意图。
Esc／取消或目标、作者版本、写权限失效会退役旧控件的输入租约；同一输入批次里的旧确认
不能重新绑定到切换后的实体。已发出的 Apply 由 Host 处理回执，不算未确认输入。

字段更新只执行结构与预算校验，不同步重建大几何；最终生成由正式命令及预览管线完成。
圆转自由曲线、端点闭合等分配点身份的动作使用独立 Project Command，Widget 不生成作者 ID。
“编辑控制点”是独立视图模式；只读可观察，但编辑仍受权限约束。

### 组件结构与相机控制器

添加菜单读取领域 Adapter 的动态能力：Camera、Orbit、PlanarMove、Fly、AudioSource、AudioListener
仅在完整默认配置可创建时出现。控制器要求同实体 Camera，三类互斥；唯一 Transform 不可移除。
移除带控制器的 Camera 使用“移除相机及控制器”；结构操作均由正式命令校验。

控制器类型替换消费 `camera_controller_replace`，新 ComponentId 建新组；普通参数修改保留身份。
World-up、距离和俯仰约束按完整领域配置校验。菜单键冻结项目、文档、实体、组件和作者修订，
旧 popup 不能取得新目标资格。只读可看配置，不能修改结构或参数。

### 材质绑定

材质槽可继承原始材质、清除材质或选择已授权的 Material 资产，并可固定精确版本。
目录或作者版本变化时，旧选择键随原租约失效。候选和命令始终携带真实组件和槽身份。
PBR 参数和纹理在独立的[材质定义属性页](../../asset_preview/docs/material-definition-inspector.md)编辑。

### 声音

AudioSource 配置启用、资源、精确 pin、自动播放/循环、音量/音高、2D/3D、距离衰减、
混音组、并发/超限规则及淡入淡出。2D 隐藏距离字段但保留配置。
目录只来自 Host 授权，按资源名称显示；旧 pin 保留精确版本，不自动追新，目录代号变化使旧 popup 失效。

AudioListener 姿态来自 Transform；仅 Scene 可选择主监听器，Prefab 不抢占。
数值沿同一 Draft 流，整数不舍入，非法候选不替换上次合法草稿。
试听/停止是 Host 播放意图，不写修订、dirty 或历史；只读可试听，不能改组件。
实际声音播放与范围辅助图形由运行/视口 Host 接入。

## 滚动与有界观察

正式属性 Tab 的 `scene-inspector-scroll` 由有限内容矩形分配高度；组件内容超出时通过同一滚动区到达。
`UiInputCollector.scroll` 已是逻辑内容偏移，正 Y 向下；平台已处理硬件方向。
未聚焦数值字段不把滚轮当参数修改。`Widget::bounds` 是原布局坐标，实际命中应使用
`UiScene::semantics_tree` 提供的平移后 bounds 和同一真实路由。

Cube 长度字段从 `ComponentInspectors::control_id(Some(component), "scene-geometry-length")` 定位，
不能按标签、旧路径或 WidgetId 猜作者身份。活动索引就绪后，`with_widget_bounded` 与
`semantics_subtree_bounded` 可观察同 ID 的真实 InputNumber、值、禁用状态及 bounds/clip。
隐藏、折叠、切 Tab、退休或索引未就绪均使旧目标不可用；展开动画只报告实际裁剪区域。
Host 还须核对窗口/DPR、来源版本、已接受 mesh 和实际输入目标，通用快照不证明任意像素遮挡。

## 回归要求

- 同类多实例、材质槽与控制点目标独立；普通刷新保留 Widget、折叠、焦点及缓冲。
- 旧事件、隐藏/只读/缺权限不能扩大写入能力；草稿取消不写作者，确认只进一次命令。
- 长面板滚动到实际字段后验证真实 bounds、命中与焦点，而非只断言 value。
- 有界只读观察前后作者字节、修订、dirty 和焦点不变。
- 正式 ProjectSession 的修改、Undo/Redo、保存重开，以及 Native 实际绘制/交互分别验收；
  共享改动增加 wasm 检查，Web 实体交互单列，保留式控件测试不能代替真实窗口。
