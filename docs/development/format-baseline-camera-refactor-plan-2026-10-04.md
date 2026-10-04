# 文件格式新基线与相机控制器重构实施方案

状态：P0–P5 代码与格式基线已实施；P6 自动、真实 GPU 与浏览器存储回归通过；整库门禁已完成，唯一失败修复后 App 全目标复验通过；Web 可视创建/预演/Inspector/冷启动重开已验；Native 窗口与持续键盘移动仍待验。日期：2026-10-04。源码核对基线：`main@3d0ffc48`。

本方案把当前已经实现的作品能力作为新起点：废弃旧 Cell 工程的兼容与转换，统一当前文件格式；
新增轨道、平面漫游、自由飞行三种相机控制器；场景预览未设置主相机时继承当前编辑视角。
临时预览相机仅存在于运行内存，不进入作者文档或持久存储。

依据用户提供的《Transform + Camera + CameraController》资料及当前源码重新核对。
资料中保留旧工程、通过版本迁移新增控制器，以及“已有 Camera 但未设主相机就报错”的建议，
均由本次用户要求取代。本文记录已批准的设计决策、删除范围、实施顺序及验收条件；实际实施与验证见[证据记录](evidence/format-baseline-camera-2026-10-04/README.md)。

## 一 本次采用的决策

1. **所有 Cell 自有持久格式以当前完整结构初始化为 v1。** 加上必填的新格式基线标识，
   只读写这一个基线，不提供旧文件读入、自动升级、手工转换或旧格式导出。
2. **相机策略由配置决定，不由 schema 数字决定。** `main_camera == None` 时，场景预览
   使用点击预览时的编辑视角快照；场景内有没有其他 Camera 不影响这一规则。
3. **有效主相机优先。** 显式主引用存在但失效、禁用或姿态不可用时显示错误，不能悄悄换成编辑视角。
4. **三个新增项是相机控制器组件。** 保留一个 Camera 光学模型，新增
   `OrbitCameraController`、`PlanarMoveCameraController`、`FlyCameraController`，
   共用控制器接口、目录和运行调度；不复制三套 Camera 光学字段。
5. **控制器运行只改运行状态。** 初始 Transform、Camera 和控制配置持久保存；运行位置、
   速度、按键轴、惯性、轨道中心、临时正交缩放和指针捕获不保存、不加入 Undo。
6. **删除格式兼容，保留当前数据可靠性。** Revision、精确资源版本、Undo/Redo、CAS/hash、
   权限、单写者租约、当前格式事务恢复均继续作为新工程的基础能力。

“废弃旧项目”在本方案中表示停止支持和迁移。磁盘旧项目目录的实际清理是独立操作，
不由程序重构批量删除。新样例、QA 工程和测试工厂全部按新基线重新创建。

## 二 审批基线的源码事实与重构落点

| 范围 | 当前源码事实 | 本次改变 |
| --- | --- | --- |
| Project | Manifest 2、Catalog 2、Head 支持 2–16、Session 3，仍有多代打开和迁移路径 | 新基线身份下全部归一为 1，新建直接发布当前结构 |
| Scene 与 Prefab | 正式参数化作者格式 9，历史 1–8 及按功能 opt-in 构造器仍在 | 当前完整结构加控制器定义构成新 v1，统一默认构造器 |
| UI | 当前格式 5，旧布局、行为和组合格式的转换链仍在 | 保留当前父边 Slot、资源实例、公开 Slot、行为附件结构 |
| Blueprint 与 Library | 当前 Program/Library 4，旧文档、LegacyMain、旧行为表示仍在 | 统一当前 Program、完整图身份、事件主图和附件；保留 Function/Task 独立图 |
| Model 与导入草稿 | Model 根据内容输出 1/2/3/4，导入草稿也有多版本输出 | 固定输出包含当前全部能力的新 v1，不按出现的特性选择旧格式 |
| Camera | 同实体 Transform 提供姿态，Camera 保存透视/正交、FOV、高度和 near/far；Scene 保存单一主相机引用 | 保留分工，补齐唯一 Camera、控制器依赖与互斥规则 |
| 正式预演 | 标题栏走 ApplicationRun；另有旧 SceneRun 应用编排状态 | 收敛到一个正式场景预览入口及同一 CameraPlan |
| 编辑视角 | `active_scene_observer()` 只复制 orbit；实际画面还可能来自“从此相机查看” | 导出最后成功呈现的完整有效视角，不能只复制 orbit |
| 运行视角 | RuntimeScenePresentation 从默认 orbit 初始化，首次 encode 还会 fit | 明确传入冻结视角；后备相机首帧禁止默认初始化和自动 fit 覆盖 |
| 运行输入 | 当前输入改 observer，有主相机时渲染忽略 observer；暂停门控也不完整 | 输入驱动真正选中的运行相机，统一焦点、暂停和取消边界 |

