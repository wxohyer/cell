# 场景灯光、相机与 Inspector 实施方案

状态：M1–M5 核心代码已接入；M6 的 Metal、wasm、离屏视觉及隔离原生窗口主要操作已验证，Web 实际操作和下述增强项未完成。日期：2026-10-03。初审基线 `main@08eaac93`，
交付前针对相关代码差异复核至 `04d9e892`。此期间已有其他工作提交，均保留。

用户已审阅实施方案并要求开始编码。本轮基线产物是
[三张视觉稿](../../design/products/cell-scene-lights-camera/README.md)与
[Inspector 规格](../../design/products/cell-scene-lights-camera/inspector-spec.md)。
本文描述交付目标；各阶段的实际完成状态以代码、测试和运行证据为准。

## 1. 目标与范围

1. Scene 视口与层级右键可以创建 Point、Sun/Directional、Spot、Area、Camera。
2. 每个创建预设一次生成 Entity + 唯一 Transform + 对应独立组件，自动选中并打开所属 Inspector。
3. 灯光和相机有可识别图标、可拾取的场景辅助图形，复用现有移动/旋转/缩放；
   专用参数手柄与 Inspector 共用 Draft。
4. Inspector 可修改实体信息、Transform 以及五种组件的有效参数；一次确认只形成一次作品命令。
5. Point/Sun 保持现有真实照明，Spot/Area 完成实际照明增量；Camera 支持观察预览及显式运行主相机。
6. GUI 与无窗口命令等价，支持 Undo/Redo、取消、权限、冲突和保存重开，分别验收 Native 与 Web。

首版不做旧工程自动迁移，不承诺旧格式兼容。只为新格式建立明确版本与旧 writer 拒绝边界。
首版不含点光/Spot/Area 阴影、面积光软阴影、IES、体积光、灯光链接、景深、物理镜头、
镜头轨道、多选批量编辑、运行中改写作者参数或完整 Blender 功能集。
Area 首版仅矩形、单面、有界采样近似；搜索式菜单和“从当前视角创建相机”可在核心闭环后增补。

## 2. 当前代码事实

以下为本次只读源码核查，不是重新执行的渲染测试。

| 部分 | 当前已有 | 本轮缺口与正式入口 |
| --- | --- | --- |
| Entity/Transform | 稳定 ID、父子层级、唯一 Transform；f64 TRS 与四元数校验 | 复用 [scene.rs](../../three_d/src/document/scene.rs)，不重建 ECS |
| 物理光 | `PunctualLight` 仅 Directional(lux)、Point(cd/range m) | [light.rs](../../three_d/src/light.rs)；旧 `LightKind::Spot` 不进入真实灯光投影 |
| 灯光创建 | 已有 `scene.light_create` 一次创建实体/Transform/灯光 | [editing.rs](../../editor/scene/src/editing.rs)、[project_adapter.rs](../../editor/scene/src/project_adapter.rs)；需携带初始 TRS 与新类型 |
| Camera 数据 | 存 projection、FOV、near/far；通用 component_add 可创建 | 缺完整校验、正交高度、原子相机对象创建和主相机合同 |
| Inspector | 一个实际组件实例一个 Collapse，稳定字段身份 | [组件容器](../../frontend/scene/src/inspector_components.rs)；灯光/相机目前主要只读摘要 |
| 输入/Gizmo | 有拖动阈值、右拖平移、TRS Draft、通用变换手柄 | [ImageViewport](../../eui_components/src/image_viewport.rs)、[scene_interaction.rs](../../frontend/scene_view/src/scene_interaction.rs)；补右击菜单与类型参数手柄 |
| 菜单 | EUI 已有 ContextRequested/ContextMenu；最新 `MenuItem::with_children` 已支持级联/键盘/边界翻转，层级有常规对象菜单 | [动作](../../eui/src/widgets/action.rs)、[ContextMenu](../../eui/src/widgets/context_menu.rs)、[层级](../../frontend/shared/src/hierarchy_tree.rs)；直接复用子菜单，补空白区创建及 Scene 菜单贡献 |
| 拾取 | 主要从 `projection.draws` 选模型几何 | [picking.rs](../../three_d/src/picking.rs)；无 mesh 灯光/相机需辅助命中代理 |
| 绘制 | 真实 Point/Sun 光照、单主方向阴影；现 Gizmo 是无深度的二维叠加 | [lighting.rs](../../render/src/three_d/lighting.rs)、[gizmo.rs](../../render/src/three_d/gizmo.rs)；补 Spot/Area 与世界线框深度路径 |
| 运行相机 | 由 Host 的 OrbitCamera observer 生成 | [scene_execution_view.rs](../../frontend/scene/src/scene_execution_view.rs)；不自动读取作者 Camera |

