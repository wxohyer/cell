# 共享 Scene 运行与呈现

本目录拥有唯一的 Scene/Prefab 运行状态、相机导航、Animator/Effect 采样和只读光栅呈现。
`frontend/scene_view` 与 `frontend/scene` 的原入口仅重导出这些实现，作者 Gizmo、Inspector、
Project 加载和连续编辑 Draft 留在各自编辑模块。

- `runtime_overrides.rs`：`RuntimeSceneState`，唯一推进运行 TRS、Active、Animator、相机与模拟时间。
- `scene_effects.rs`：在同一采样时刻准备机械投影、挂点与 Effect；冻结帧保留同一资源所有者。
- `runtime_camera_controller.rs`：相机控制的原子候选、失败回滚与导航状态。
- `camera_input.rs`（`hosts` feature）：唯一的 canonical 输入到 `NavigationIntent` 适配；
  Editor 原模块仅重导出，Native 复用相同手势。UI 遮挡、焦点、捕获与 AX 顺序由共享
  `RuntimeUiHost::update_input_frame_in_regions` 全局批次仲裁，App 负责运行身份和相机来源退休。
- `execution.rs`：`SceneRenderSnapshot` / `SceneRenderSource`，仅读取已提交采样，不推进时间。
- `execution_view.rs`：`SceneExecutionView`，使用既有 Renderer 处理 GPU 帧、缓存、预算与退休。
- `render_source.rs`：共享 sealed CPU 资源到渲染接口的只读适配。
- `camera.rs`：主相机解析、冻结一次性的视角输入及投影数学；不拥有编辑偏好或窗口循环。
- `effect_render.rs`：Effect 的唯一 CPU 资源与范围准备，原 `effect_render_shared` 转调此处。

输入是 `cell_resources::scene::SceneRuntimeSnapshot`。作者包装器通过资源层的中立读取/转换
trait 接入，作者来源与固定历史版本别名校验仍由 Editor Adapter 执行，运行层不查询 Project。
正式输入由上层核验来源、Program/BindingPlan 和能力政策；来源戳用于完整内容身份比较，
不能作为执行权限。运行采样和作者修改分别持有冻结 Arc；后续作者投影更新不会写入运行输入。

每个运行状态持有封闭的 `PreparedRuntimeProjection`，复用准确不可变输入的作者元数据、
生成几何和惰性 Model 层级准备。缓存只保留本次成功投影使用的 Model，不随激活组合无限累积；
动态 TRS、Active、完整目标、展开预算、世界矩阵和资源关联仍逐次检查。资源 residency 更新
在原候选中重建准备对象，失败不替换旧来源、投影或采样代际。该 CPU 缓存不授予执行权限。

运行激活校验与动画／特效组帧消费同一次基础投影。相机意图读取同相位的已提交投影，
变更后仍经原子候选完成最终采样；时间推进保留动画父级更新在导航之前的顺序。
空导航和零时间 Scene 服务不克隆无变化状态；Host 的多 Owner／合并预算失败回滚保持。

Native 文件播放器和编辑器使用同一个 Host 与只读帧合同。pathtrace 本版仅 Unsupported
占位，未迁入专用执行、OIDN 或相关发行依赖。窗口、事件循环、包选择和外部授权策略由 App
组合根与窄平台适配负责。

`test_support` 仅在测试或显式 `test-support` feature 中编译，提供共用的小型真实模型/动画/
Effect 夹具。私有 RuntimeState、相机与运行 GPU 缓存回归随唯一实现迁移；作者集成回归保留原前端路径。
构建、自动测试与实际 Native/Web/声音/视觉验收分别记录，代码迁移不代表实际运行验收已完成。