主要事实入口：

- [项目清单](../../db/src/project_layout.rs)、[发布与 Head](../../project/src/publication.rs)、
  [Session 引用](../../project/src/session_refs.rs)、[资源包](../../project/src/resource_package.rs)。
- [Scene](../../three_d/src/document/scene.rs)、[Prefab](../../three_d/src/document/prefab.rs)、
  [UI Adapter](../../editor/ui/src/project_adapter.rs)、[Blueprint codec](../../editor/blueprint/src/program_document.rs)。
- [正式预演启动](../../app/cell_editor/src/ui/application_run.rs)、
  [运行视图](../../app/cell_editor/src/runtime_scene_surface.rs)、
  [编辑视图](../../frontend/scene_view/src/scene_preview.rs)、
  [相机选择](../../frontend/scene_view/src/scene_camera.rs)、
  [运行 overrides](../../frontend/scene_view/src/runtime_overrides.rs)。

已有文档不能直接作为当前版本清单：`db/README.md`、`project-state-format.md`、
`project-container-format.md` 仍有过时 Head/包状态；自动化 schema 的兼容表也落后于源码。
实施时统一更新当前说明，历史设计和验收记录保留日期与历史身份。

## 三 文件格式的新基线

### 3.1 格式身份与版本号

建议新基线标识固定为 `cell-baseline-1`，与每类格式自己的身份及版本共同校验。例如：

```json
{
  "format_generation": "cell-baseline-1",
  "schema_id": "cell.scene",
  "schema_version": 1
}
```

以上只示意头部。项目 Manifest 可继续使用已有 `format` / `format_version` 命名，
但同样必须包含 `format_generation`；这里不为字段表面一致重复包一层完整文档信封。

- 基线标识必须显式存在，不能通过 Serde 默认值补齐；各格式只接受自己的当前身份和版本 1。
- 旧工程和旧独立文件即使也写着版本 1，缺少新基线标识仍拒绝；不尝试其他旧 decoder。
- 新基线但未知版本同样明确拒绝，不“尽量读取”后丢字段重存。
- 校验覆盖 Project、独立文档、包、剪贴板及导入入口，不能只检查 project.json。
- 建立一份可机读的格式清单，记录格式身份、当前版本、codec/validator 所有者、Schema 文件和测试入口。
  检查器核对实际常量/注册描述与清单，自动化能力清单从当前登记生成，不再维护逐代兼容表。
- 共享的是身份和校验合同，各领域保留正文及 codec 所有权。本轮不为统一编号引入通用文档框架，
  也不增加 `cell_id`、`cell_semantics`、`cell_permission` 的反向依赖。

控制器数据结构一起纳入这次 Scene/Prefab v1 定义。正式基线发布前的开发样例可以重建，
不先发布缺控制器的 v1，再立刻为了本次同一需求制造 v2 迁移。

### 3.2 格式范围

下表数字仅是本次迁移删除清单的源码快照，实施后以格式清单及实际 codec 为准。

