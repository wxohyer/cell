# Scene Inspector 组件分组规则

状态：已采纳，2026-09-28 起适用于 Scene 场景属性面板。

## 基本规则

1. 一个实际组件实例对应一个 Collapse。标题使用组件名称，例如 Transform、MeshRenderer、
   SkinnedMeshRenderer、GaussianRenderer、Animator、Camera、PointLight、DirectionalLight、
   SpotLight、AreaLight、PunctualLight、Light、
   PlaneMesh、CubeMesh、CircleMesh、UvSphereMesh、CylinderMesh、ConeMesh、TorusMesh、GridMesh、
   BezierCurve、NurbsCurve、Effect、AudioSource、AudioListener、PrefabInstance；Custom 使用其声明的类型名。
2. 同类型的多个组件分别成组，不按名称合并。组件不存在时不显示空组；未选中对象时
   只显示选择提示。对象名称属于实体信息，放在组件组之前。
3. 组件自身的字段、提示、校验状态、局部菜单均放在该组内。位置、旋转、缩放及其
   交互提示属于 Transform；材质槽和绑定状态属于对应的 MeshRenderer 或 PrefabInstance。
   不再在组件组外放一个混合所有组件的“材质绑定”区域。
4. PrefabInstance 的实例材质覆盖属于该实例组件，不能伪装为 Scene 中新增的渲染组件。
   Model、Prefab 定义内部的投影信息不得变成另一份可编辑的场景正文。
5. 已实现的专用编辑器继续使用原能力；五种灯光/相机组件在本组编辑类型化参数，
   参数化 Mesh/Curve 也在各自组件内编辑尺寸、细分、输出、表面及当前控制点；
   其余没有专用编辑器的组件展示只读概况。将来接入的新字段也必须进入所属组件组。

## 布局与身份

组件标题统一采用紧凑的 10px、1px 线宽折叠箭头，命中区域保留常规大小。
组内可以再按结构折叠复杂属性，但不能将另一组件的字段混入其中。
默认展开，折叠只改变视图，不提交命令、不修改文档 dirty 或 Undo。

动态组件组由 `inspector_component.eui.xml` 声明，按项目、场景、实体、组件完整身份
复用控件。作者 Revision、资源驻留版本不进入控件身份：普通刷新保留展开状态、
输入 WidgetId、焦点及编辑租约。切换实体或删除组件时撤销旧展示资格，迟到输入
不得重定向到新组件。Transform 保留现有固定挂载的专用编辑器及其授权版本检查。
灯光/相机数值在提交前仍是组件 Draft；确认时按完整参数组校验并指向确切 ComponentId。
颜色选择器在 UI 边界做 sRGB/线性转换，作者正文保存线性 RGB；非法数值留在字段并提示。
同一 Draft 可临时覆盖本场景视口的直接光、辅助图形和相机观察；取消或版本失效即恢复
已接受投影，不为预览写 Project Command。失焦或 Esc 后，仍按住的旧拖动不能绑定新修订。

每个支持材质编辑的组件拥有独立的槽选择与展示状态，共享同一已授权的材质目录和
资源快照。无关组件的材质槽不能出现在该组件的选择列表里。只读概况按作者及资源
驻留版本缓存，不能因为绘制每一帧而重新统计模型数据。

## 修改与验证

组件分组、折叠、槽选择均为前端视图状态。作品修改沿用 Project Command 和
ProjectSession，不新增保存、历史、Revision 或领域写入路径。

后续新增组件面板至少验证：

- 同类型多实例不会混合字段或材质目标；
- 普通属性、主题或资源回显不重建稳定控件，不展开用户折叠的组；
- 切换目标后旧控件事件失效，隐藏/只读/缺少权限不扩大写入能力；
- 修改、Undo/Redo、保存关闭重开仍通过同一作品命令；
- 原生实际应用绘制和交互；共享改动增加 wasm 编译，Web 实体交互单独报告。

## 参数化 Mesh 与 Curve

参数控件按组件完整身份挂载。数值字段声明非零首选宽度并采用横向拉伸 Slot；
布局回归检查实际 bounds、命中和归一化指针焦点，不能仅断言控件保存的 value。
作者版本变化保留控件和折叠状态；数值非法时保留文本，
领域纯校验拒绝完整候选。细分整数不能由前端自动舍入，法线及端盖只出现于支持的形体。
派生统计从已接受投影的正式几何生成结果读取，包括 UV 接缝或硬边复制后的实际顶点数；
尚未生成时显示轻量“预计”及“待几何生成”，临时候选标注“预览”。每次数值更新只做
结构与预算校验，不在 UI 同步生成大几何；最终生成校验仍由正式命令和预览管线执行。

“编辑控制点”按钮切换视口控制手柄的独立视图模式，状态由 SceneInteraction 回显；
圆转为自由曲线后仍为对象模式，需显式进入。只读组件可查看该模式，拖动和参数仍受权限约束。
控制点选择是视图状态，可在只读组件内检查各点；数值动作携带冻结帧的持久点 ID。
切点退役旧输入租约，不能把迟到的旧点输入重定向到新点。Bezier 手柄模式请求明确 Right
主侧，编辑左右手柄时主侧明确对应所编辑的边；模式约束由领域纯求解器执行。NURBS 次数
变更通过同一纯求解器重建节点并保留点位置及权重。圆转为自由曲线、端点闭合变化由独立
Project Command 分配点身份，不在 Widget 内生成作者 ID。

