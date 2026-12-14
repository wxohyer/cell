# 共享三维场景视图

`scene_view` 是 Scene 编辑器与 Prefab 资源预览共用的三维呈现模块：
把已授权的不可变场景快照绘制到 Host 提供的 GPU 帧，提供拾取、观察相机、Gizmo 与临时候选预览。

## 职责与边界

- **负责**：静态/动画/特效/Gaussian 预览组合、显示缓存、实体拾取、辅助图形、交互几何和参数化候选准备。
- **调用方提供**：精确的 `SceneResourceSnapshot`、资源驻留数据、视口与共享 GPU 帧。
- **不负责**：项目查询授权、作者写入、ProjectSession、保存、历史、Run/Owner 授权和 GPU 队列提交。
  本包可以保有可丢弃的视图/交互 Draft，但确认的作品变更须由上层进入正式命令。

## 功能模块与核心类型

| 功能模块 | 核心类型 / 入口 | 作用 |
| --- | --- | --- |
| [预览组合](src/scene_preview.rs) | `ScenePreview`、`ParameterPreview` | 预览缓存、相机观察、拾取、渲染编码与候选安装 |
| [编辑交互](src/scene_interaction.rs) | `SceneInteraction`、`Lease` | 绑定项目/资产/实体/作者版本的 Gizmo 和参数草稿 |
| [变换手柄](src/scene_gizmo.rs) | `Tool`、`Handle` | 平移、旋转、缩放的手柄几何、命中与纯求解 |
| [参数手柄](src/parametric_gizmo.rs) | `ParameterHandle`、`ParameterDraft`、`ParameterDrag` | 尺寸、曲线控制点及手柄交互 |
| [候选准备](src/parametric_preparation.rs) | `ParametricPreparation`（内部） | 合并和取消派生几何准备，丢弃旧代次结果 |
| [辅助图形](src/scene_helpers.rs) | `ProjectedHelpers` | 灯光、相机、音源图标及范围线；仅返回真实作者实体目标 |
| [相机合同](../../player/src/scene/camera.rs) | `EditorViewSnapshot`、`RunCameraPlan` | 最后已呈现编辑视角与显式运行相机选择 |
| [运行状态](../../player/src/scene/runtime_overrides.rs) | `RuntimeSceneState` | 冻结来源上的 TRS/Active、Animator、场景时钟和原子运行投影 |
| [动画与特效](../../player/src/scene/scene_effects.rs) | `SceneEffects`、`SceneEffectsFrame` | 共用动画/特效采样，不另写一份仿真 |

优先读 `ScenePreview` 理解画面从何而来，读 `SceneInteraction` 理解交互租约；
运行语义的正式实现见 [`cell_player::scene`](../../player/README.md)。

## 预览与交互合同

- Scene 和 Prefab 通过 `ScenePreview::set_theme` 同步工作台主题。背景、网格、轴线、选中轮廓、
  灯光和相机等辅助图形只在视口绘制时取色。显式启用的摄影棚环境背景仍优先显示。
  切换主题保留相机、动画进度、显示设置和编辑草稿，运行画面与作品颜色保持独立。
- 编辑快照只从最后成功呈现帧导出，包含姿态、roll、透视/正交参数、裁剪及视口；等待中的导航或候选不覆盖它。
  无主 Camera 的运行必须显式提供该快照，不能在初始化时自动 fit 或猜测默认视角。
- 参数候选保持作者正文、修订和历史不变。Native 最多一个可取消后台 worker，更新合并到最新值；
  小候选在预算内直接准备，隐藏视图取消准备。GPU 编码并提交成功后才共同切换几何、来源和拾取数据。
- Web 单批候选上限为 65,536 渲染顶点、131,072 三角形、4,096 采样线段和 6 MiB 派生数据；
  超限给出诊断，不能将未完成候选显示为成功预览。
- Line 的近裁剪、固定逻辑像素宽度和屏幕距离拾取使用同一投影；Tube 与 Mesh 使用正式 PBR 缓存，
  Model 与 Generated 来源身份独立，选择高亮不改作者颜色。
- 灯光/Camera/AudioSource 辅助图形遵循活动状态，最多 128 个图标；音源命中半径 14px。
  选中启用的 3D 音源可显示内外半径（每帧最多 128 对，每圆 24 段），半径不随实体缩放改变，
  不新增作者几何、拖拽手柄或播放状态。

## 共享运行接入

上述相机、运行状态和动画特效由 `cell_player::scene` 提供。共享运行合同如下。

- `RuntimeSceneState` 持有冻结来源、运行覆盖、各 Animator 相位和场景时钟；renderer 只消费已采样投影。
  候选失败保留此前相位、帧和 sample epoch，不部分安装。
- Pause/Resume 保持相位；速度须有限且非负。Seek 接受 `[0, duration]` 并精确采样端点；
  Play 重启片段并清循环计数，Stop 回零但保留片段/速度/循环。父层级失活时冻结相关动画时钟。
- 混合特效的烟火使用与粒子一致的冻结锚点及时间。Scene、Prefab 预览在成功提交后调用 `ScenePreview::gpu_frame_presented`，定位后按帧重放。见[场景运行合同](../../player/docs/scene-runtime.md)。
- Animator 绑定的特效使用本实例相位/循环，场景时钟特效使用场景时间，Once 不隐式循环。
  运行采样不每帧扫描完整特效生命周期以计算 fit bounds。
- Prefab 内部对象保持 `ProjectedEntityId::Prefab` 命名空间，不写入作者实体索引。
  动态挂载和父级组合归 Host；嵌套 Prefab 定义尚不支持。`retire_prefab` 永久退役实例前缀及相关输出。
- 运行相机控制器仅取得冻结主 Camera 的导航权，消费设备无关意图；暂停/取消清持续输入与惯性。
  静止、暂停或尾部收敛后不持续请求帧；输入焦点与捕获租约归 Host。
  同实体 Transform setter 与启用控制器冲突时拒绝，父级组合的奇异/剪切候选也拒绝。
- GUI 可对显式 Animator 时钟特效启用首帧呈现门控；等待时间不补跳。
  无窗口 Host 默认不开启，停止或 Owner 退役释放状态。

## 依赖关系

主要直接依赖见 [Cargo.toml](Cargo.toml)：`scene_editor`/`cell_3d` 提供场景快照与投影数据，
`cell_player`（`scene`）提供共享运行合同，`editor_resources`/`effect_render_shared` 接入已准备资源，
`render`/`wgpu`/`eui_winit` 编码画面，`eui`/`eui_components`/`cell_graphics`/`math` 提供显示、图像与几何基础。
`cell_project`/`db` 只用于身份、版本及快照上下文，不意味着本包拥有项目会话。

Scene 编辑器与 `asset_preview` 都可依赖本包，高层前端不必互相依赖。
可选 `pathtrace` 转发 `render/pathtrace`；`pathtrace-denoise-oidn` 进一步启用降噪。

## 验证入口

```bash
cargo test --locked -p scene_view
cargo check --locked -p scene_view --target wasm32-unknown-unknown
```

构建前检查资源与环境，入口见[验证矩阵](../../docs/development/build-and-test.md#验证矩阵)。
Scene/Prefab 的真实拾取、Gizmo、相机、GPU 图像及 Web 交互需另做集成验收；列出命令不表示已执行。