| 格式族 | 当前结构 | 新基线保留的内容 |
| --- | --- | --- |
| Project Manifest / Catalog / Head | 2 / 2 / 16 | 当前项目设置、活动/退休身份、目录与入口、完整发布指针 |
| Session / publication journal | 3 / 2或3 | 当前 DraftRef/CAS、完整目标前后像、提交阶段和可靠恢复 |
| 写租约 / 恢复 sidecar | Lease 2、当前 recovery 结构 | 可靠进程身份、心跳、会话/项目/Head 绑定；换新身份或 magic |
| Scene / Prefab | 9 | 当前实体、组件、层级、灯光、Camera、参数化 Mesh/Curve、稳定材质、行为附件，加三种控制器 |
| UI | 5 | 当前布局、Builtin/ResourceInstance、公开 Slot、事件输出和附件 |
| Blueprint Program / Library | 4 | 当前 Definition/Graph/Pin 身份、事件主图、Function/Task、Inline/Shared 附件和需求声明 |
| Model | 按内容 1–4 | 当前 mesh、灯光、skin、Spot 等完整能力固定一套结构 |
| Material / Texture / Animation / Effect | 1 | 当前全部字段及严格验证，补新基线身份 |
| Resource/Prefab ImportDraft | 多版本 | 当前完整导入候选与动画、材质、绑定数据，不再按内容选择旧版本 |
| ImportRecord / SourceMap / ImportReport | 1 | 当前来源、身份映射与导入报告 |
| Cell 资源包 | 1/2及旧 raw 分支 | 当前完整包结构、依赖与身份重映射，换新 magic/基线 |
| Blueprint / UI / Scene 片段 | 多种旧信封 | 当前完整复制内容与身份映射；新基线剪贴板格式 |
| Cell 自有用户状态、缓存和报告 | 多为 1 | 今后写出的格式纳入清单；需要隔离的索引/缓存换命名空间，不读取旧项目列表 |
| Cell Semantic / Automation / Remote 协议 | Semantic 2、Automation/Remote 1 | 当前结构在新基线下归一；边界有新身份/握手，旧能力与迁移操作删除 |

**不是文件 schema 的数字不能机械改为 1：**作品修订、资源版本 ID、Session generation、
缓存 generation、节点/组件持久 ID、参数生成器算法版本、ABI 指纹以及 Cargo 依赖版本均保留自己的语义。
同一个新项目内部仍然有历史版本、Undo、Checkpoint 和精确 pin。

第三方 glTF/FBX/图片、MCP 规范版本及 IndexedDB 平台建库版本不属于旧 Cell 文件兼容。
保留外部格式导入和平台必要机制；新的 Cell 输出统一为当前基线。Web 索引和项目库另用新命名空间，
防止旧工程被最近项目自动重开；不通过删除 IndexedDB 的初始化回调来“删除迁移”。
模型顶点、纹理等原始 Blob 继续作为内容寻址字节，由资源描述定义和校验其布局，不给每个 Blob 强加 JSON 头。
历史验收日志、截图和报告保留原件，不为了格式统一重写过去的证据。Remote 也须拒绝旧 peer；
没有可用 Gateway 环境时只验证传输合同和拒绝行为，不宣称服务端已升级或部署。

### 3.3 删除和保留的边界

| 删除或收敛 | 必须保留 |
| --- | --- |
| 旧格式探测、版本范围接受、按版本切换 codec、旧字段别名和旧正文表示 | 当前格式的严格解析、重复键/未知字段策略、预算、有限值、层级与引用校验 |
| `domain_migration`、`prepared_migration`、旧 Head epoch 屏障与格式升级意图 | 当前 Project Command、事务 Prepared/Applying/Applied/Aborted、未知结果处理与恢复 |
| 旧 RON ProjectRepository/LegacyProjectImporter 及确定无当前调用的旧状态仓库 | 当前 ResourceRepository、操作历史、CAS/hash、退休身份、精确资源引用 |
| `migrate_*`、旧格式 Adapter opt-in 构造器、旧 UI 布局转换、旧 Blueprint main/behavior 表示 | 当前唯一默认构造器、正式领域 Adapter、Inline/Shared、Function/Task 和当前事件主图 |
| 升级项目/布局/行为/灯光格式的菜单、Command、权限项和 Agent 工具描述 | 新项目创建、当前包导入、正常外改接收、权限及只读检查 |
| 迁移备份的专用保留根和迁移成功测试 | 当前/历史 Catalog、Checkpoint、tombstone、草稿、Undo、pending journal 的保留与故障注入 |