参数化 Mesh 与 Tube 使用正式 Generated 材质目标和一个稳定 surface 槽；Line 仅显示作者
线性颜色和像素宽度，材质控件隐藏。默认表面无需隐藏资产。

## 当前相机组件管理

实体级“添加组件”菜单读取领域 Adapter 的动态 affordance；只有完整默认配置可立即创建的
Camera、Orbit、PlanarMove、Fly、AudioSource 和 AudioListener 出现在这个入口。
AudioSource 可先使用空资源，绑定后才能试听；其他资源依赖组件沿已有资源关联入口创建。
控制器依赖同实体 Camera，三种类型互斥；这些约束由领域目录和正式 Command 共同判断。
每个可移除组件的标题菜单消费其 `component_remove` 能力；带控制器的 Camera 显示
“移除相机及控制器”。唯一 Transform 保持固定且不可移除。

控制器独立组展示启用、类型替换与全部配置参数。类型替换消费 `camera_controller_replace`，
替换后重建以新 ComponentId 为键的组；普通参数编辑保留身份。数值输入只产生原子纯 Draft
候选，完整配置校验失败不替换上一份合法候选。World-up、距离及俯仰的联动约束使用领域校验。
菜单命令键携带展示代号并冻结项目、文档、实体、组件与作者修订；旧 popup 和旧字段事件
不能获得新目标的写入资格。只读下保留配置展示并禁用结构与参数编辑。

当前材质绑定直接编辑，旧格式标志、升级按钮及版本转换 Tab 已删除。

## 有界滚动与输入坐标

正式 Scene Tab 的既有 ScrollView 使用稳定视图 ID `scene-inspector-scroll`，通过有限的 Tab
内容矩形分配高度；组件区保持正常内容高度，超出部分由同一 ScrollView 滚动。
300×900 的保留式 EUI 回归保持 Transform、Camera 与控制器全部展开，逐一滚到三种控制器
的所有可见数值字段并执行真实指针焦点验证，滚动和聚焦不修改作者正文。

`UiInputCollector.scroll` 已接收逻辑内容偏移：正 Y 向下、负 Y 向上，平台 Adapter 已处理
硬件滚轮方向。无焦点的数值字段不把滚动变成参数修改。ScrollView 通过子树平移绘制和命中；
`Widget::bounds` 保留原布局坐标，验收实际屏幕位置应读取 `UiScene::semantics_tree` 中该节点
的已平移 bounds，再使用同一命中路径验证，不能以原布局 Rect 判断字段不可达。


## 声音组件

每个 AudioSource 单独展示启用、声音资源、固定当前版本、自动播放、循环、音量、
音高/速度倍率、空间模式、内外半径、距离衰减、混音分组、最大同时播放数、超限规则、
淡入和淡出。2D 模式隐藏距离字段并保留作者配置。资源列表仅来自 Host 授权目录，
用资源名称选择；缺少或失去授权时显示不可用状态，不用 UUID 或 JSON 表单代替。
固定版本选择精确当前 AssetRevisionId；已经固定的旧版本保持原引用，不自动更新到新版本。
改变目录或可用版本会更换选择键代号，旧 popup 不能取得新资源的写入资格。

AudioListener 展示启用与场景主监听器选择，位置和方向始终来自所属 Transform。
Prefab 不展示抢占主监听器的操作。结构能力由 Adapter affordance 提供；只读状态
可以查看与试听声音，不能增加、移除或修改组件。数值沿现有 Begin/Update/Commit/Cancel
租约进入纯配置 Draft，整数并发数不能舍入；非法候选不替换上一份合法 Draft。

试听与停止是独立运行意图，交给 Host 的预览会话，不写作品 Revision、dirty 或 Undo。
标题、组件组和层级使用声音图标；声音范围可视化与实际播放由运行/视口 Host 接入。


## Cube 长度字段的有界只读观察

从 `ComponentInspectors::control_id(Some(component), "scene-geometry-length")` 解析当前字段，
组件组继续按项目、Scene 资源、实体和组件完整身份复用；不能按 label、旧路径或 WidgetId
推导作者目标。正常帧建立干净活动索引后，可用 `with_widget_bounded` 验证真实 InputNumber，
用 `semantics_subtree_bounded` 获取同 ID 的单叶值、禁用状态和窗口逻辑 bounds/clip。
该入口不要求兄弟 Dropdown、Typography 或颜色控件开放 bounded semantics。

正式 ScrollView、Collapse 正文和两层 Visibility 的裁剪/活动状态都参与观察。隐藏、完全折叠、
切换 Tab、组件退休、实体切换或索引未就绪时，旧目标不可用；开合过渡只报告实际正文 clip，
空的 bounds/clip/client 交集不可作为输入位置。宿主还应关联当前窗口/DPR、完整来源版本、
已接受 mesh 与实际输入 target；通用快照不能替代这些门，也不能证明任意像素遮挡。

保留式回归使用正式 ApplicationLayerHost / Workbench / Secondary SideBarHost / TabView 链、
本模块 Inspector 模板及动态组件模板，覆盖两个 Cube 的独立身份、滚动和命中、隐藏/折叠、
Tab 切换、组件/实体退休，以及作者序列化重建视图。只读观察前后作者字节、版本、dirty 与焦点
保持；这类回归不替代 Native 窗口视觉、真实输入和 ProjectSession 保存重开验收。