当前材质预览使用工作室灯光，Scene 模式才消费作者灯光；Unlit/MatCap 不能用作灯光生效验收。
当前单方向阴影按有效亮度选主光，同值用稳定身份排序，见
[方向阴影合同](../../render/docs/directional-shadows.md)。本轮沿用这一规则。

## 3. 数据与格式方案

### 3.1 四种独立灯光组件

| 作者组件 | 参数结构 | 共享运行投影 |
| --- | --- | --- |
| `PointLight` | 线性 RGB、cd、可选 range_meters | Punctual(Point) |
| `DirectionalLight` | 线性 RGB、illuminance_lux | Punctual(Directional)；UI 显示 Sun |
| `SpotLight` | 线性 RGB、cd、可选 range、内外半锥角 rad | Punctual(Spot) |
| `AreaLight` | 线性 RGB、luminous_flux_lm、局部 width/height | RectangleArea |

前三类参数结构同时被作者组件与 Model `PunctualLight` 引用，不复制规则。
`PointLight` 内不能再容纳任意枚举灯型、然后依赖运行时检查纠正错误类型。
`ProjectedLight` 保留稳定组件/实例身份与 world，扩展为 Punctual / RectangleArea 共用集合。
Model 的 glTF 灯光继续使用 `PunctualLight`，扩展 Spot 导入；Area 不伪装成 glTF punctual light。

组件新建预设含一个灯光或一个 Camera。现有组件组合能力保留；同类型多个组件仍分别显示，
命令精确指向 ComponentId。仅有一个可识别 Light/Camera 时层级用专属图标，混合多个类型时
用组合组件图标及类型提示；绝不从实体名称猜类型。

### 3.2 Camera 与主相机

Camera 配置使用明确的 Perspective(vertical_fov_degrees) / Orthographic(vertical_size_meters)
分支，near/far 以米表示。纯校验拒绝非有限值、无效角度、非正尺寸及 `near >= far`。
光学参数不乘入 Entity scale；世界位置与正交相机基独立推导。

Scene 新增可空的主相机引用，包含直接作者实体与 Camera 组件身份并验证归属。
外部命令还保留 Project/Asset 和修订边界。首版不允许把 Prefab 展开的派生 ComponentId
写入该引用；Prefab 定义可以含 Camera，但不拥有整个 Scene 的主相机选择。

- 删除主相机组件/实体时同一事务清空引用，Undo 恢复原 ID 及引用。
- 复制相机实体不改变主相机；复制 Scene 资产时按已有身份重映射表同步主相机引用。
- 无主相机时编辑与普通场景预览照常使用观察相机；启动正式 Scene 运行时给出
  “请先设置主相机”的明确诊断，不偷偷使用列表首项或当前编辑视角。
- 主相机或祖先 inactive 时启动拒绝；运行期间该相机失效时保留最后有效画面并暂停视图输出、
  发一次可见诊断。恢复或切换有效运行相机是运行状态，不能回写作者配置。

### 3.3 格式边界