具体删除入口重点包括：

- `project/src/domain_migration.rs`（删除入口）、`project/src/prepared_migration.rs`（删除入口）、
  [受管状态](../../project/src/managed.rs)、[Session 引用](../../project/src/session_refs.rs)、
  [项目设置](../../project/src/settings.rs)、`db/src/legacy_import.rs`（删除入口）。
- [Scene 旧 codec](../../three_d/src/document/scene_codec.rs)、
  [材质绑定升级](../../three_d/src/document/material_bindings.rs)、
  [Scene Adapter](../../editor/scene/src/project_adapter.rs)、[Prefab Adapter](../../editor/scene/src/prefab.rs)。
- [Blueprint Adapter](../../editor/blueprint/src/project_adapter.rs)、
  [Program Adapter](../../editor/blueprint/src/program_adapter.rs)、
  `editor/ui/src/layout_migration.rs`（删除入口）、[UI Adapter](../../editor/ui/src/project_adapter.rs)。

实施按符号及实际调用闭包删除，不按 `legacy` / `default` / `migration` 字符串批量删除。
例如 `staging.rs` 同时含当前发布辅助；`PunctualLight` 仍服务正式 Model/渲染；
`NodeTemplate::LEGACY_ALL` 中还有现用节点；合法默认值也不都属于兼容代码。
先把当前职责拆出来，再删除旧链条、导出和调用方。

新建工程直接得到当前 Manifest、Head、Catalog、Session 和领域注册，不再先造旧工程然后调用升级。
打开先只读预检 Manifest、Head 及本次可能恢复的 journal/recovery 头部，防止新 Manifest 包着旧状态。
拒绝旧基线时不创建迁移日志、不恢复写入、不改旧文件；
取得当前格式写租约后再次核对身份，避免预检和打开之间的外部替换。

## 四 统一场景预览相机

### 4.1 相机选择规则

| 条件 | 场景预览行为 |
| --- | --- |
| `main_camera == None`，没有任何 Camera | 捕获并使用编辑视角后备相机 |
| `main_camera == None`，已有一个或多个 Camera | 同样使用编辑视角，不选第一个 Camera |
| 有有效主相机，没有启用的控制器 | 使用该相机；没有用户导航驱动，明确的动画/蓝图驱动仍按规则生效 |
| 有有效主相机和启用控制器 | 使用相机光学参数及该控制器驱动的运行姿态 |
| 显式主引用失效、实体/祖先禁用、相机投影无效 | 清楚报错，不静默切到后备相机 |
| 同实体多 Camera、多控制器或孤立控制器 | 当前领域校验拒绝，不用后备策略掩盖无效正文 |
| 删除主相机后 main 被原子清空 | 下一次预览使用当时新的编辑视角快照 |

规则不再出现 `schema < 8` 或 `schema >= 8`。如果先改 schema 数字而留下这些分支，
新 v1 会被误当旧格式，甚至忽略有效主相机；相机策略必须先独立出来再切换格式。

普通项目运行、独立 CLI/无窗口运行没有“当前编辑视角”这一隐式来源。
统一解析器接受显式运行上下文：ScenePreview 可以提供内存 view seed；其他运行没有主相机也没有
显式 seed 时返回明确诊断，不偷读活动 Widget。本期不为后备快照建立持久文件或传输格式。

### 4.2 运行相机计划与完整快照

```text
RunCameraPlan
  Authored     { camera identity, optional controller identity }
  EditorFallback { EditorViewSnapshot }
```

`EditorViewSnapshot` 从**最后成功呈现、属于当前项目与文档的有效视角**导出，包含：

- 世界 eye、完整方向/正交基或 quaternion，保留 roll；
- 透视/正交模式、垂直 FOV 或正交可见高度、裁剪值与裁剪策略；
- pivot、distance、scene center/radius、标准视图标记；
- 当前导航类型、配置与初始化所需状态，以及 View/呈现帧身份。

