# Shared Scene view

Owns the immutable snapshot-to-view projection, Gizmo Draft, Effect frame sampling and
ScenePreview renderer used by Scene editing and read-only Prefab previews. The caller
supplies one authorized SceneResourceSnapshot and the Host's GPU frame; no project
command, document storage, history or queue submission is owned here. This is a
low-level reusable view package, not another editor. Validate with
`cargo test --locked -p scene_view` and Cell Editor Scene/Prefab integration tests.

Scene helpers project Point, Sun, Spot, Area, Camera and AudioSource shapes into the viewport
overlay, with bounded hit targets mapped back to exact author entities. The
Inspector's “从此相机查看” overrides only observation state; Orbit navigation exits it.
作者相机的矩阵、eye 和正交化 right/up 同时供 Mesh、FX 与 Gaussian 使用；
Inspector 未确认的类型化参数只覆盖一次预览投影，不修改已接受的 Scene 快照。

Scene 编辑器的动画片段列表按名称、完整稳定版本身份依次排序；首次选择与下一片段使用同一
确定顺序，不按动画名称识别教学阶段。项目运行仍按显式选择或 Animator 作者绑定选择动画，
课件阶段顺序与定位保存在项目 Blueprint 中。

## Frozen runtime instances

[`RuntimeSceneState`](src/runtime_overrides.rs) owns one immutable source lease,
local Transform/Active overrides, per-Animator phase integrators, one scene clock,
and an atomic projection/FX sample. It owns no Project writer or author body.
Scene execution and application Scene/Prefab owners consume this same driver;
Run/Owner-qualified handles and lifecycle authorization belong to their Host.

Entity getters return local TRS and the local active flag. Parent inactivity
suppresses the entire subtree's geometry, Gaussian, light and FX output. Enabling
an originally inactive entity is supported by rebuilding the projection from
its immutable source. Enabled unsupported Custom/Controller components, invalid
clips/targets, failed sampling and resource-budget failures reject the complete
candidate and retain the previous phase, frame and sample epoch.

Each Animator retains clip, phase, cycle count, speed, loop and playback state.
Pause/Resume preserves phase; speed is finite and nonnegative (zero is legal),
and only changes future elapsed integration. Seek accepts `[0, duration]` without
clamping, preserves cycle count and playback state, and samples the endpoint
exactly; the next positive looping advance wraps. Play restarts even the same
clip and resets cycle count; Stop returns to zero while retaining clip/speed/loop.
Inactive Animator clocks freeze until their hierarchy is re-enabled. The global
scene pause freezes all simulation clocks while runtime setters can still
resample a paused frame. Declared scene-clock FX use scene time; Animator-bound FX
use only their own instance phase/cycles. Runtime Once FX do not silently repeat.

`animator_seek_checked` exposes the same seek and atomic sampling transaction with
typed unavailable, AssetError, sample-epoch budget and opaque sampling failures.
The original `animator_seek` remains its String-error adapter; callers never need
to infer error kinds from Display text. Both preserve the old candidate on failure.

Runtime Prefab children retain `ProjectedEntityId::Prefab { instance, entity }`
and component equivalents. No internal entity is added to author
`local_to_entity`. Dynamic Prefab owners use their own frozen driver; mounting,
namespace remapping and parent composition belong to the application Host.
Nested Prefab definitions remain unsupported. GPU submission and cameras stay
outside this module; `sample_epoch` includes paused pose/control changes and
resident-resource updates so a renderer can invalidate a cached frame.

Runtime sampling only assembles the current mechanical pose and FX frame. It
does not scan whole effect lifecycles for viewport-fit bounds on every advance.
Explicit editor viewport fitting retains that bounds calculation; disabling it
in runtime changes neither simulation output nor the sampled projection.

`RuntimeSceneState::retire_prefab` adds a permanent instance-prefix tombstone in
one sampled candidate. Internal projected entities, geometry, lights, Gaussian
outputs, FX and Animator clocks are retired. Effects elsewhere that depend on
that prefix stop output as well. Other instances retain their identities/phases;
old targets cannot be reactivated. Frozen author components and `local_to_entity`
remain unchanged.