拟议一次收敛为 Scene/Prefab schema 8、Project Head epoch 15；实施前核对编号未被其他工作占用。
带 Spot 的 Model 也声明新的格式能力/最低 epoch，不能继续声称与旧灯光 v2 完全相同。
新建作品使用新格式；旧工程不自动转换，不建立新的保存器或兼容正文副本。
旧 writer 在打开/写入 Head 时拒绝，不能只依赖它恰好解析某个 Scene 时才失败。

**必须同步处理的版本陷阱**：当前
[project_adapter.rs](../../editor/scene/src/project_adapter.rs) 的 895/1059 附近、
[prefab.rs](../../editor/scene/src/prefab.rs) 的 411/609 附近、
[attachment.rs](../../editor/scene/src/attachment.rs) 的 302 附近使用 `schema == 7` 或 `!= 7`。
新增 8 时要改成明确的共享行为格式能力判定，保留 Inline/Shared 行为源、复制、导入与资源包回归，
不能以“旧工程不兼容”为由破坏新 schema 的内嵌蓝图能力。

## 4. 命令、Draft 与输入

复用现有链路：SceneEditRequest → prepare_scene_edit → ProjectCommand::ApplySemanticAction →
Scene/Prefab Adapter → ProjectSession → 语义 Diff / History / 发布。
不得在 app、Widget 或 Gizmo 增加作品写入捷径。

| 意图 | 拟议正式操作 | 原子范围 |
| --- | --- | --- |
| 创建灯光 | 扩展 `scene.light_create` | 新 Entity、Transform、独立灯光组件、父级关系/顺序、名称与初始参数 |
| 创建相机 | 新增 `scene.camera_create` | 新 Entity、Transform、Camera 与父级关系 |
| 修改灯光 | 扩展 `scene.light_set` | 精确 ComponentId 的完整合法参数组 |
| 修改相机 | 新增 `scene.camera_set` | projection 与 near/far 完整候选 |
| 启用实体 | 新增/复用 `scene.entity_active_set` | Entity.active，后端按继承 active 输出 |
| 对齐相机到视角 | 复用 `scene.transform_set` | 冻结的目标姿态；求解本地 TRS 后前向回验，无法精确表达时零事务拒绝 |
| 设置主相机 | 新增 `scene.camera_main_set` | 当前 Scene 的显式引用 |

以上操作名是实施建议；若正式入口已有等价能力，应扩展原入口，不再建平行命令系统。
Prefab Adapter 同步翻译对应动作，只允许在唯一根下创建子实体；不开放第二根或 Scene 主相机操作。
Scene 内 Prefab 展开节点保留既有源定义只读边界。

创建携带初始姿态，不能先创建再发一次移动命令。菜单打开不持有作品变更，取消零事务。
Inspector 与参数 Gizmo 的 Begin/Update 只更新同一个类型化 Draft；确认一次命令，取消零写入。
完整候选校验不能靠每帧提交再 merge_key 合并代替。
普通字段在同一有效目标内离焦可以确认；窗口失焦、文档切换或权限/版本失效优先取消未确认交互。
冲突撤销预览和旧提交租约，保留失效文本仅用于比较；不能以新 Revision 直接重发旧 Draft。
本轮沿用现行 `Applied`/保存合同，不启用实验性内存接受协议。

复用 EUI `ContextRequested`。按用户补充，场景映射改为**右键点击打开菜单、Shift + 右键拖动平移**。
普通右拖不平移，超过点击阈值后不补弹菜单；Shift+右键未拖动也不弹菜单。
在右键按下时锁定本次模式，拖动中按放 Shift 不切换；Esc/失焦退休捕获与待发菜单。
设备按键、修饰键和阈值判断留在 ImageViewport/Input adapter，上层只消费 PanView/菜单意图，
不读取 Shift 或 pointer 状态。通过场景视口输入策略接入，不把其他 ImageViewport 使用方一起改掉。
左拖旋转、滚轮缩放与现有触控板手势保持当前映射；层级、菜单、快捷键和无窗口创建到同一领域请求。
菜单/字段失效不能吞掉已经 Applied 的迟到回执；未知写入结果不得自动重发。