“从此相机查看”时也必须导出实际画面使用的姿态和光学值。仅复制 orbit、只取位置方向、
或把尚未显示的异步候选作为当前视角都不满足要求。没有有效呈现快照时提示等待视图就绪。

点击预览时同时冻结来源身份与快照；异步准备完成后复核来源，不能再次采样后来变化的编辑视角。
ApplicationRun 安装后备 rig 时显式使用该快照，禁止默认 orbit 和首帧 fit 将它覆盖。
同宽高比下首帧视角一致；运行区域比例不同则保留垂直 FOV/正交高度及中心方向，按新比例展开画面，
不为了适配窗口擅自移动相机。

后备 rig 不进入 Scene.entities，不分配持久 Entity/Component ID，不实现作品序列化；
不写 Project/Document、资源包、自动保存、Session 恢复记录、dirty、Revision 或 Undo。
它归 Run/Owner/View 生命周期所有。开始时清除按住的键、捕获和惯性尾巴；Stop 丢弃全部临时状态，
再次 Start 重新捕获。编辑器已有视图偏好与这个临时运行快照是不同数据。

### 4.3 入口收敛

以 ApplicationRun 的 ScenePreview 作为正式应用入口。核对并迁接旧 `SceneRunUi` 的菜单、
标题栏、暂停/停止、来源失效、资源清理和自动化调用后，删除重复的应用编排状态及不可达分支。
2026-10-04 根据用户进一步清理全部残留的要求，将旧 Scene Session 测试迁接当前
`RuntimeSceneState` / `SceneRenderSource` / `encode_source` 后移除兼容 facade。
当前纯运行服务、CameraPlan 及有价值的 GPU、暂停恢复和资源释放回归继续保留。

准备、安装、输入和 Mesh/FX/Gaussian 绘制读取同一个计划及有效相机状态。
保留现有可见诊断、失败暂停、显式重试、上一完整帧和 GPU 图像退役合同。

## 五 三种相机控制器

### 5.1 实体结构和初始参数

```text
Entity
  Transform
  Camera
  OrbitCameraController | PlanarMoveCameraController | FlyCameraController
```

每个实体恰好一个 Transform，最多一个 Camera，最多一个相机控制器；控制器依赖同实体 Camera。
控制器自己的 `enabled` 只控制导航，禁用不删除配置。仅选中的运行相机获得用户输入控制权。
配置使用类型化结构和静态能力目录，不引入任意 Custom JSON 或动态插件加载框架。

以下为建议的首版参数，具体数值在实现时以操作测试微调，进入正式 v1 前冻结。

| 控制器 | 持久配置 | 初始与运行语义 |
| --- | --- | --- |
| Orbit 轨道 | enabled；初始焦点距离10m；距离边界0.05–10000m；旋转灵敏度0.25°/逻辑像素；平移/缩放倍率1；俯仰边界；惯性开关与衰减；正交高度边界 | 初始 pivot=eye+forward×焦点距离，保留作者姿态，不因挂组件而跳转；运行 pivot 随平移改变。透视缩放采用 dolly，正交缩放改临时可见高度 |
| PlanarMove 平面漫游 | enabled；移动速度3m/s；加速倍率4；world up；转向灵敏度0.15°/逻辑像素；俯仰边界；平滑参数 | 前后左右的控制增量投影到 world up 的正交平面；Q/E 沿 world up 升降，不抵消父节点运动。首版没有碰撞、重力或自动落地 |
| Fly 自由飞行 | enabled；移动速度5m/s；加速倍率4；world up；转向灵敏度0.15°/逻辑像素；俯仰边界；平滑参数 | 前后、左右、升降三轴移动。首版保留作者初始 roll，但不提供额外滚转输入 |

Transform 是初始姿态的唯一作者来源，Camera 是初始光学的唯一作者来源。
控制器不再持久保存第二份 eye/rotation。首版 Orbit 使用焦点距离推导初始 pivot，避免与 Transform
形成两个互相争夺初始方向的作者字段；编辑后备视角则保留编辑器已有的真实 pivot。