GUI Host 可为显式 Animator 时钟的特效启用首次呈现门控：仅相关 Animator 在首个完整机械/特效 GPU 帧提交前保留相位，Scene 时钟及无关动画继续。提交就绪后按之后的 elapsed 推进，不补跳等待时间；无窗口 Host 默认不启用。停止/Owner 退役释放该运行状态，不写作者正文。

## 参数化作者预览

Mesh/Curve 参数候选通过 `ParametricPreparation` 构造临时的不可变 Scene 快照，
保持作者、Project revision 与历史不变。Native 的大候选只运行一个可取消后台 worker；
更新请求合并到最后值，旧代次结果被丢弃。小候选在预估计算预算内立即准备。
视图用 `gpu_frame_demand().cpu_preparation_pending` 继续轮询；GPU 提交成功后才同时更新
呈现几何、源快照与 picker，等待期间保留上次图像。隐藏视图取消未完成准备。
浏览器的本轮单批准备上限为65536渲染顶点、131072三角形、4096采样线段及6MiB派生数据；超限提供明确诊断，
当前实现不把未计算的大候选显示为成功预览。

Line 使用世界定位、近裁剪和固定逻辑像素宽度，正常深度测试，编辑与运行共用 renderer；
其屏幕距离 picker 与渲染共用裁剪投影，闭合缝也参与拾取。选择高亮只改变编辑颜色。
Tube 和八种 Mesh 进入正式 PBR 几何缓存；源身份明确区分 Model 与 Generated。


## 场景预览相机快照

`ScenePreview::capture_editor_view` 只导出最后成功呈现帧的 `EditorViewSnapshot`，
等待中的相机导航和几何候选不会覆盖它。快照包含实际观察姿态（包括“从此相机查看”的
roll）、透视 FOV、正交高度、裁剪范围、轨道中心/距离和逻辑视口尺寸；没有 Serde 实现。
`RunCameraPlan::from_source` 统一预览入口：未指定主相机时需要显式编辑快照，已有普通
Camera 同样采用后备视角；显式失效主引用或与冻结来源不匹配的计划返回错误。
后备视角只属于运行内存，导航修改 observer，不修改作品或历史。


## 运行相机控制器

`RuntimeSceneState::install_camera_controller` 只给冻结主 Camera 的启用控制器取得导航权，
初始化保持作者姿态；重复安装不重置运行状态。`camera_intent` 消费设备无关意图，
`advance` 在同一运行候选内推进时间、父投影、相机状态、局部 TRS 和临时正交高度；
失败保留之前的时钟、控制器与完整画面。Renderer 直接消费最终 `projection.cameras`，
多个 View 使用同一运行实例的姿态。`pause` 和 Cancel 清持续轴、速度及惯性，恢复需新输入。
`camera_navigation_active` 只为有效持续移动和平滑/惯性尾巴请求后续帧，1e-5阈值清尾后停止刷新；
未动的控制器、暂停状态和取消后均不请求后台帧。
同实体 `set_transform` 与启用控制器冲突时明确拒绝；父节点允许组合，奇异或剪切候选拒绝。
当前 Animator 只采样 Model 节点，不直接驱动 Scene Camera/父实体 TRS；不能据此声称已验收
Scene 相机父级动画。运行输入的焦点/消费/捕获租约归 Host 的窄 Input Adapter。
Camera 视锥继续使用共享 helper；选中 Orbit Camera 显示只读 pivot/距离辅助线，不写作者 Mesh。

## Audio distance helpers

AudioSource entities without meshes retain a viewport speaker glyph and the existing 14px
hit radius. Only actual author entity identities are exposed; inactive projected entities
and expanded Prefab-local targets do not become new editable author targets. Multiple
sources on one entity share its speaker glyph, within the existing 128-helper icon budget.

`ProjectedHelpers::add_selected_audio_ranges` adds read-only inner and outer world-distance
guides for enabled 3D sources on the selected active author entity. Each radius uses three
world-aligned, 24-segment great circles through the existing finite/near-depth projection
and world-line overlay path. Zero inner radius has no visible circle; 2D or disabled sources
do not show distance guides. The per-frame source limit is 128 radius pairs. Entity/parent
scale and orientation do not multiply radii; the origin follows the projected world pose.
These guides add no hit targets, radius drag handles, persistent geometry or playback state.
The Host invokes the selected-range method when assembling its helper mesh; Inspector
Drafts can supply an unpublished immutable preview source through that same path.