## 5. 渲染与几何约定

### 5.1 Spot

沿 Point 距离衰减乘以锥角衰减。约束 `0 ≤ inner < outer ≤ π/2`，存半角 rad，
Inspector 展示全角 degree。遵循 [KHR_lights_punctual](https://github.com/KhronosGroup/glTF/tree/main/extensions/2.0/Khronos/KHR_lights_punctual#spot)
的边界，不拒绝合法 180° 外锥角，也不静默夹紧导入值。拒绝相等角，近似相等时 GPU 运算仍做数值保护。
180° 辅助形状用有限半球/圆弧，不使用 tan(π/2)。光轴由世界 `-Z` 方向归一化，
range 和角度不被对象缩放重定义。父级非均匀/负缩放下的方向约定与辅助图形使用同一计算。
更改角度只更新灯光/辅助数据，不重新上传静态模型顶点或读取贴图。

### 5.2 Area

首版是局部 XY 矩形、单面 -Z、均匀 Lambert 发光面。世界两条边向量叉积的模为面积 A，
父级剪切下可形成平行四边形。使用 inverse-transpose 变换本地 -Z 并归一化作为正面，
让四角绕序、采样和 Gizmo 法线一致；负缩放不能产生互相矛盾的正反面。

总通量为 Φ 时，亮度参数为 `L = Φ / (πA)`。每个等面积样本贡献为
`BRDF × L × cos_emit × cos_receive × (A/N) / r²`；若现有 BRDF 路径已乘接收面余弦，则不重复相乘。
颜色使用相对线性 RGB 倍率；本版不宣称已做严格光谱/色度学流明转换。

使用固定居中分层采样，不做帧间随机闪烁。默认 4 点、质量档最多 16 点是候选配置，
必须用近场、小接收物、低粗糙度高光和运动场景实测；明显离散亮点不能算验收通过。
若 4/16 点不能满足目标，先回到质量/范围决策，不默认为已达到 Blender 的结果。
零面积/退化方向拒绝；极近距离需统一有限值下限与能量尖峰回归。
当前不提供遮挡采样，因此 Area 会穿墙照亮，这是首版无面积光阴影的实际限制。

### 5.3 预算与缓存

候选预算：最终可见组合物理灯总数 ≤32，Area≤4，每 Area≤16 样本，面积采样合计≤64。
这些上限覆盖导入 Model 灯光、静态/动态 Prefab 与所有相关 Run Owner 合并后的投影，
不是只在单个 Scene 文件内计数。满额应原子拒绝或明确诊断，不能静默截断光源。
该候选最坏仍约有 92 次直接光 BRDF 评估/像素，尚未证明达到目标帧率，M5 必须测量后定稿。

参数与 Transform 修改只失效灯光数据、受影响阴影/采样与辅助图形；维持静态模型/纹理缓存。
保留完整稳定身份，防止不同实例的灯、相机或编辑辅助缓存互相复用。
Sun 阴影继续使用已有单主方向光 PCF；不把 Sun 阴影成功当作其他灯已支持阴影。

### 5.4 辅助图形与相机

现有无深度二维 Gizmo 可复用屏幕图标和变换手柄。另加可读场景深度的世界辅助线通道，
用相同辅助投影生成绘制数据和命中代理，避免两套近似几何。
中心图标、遮挡虚线与命中优先级按照设计稿约定；大坐标相对 camera origin 转 f32 后绘制。
新增预算限制线段数、圆环细分、命中候选和近裁剪工作量。

Camera 投影保留完整组件身份、世界位姿与光学参数。编辑 Orbit 独立于作者 Camera；
Camera Preview 采用只读授权快照，运行读取冻结 Scene 的显式主相机并经 Run/Owner 边界解析。
Renderer 消费投影，不能直接读 Widget、Inspector 或作者文档。
切换投影采用该模式默认值并允许构图变化；不隐式依赖 Orbit 深度。
对齐视角须先用统一前向/上向/roll 规则求本地 TRS，再回验世界相机姿态；
父级非均匀缩放导致不可表达剪切或数值退化时明确拒绝，不以近似分解冒充对齐成功。

## 6. 实施阶段与完成条件

| 阶段 | 主要工作及所有权 | 完成条件 |
| --- | --- | --- |
| M0 设计定稿 | 分级菜单、字段、首版光照质量与相机规则 | 用户已要求开始编码；采用推荐的第一张方向 |
| M1 领域和命令 | `three_d` 参数/四组件/Camera/schema；`editor/scene` 原子动作、Diff；`project` 版本屏障 | 已完成，详见 [M1 验证记录](evidence/scene-lights-camera-m1-2026-10-03/README.md) |
| M2 创建、基础 Inspector | `frontend/scene` 字段模板/层级图标，`ImageViewport` 上下文及Shift平移策略，app 菜单与Command接线；正式图标包 | 五种对象都能创建和编辑；Point/Sun真实光照；右键菜单与Shift+右拖平移不冲突；GUI与无窗口等价 |
| M3 辅助图形与参数拖动 | `scene_view` 辅助投影/拾取/Draft；`render` 深度线框；参数与Inspector联动 | 无mesh对象可选；TRS和参数拖动一次确认，取消零写入；遮挡/DPI/重叠选择通过 |
| M4 Spot 与相机 | Spot renderer/glTF导入；Camera透视/正交、查看/对齐、主相机及运行Host | Spot锥角真实像素变化；相机位置/方向与视锥/预览一致；主相机生命周期和运行边界通过 |
| M5 Area 与性能 | 矩形Area投影/有界积分、能量与世界面积、预算/缓存 | 尺寸与旋转真实改变光照；不退化为中心点光；近场/高光/多灯表现与耗时可接受 |
| M6 平台与交付 | Native/Web真实操作、保存关闭重开、视觉与GPU证据、文档 | 分别报告自动测试、构建、Native、Web、视觉、性能；每阶段独立可回退提交 |

本次代码已经接通四种灯光与相机的视口/层级创建、Inspector、可拾取辅助图形、Spot/Area
实际照明及显式主相机运行视角。[当前测试与七张离屏截图](evidence/scene-lights-camera-ui-render-2026-10-03/README.md)
记录了已验证的边界。仍需完成按深度遮挡的世界辅助线、参数 Gizmo 专用手柄、相机对齐当前视图、
Area 最大采样的目标帧率测量、Shift+右拖的窗口人工复测，以及实际浏览器操作验收。
浏览器实测已尝试：Trunk/wasm-bindgen 可构建页面，但 Chrome 在图形后端初始化时报
`RuntimeError: memory access out of bounds`，未到场景交互层；详情见上述证据记录。

具体修改入口：

- `three_d/src/light.rs`、`document/scene.rs`、`document/prefab.rs`、`document/scene_codec.rs`、
  `projection.rs`、`picking.rs`、`asset/mod.rs`。
- `editor/scene/src/editing.rs`、`discovery.rs`、`project_adapter.rs`、`prefab.rs`、`attachment.rs`。
- `frontend/scene/src/inspector_components.rs`、`inspector_transform.rs`、`hierarchy.rs` 及本地 XML/CSS；
  新类型编辑器拆为小模块，不继续把全部字段堆进一个大函数。
- `frontend/scene_view/src/scene_preview.rs`、`scene_gizmo.rs`、`scene_interaction.rs`；
  `eui_components/src/image_viewport.rs` 和共享层级菜单扩展点。
- `render/src/three_d/lighting.rs`、`static_preview.wgsl`、`gizmo.rs`/新辅助线模块；
  `three_d_tools/src/lighting.rs` 的 Spot 导入与格式能力。
- `frontend/scene/src/scene_execution_view.rs`、`app/cell_editor/src/runtime_scene_host.rs`；
  app 的 Controller/菜单只组合正式能力，不持有第二份组件正文。

## 7. 验收矩阵

| 维度 | 必须验证 |
| --- | --- |
| 原子创建 | 每种预设一次事务生成实体/Transform/组件；一次Undo删除，一次Redo恢复同一逻辑身份；失败无残留 |
| 输入 | 右击打开菜单、Shift+右拖平移、普通右拖不平移、Shift中途按放模式锁定、释放不误弹；触控板/键盘菜单；输入框焦点隔离；切Tab/权限变化/旧source不得误创建 |
| 属性 | 非有限值、非法角度、near/far、零面积、非零缩放、多个同类组件、完整ComponentId |
| 连续编辑 | 100次Draft更新不改变权威/历史；确认1次；普通字段有效blur确认；窗口失焦/换文档取消；冲突文本保留但旧lease不能重发；迟到Applied不丢失 |
| 持久化 | GUI与无窗口动作等价；保存→关闭→重开→复核四灯/相机字段、TRS、层级和主相机 |
| 图形与拾取 | 灯/相机无mesh也可选；中心图标和线框遮挡规则一致；近裁剪、远距离、重叠、1×/2×DPI |
| 光照 | Scene模式PBR下逐灯开关、颜色/强度/位置/方向/范围/锥角/面积变化；Unlit不被误照亮 |
| Area | 固定通量放大面积、父级非均匀缩放/剪切/镜像；近场、低粗糙度、遮挡无阴影限制；采样预算 |
| Camera | 透视/正交、动态aspect、位置/方向/roll、裁剪；编辑Orbit隔离；删除/复制/禁用主相机及Undo |
| 组合/版本 | Scene/Prefab唯一根、Model Spot导入、Prefab运行组合预算、schema8共享行为源不退化 |
| 资源/性能 | 参数变化不重传静态几何或重读贴图；稳定字段不逐帧重建；CPU/GPU时间、上传量、辅助线/灯光预算 |
| 平台 | Native真实右击/拖动/属性编辑和视觉；wasm检查及Chrome实际同流程；工具限制单独记录，不以编译替代 |

构建前执行环境/LFS检查，使用锁定工具链和 `--locked`。按阶段运行受影响包测试；跨 crate 改动
同时验证调用方，最终按验证矩阵运行适当 workspace/all-targets 门禁。通过后不无故重复扩大测试。
现有 `editor/scene/tests/physical_light_editing.rs` 是原子编辑和无窗口对等的复用入口。

## 8. 设计阶段记录（历史）

设计阶段完成源码只读核查、三个设计方向、五类组件 Inspector 规格与本实施方案；当时未修改 Rust、XML、CSS、
shader、正式图标包、Cargo 配置或用户工程，当时尚未执行新增功能的构建、测试或 GPU/运行验收。
当前运行界面观察用于确认 Cell 的工作区风格；三张图片是生成式设计稿。

M1 起按阶段提交并记录实际验证。调整菜单展示不改变组件、命令、Draft、Inspector 和渲染边界。

## 参考与约束

- [Editor 输入、Command 与作品权威契约](../architecture/editor-interaction-command-contract.md)
- [Scene / Prefab / Model 层级与组件](../architecture/scene-hierarchy-and-components.md)
- [当前 Inspector 分组规则](../../frontend/scene/docs/inspector.md)
- [当前显示与阴影合同](../../render/docs/directional-shadows.md)
- [Blender 灯光参考](https://docs.blender.org/UATEST/manual/en/4.5/render/lights/light_object.html)
- [Blender Gizmo 参考](https://docs.blender.org/manual/en/latest/editors/3dview/display/gizmo.html)
- [Blender 相机观察参考](https://docs.blender.org/manual/en/latest/editors/3dview/navigate/camera_view.html)