所有数值需有限，方向向量需可归一，min/max 有序；输入轴对角归一，时间积分有上限/有限子步预算，
长帧和恢复不能瞬移。初始姿态不在初始化或第一次 Look 时突然夹紧；已经位于俯仰约束外时，
禁止继续向外的增量，允许连续回到范围内。PlanarMove 朝向垂直时保留上次有效水平朝向，
初始化则由完整相机 right 与 world up 求稳定水平基，不能归一化零向量。

### 5.2 运行状态与姿态所有权

纯求解器输入为当前状态、配置、语义意图和 dt，输出候选姿态/控制器状态；不读取键盘、Widget、窗口或 GPU。
复用 RuntimeSceneState，在一个原子运行更新中安装控制器状态、local TRS 及必要的临时光学 override，
重算共享投影并更新 runtime sample epoch。渲染只消费结果，不推进控制器时间。
父级动画采样、控制器积分状态、TRS、光学及最终相机 pose 校验属于同一候选；失败不能只回滚
Transform 却消耗 dt、惯性或速度。作者相机运行状态由 Run + Owner + 完整 Camera 身份唯一持有；
同一相机的多个 View 显示同一姿态，仅隔离输入租约，不能各建一份相机权威。后备 rig 才按具体 View 临时隔离。

正交缩放需要临时 optical override，不能用实体 scale 冒充相机缩放。
该 override 与运动状态一样只在运行内存中，结束后恢复作者 Camera 参数。

启用并取得控制权的 Controller 是该相机实体姿态的单一驱动者。
静态可分析的 Animator/Blueprint 同目标直接写入在准备时诊断；动态目标在运行写入前由同一驱动权检查拒绝，
不依赖“谁最后执行”决定位置。无 Controller 或禁用 Controller 时，已有明确动画/蓝图驱动可以工作。

父级变换可以参与组合：先采样当前父世界变换，再求解控制增量并转回局部 TRS。
父变换不可逆或结果无法表示成合法 TRS 时保留上一有效状态并显示诊断，不静默近似，也不转写作者 Transform。

### 5.3 输入与生命周期

建议默认交互：Orbit 沿用轨道拖动、Shift+右键平移、滚轮/捏合缩放；PlanarMove 和 Fly 均用
WASD、Q/E 升降和拖动转向；Shift 为加速。这些绑定属于 Input 配置，不进入控制器求解器。
2026-10-04 根据用户的 Q/E 验收反馈补充 PlanarMove 升降，替代首版仅保持自身高度的交互限制。
继承的是导航方式，编辑器的添加菜单、删除实体和变换编辑命令不会随相机带入运行。

- Input/EUI/窄适配器将设备输入变成 Move、Look、Orbit、Pan、Zoom、Cancel 等意图。
- 只有获得合法焦点/捕获租约的运行视口接收导航；文本、IME、Console、菜单、模态框和运行 HUD
  已消费的输入不能再次驱动相机。WASD 不能作为全窗口轮询按键。
- 失焦、暂停、停止、切项目/文档、Owner 更换和异常均清除持续轴、速度和捕获。
  恢复不能把旧的按住状态当作新操作，需新的有效输入边沿。
- 本期暂停冻结控制器；暂停后自由观察模式不混入这次实现。
- 首版 Native/Web 统一按住拖动转向，分别验收捕获。pointer lock 和无限相对鼠标输入留待后续独立能力，
  本轮不引入它的获取/退出流程；不能把“编译支持”宣称为完整输入行为已经验证。

## 六 Inspector 与组件命令

Camera 保持光学参数、设为主相机和从相机查看。相机实体没有控制器时显示“添加控制器”；
已有控制器以独立组件折叠区展示类型、启用、参数、替换和删除。三种类型全部完成后再全部对外开放。