来源累计准入统一使用 `cell_resources::scene_budget::SceneSourceBudget`；Host 只保留错误映射，
仍对 input、已准备和已挂载来源的并集进行真实 Arc 去重，包含原始音频数据。
独立发行加载在同一统计中额外计自有共享 CPU cache 的 settled 高水位；编辑器的全局 cache
不随单个 Run 计入。此来源/缓存限制与加载 admission credit、Reader 租约分别成立，
不代表整个进程或 GPU 的 RSS 上界。

运行视口默认高档。Host 可用 `SceneExecutionView::set_raster_quality` 或对应双眼入口临时选择
Low / Balanced / High，切档使暂停画面的缓存失效，不改作品、相机或模拟进度。标准及高档
在场景与特效完成线性合成后，对显示映射后的高对比边缘做方向性抗锯齿。
它复用当前视口的 HDR 目标，体积效果仍读取原有单样本深度，EUI 文字和控件随后独立合成。

## 混合特效的时间与实例

同一 EffectComponent 可同时输出粒子、烟火和浅水面。场景与所有挂载的 Prefab 共用四个活动浅水系统的上限。发布后运行器按相同的 Effect 定义、组件实例、系统 ID 和相位生成[浅水面](../../render/docs/courseware-effects.md#浅水面)，无需将网格或逐帧模拟结果写入发布包。双目共享一次模拟，分别绘制各自的投影。暂停定位期间持续请求重绘，直到到达目标步。重开场景或销毁运行视图会释放对应的模拟状态。

每个烟火系统使用具名锚点、实例种子、颜色与强度，以及场景或 Animator 采样得到的周期、相位和定位代次。
静态和动态 Prefab 使用展开后的组件实例身份。每个视图按实例和系统 ID 隔离求解场，整幅场景同时最多启用四个烟火系统，每个最多 262,144 体素。超限的候选帧会报错。

[SceneFireRenderer](../../render/src/fire_scene/runtime.rs) 只接收当前已接受帧。Host 呈现后调用
`world_view_presented`，求解器按 60 Hz 固定步追到目标相位，单次回执最多三步。含持续发射器的周期烟火在同一播放代次跨周期保留流场，先累积 120 Hz tick 再换算为 60 Hz 步。同场爆发只在初始点火时触发，纯爆发系统仍逐周期重播。手动定位、重播、回退到已求解步之前和新建实例，从本周期初始条件重算，不补算之前各轮。
定位和低帧率下，体积可能暂时落后于解析粒子，暂停后仍会补齐最后一帧。移动相机不改变模拟时间。
勾选「照亮场景」后，每个系统会按实际火焰发光量提供最多四盏动态点光，与现有场景灯或默认摄影棚补光叠加。灯光跟随体积的实际模拟步，包括定位后的补算过程。灯光只存在于当前视图，既不产生场景实体，也不占用作者灯光身份。
启用阴影时，每个视图最多四盏火光会随发光中心更新[六面阴影图](../../render/docs/courseware-effects.md#烟火点光阴影)。[烟雾体积阴影](../../render/docs/courseware-effects.md#烟雾体积阴影)读取同一步的烟雾场，按火光到模型或地面的距离衰减直射光。关闭模型投影仍可接收烟影，关闭接收则跳过两种遮挡。其他灯光的贡献保持独立。
[体积光与烟雾自阴影](../../render/docs/courseware-effects.md#体积光与烟雾自阴影)沿用同帧火光和稀疏烟密度。独立烟源和 Prefab 内的烟雾也可受光。关闭视图阴影保留散射，移动相机时重新计算入射光，不推进模拟。
[跨烟域遮挡与多次散射](../../render/docs/courseware-effects.md#跨烟域遮挡与多次散射)使用同一视图内的活动烟域，包含独立特效和挂载的 Prefab。火光沿途受多层烟雾衰减，二阶和三阶散射为背光区域提供间接光。纯烟雾场景也能接收方向光。
停用或移除实例释放对应的流场。设备能力不足时保留普通特效并记录诊断。详见[合成约定](../../render/docs/courseware-effects.md)。