一般添加组件入口消费领域能力目录，按实体当前组件、权限、依赖、互斥和资源需求筛选。
第一版覆盖正式已实现目录，不承诺任意组件都能自由删除或以缺失资源的半成品状态加入。
保留唯一 Transform；参数化 Mesh、导入 Renderer 等已有互斥规则也在同一目录中说明。

| 操作 | 作者事务规则 |
| --- | --- |
| 添加控制器 | 同实体 Camera 必须存在，没有其他控制器；一次 Command 创建组件 |
| 编辑参数/启用 | 保留组件身份；连续交互只更新 Draft，确认一次 Command，取消无作者历史 |
| 替换类型 | 一次原子替换，创建新组件身份、退休旧身份；Undo 恢复原身份和参数。旧控件迟到事件失效 |
| 删除控制器 | 一次 Command；相机与初始姿态保留 |
| 删除带控制器的 Camera | 操作明确显示“移除相机及控制器”，同事务清空相应 main 引用，不能留下孤立控制器 |
| 引用目标被删除/替换 | 完整引用校验；没有明确映射规则时拒绝，不能让其他作者引用悄悄指向新类型 |

扩展现有 `scene.component_add/remove` 和类型化编辑入口，补 Controller replace/set。
GUI、Agent、CLI 共享同一 Project Command、基线、权限、Diff 和 Undo，不建 Inspector 写入旁路。
错误必须由领域执行层拒绝，不能只靠按钮灰态。

场景添加菜单可提供轨道/平面漫游/自由飞行相机预设，作为同一正式创建命令的快捷入口：
一次创建 Entity + Transform + Camera + 选定控制器；普通 Camera 仍可单独创建。
创建不会暗中修改 main 引用；是否设主相机是明确的作者操作。

图标按现有 Cell SVG 体系实现24px及16px版本：轨道用焦点环绕弧，平面漫游用平面与水平箭头，
自由飞行用空间方向箭头。共享相机视锥 Gizmo；Orbit 可显示选中时的 pivot 和距离辅助，
不为控制器生成可保存 Mesh。图标在组件目录、菜单、Hierarchy 和 Inspector 中一致。

## 七 模块所有权

| 模块 | 重构后的职责 |
| --- | --- |
| math | f64 姿态、轨道/平面/自由移动通用求解，不依赖领域、Input、UI、GPU |
| three_d | 唯一当前 Scene/Prefab/资源格式、控制器配置及纯规则、GPU/UI 无关控制器状态与求解分派 |
| editor/scene | 组件能力描述、作者命令、完整 Diff、依赖/引用检查及 Scene/Prefab 一致性 |
| scene_view | 有效编辑快照导出、CameraPlan、运行 overrides/控制器原子更新与相机适配 |
| frontend/scene | Inspector、组件菜单、图标映射与 Draft；只发语义操作 |
| input / EUI / 窄 adapter | 设备输入解释、消费、焦点、捕获和取消；不持有作品写入能力 |
| render | 消费有效 camera pose/projection；原 Orbit 纯数学逐步下沉，不放领域控制器和 Widget 规则 |
| app | 单一预演入口、异步准备与复核、Run/Owner/View 生命周期、HUD/多视图路由 |
| project / db / storage | Project 统一命令与当前格式发布；db 资源状态与身份；storage 仍只提供字节与原子存储 |

遵守[输入与作品权威契约](../architecture/editor-interaction-command-contract.md)。
不借本次工作另外引入可写 Scene 副本、运行时 Widget 状态权威或每帧作者事务。

## 八 实施阶段与提交边界

| 阶段 | 交付内容 | 完成门禁 |
| --- | --- | --- |
| P0 冻结合同 | 格式清单、新基线身份、当前唯一正文、删除符号与调用方清单；Controller v1、CameraPlan和输入规则 | 每个版本域有所有者；明确当前恢复与旧迁移的分界；方案获审阅后开始 |
| P1 统一预览相机 | 导出实际编辑快照；ApplicationRun传递/冻结CameraPlan；None继承/Some验证；消除默认orbit与首帧fit覆盖；收敛重复应用入口 | 无Camera、普通Camera未main、有效/失效main均有真实首帧与生命周期验证；不按schema分流 |
| P2 格式断代 | Project/db、所有领域codec、包/片段、当前工厂、Adapter注册一次切到新身份/v1；纳入Controller数据；删除旧转换/API/UI入口 | 全目标编译与当前格式测试通过；新建→编辑→保存→重开闭环；旧输入零写入拒绝 |
| P3 控制器运行与命令 | 按Orbit→PlanarMove→Fly分别完成纯求解、驱动权、运行override、输入租约和共用组件命令 | 每种类型真实改变画面；父级/冲突/焦点/暂停测试通过才登记为可用 |
| P4 完整Inspector | 组件目录、添加/删除/替换、参数Draft、相机创建预设和图标/Gizmo | GUI与无窗口Command等价；一次事务、Undo/Redo、冲突与保存重开 |
| P5 样例及文档收口 | 新建QA与示例工程；更新导入工具、自动化schema、当前README/架构；删除剩余不可达兼容代码及旧升级菜单 | 无生产旧codec/版本转换入口；历史材料不再冒充当前规范 |
| P6 集成验收 | Native/Web真实创建、编辑、预演、暂停/停止、保存重开及故障注入；最终包和提交 | 代码、自动测试、GPU、Native、Web证据分开交付，未验证项明确列出 |

P2 是完整格式切换的集成边界，可以按 Project/db、领域、包/工具拆分内部提交，
但整组一致前不发布给新工程使用，不提供临时双格式读取器。P3 每种控制器可以独立提交和验收。
P2 先固定完整控制器编解码与校验；对应运行能力在 P3 验收前不登记可用，也不开放 GUI/公开命令创建。
每阶段提交使用中文说明；完成后主动提交。没有额外要求时不推送远端。

## 九 必做验收

**新基线：**旧版本1、旧当前Manifest/Head/Scene、缺基线标识、新基线未知版本均被明确拒绝，
文件字节不变；新建不产生迁移目录/意图。当前格式事务在准备、应用、发布前后中断仍能正确恢复。
损坏hash、缺块、两写者、只读、外改、精确pin、复制与包导入身份重映射继续验证。

**后备相机：**无相机和有普通Camera未main两种情况都通过；覆盖透视、正交、六个标准视图、
从Camera查看、异步候选尚未呈现、视口比例变化、准备中切文档和迟到结果。
运行前后比较作者字节、dirty、Project/author Revision、Undo和持久文件集合；保存重开没有临时相机。

**控制器：**三种模式、启停、参数边界、斜向等速、大dt、初始roll、正交缩放、父级TRS与动画、
不可逆父变换、直接驱动冲突；输入经过文本/IME/菜单/Console/HUD不得漏到相机，失焦和恢复无残余移动。
停止后重新开始恢复作者初始状态；不同 Run/Owner 的状态不串联，同一相机多 View 共享姿态但不串输入租约。

**组件作者操作：**完整身份、依赖、唯一性与引用规则；GUI与无窗口命令等价；Draft零作者写入、
确认一次事务、取消/冲突/迟到回执、Undo/Redo、保存重开。替换类型不复用旧对象身份。

按锁定工具链先检查LFS；运行受影响包、跨crate全目标、wasm、文档和依赖边界检查。
Native与浏览器分别做真实操作和画面检查；编译、fixture、旧工程曾经通过的记录均不能替代新基线验收。

## 十 本次方案的边界

本次包含格式断代与兼容代码清理、相机预览策略、三种控制器及其组件编辑。
不包含角色碰撞/重力/地形跟随、相机路径动画、动态控制器插件、旧工程转换，
也不把当前正在试验的内存优先作者模式或其他发布架构改造顺带并入。

现有序列化格式、Project epoch 与当前恢复实现交织，是主要工作风险；通过唯一新基线工厂、
严格入口拒绝、逐类删除和当前格式故障注入控制。新建样例复用需要的第三方源素材重新导入，
不以旧工程兼容作为完成条件。

本轮只进行了源码/资料审计与方案编写，没有修改产品代码、格式文件或用户工程，也没有运行构建或GUI验收。
