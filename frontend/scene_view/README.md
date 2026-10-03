# Shared Scene view

Owns the immutable snapshot-to-view projection, Gizmo Draft, Effect frame sampling and
ScenePreview renderer used by Scene editing and read-only Prefab previews. The caller
supplies one authorized SceneResourceSnapshot and the Host's GPU frame; no project
command, document storage, history or queue submission is owned here. This is a
low-level reusable view package, not another editor. Validate with
`cargo test --locked -p scene_view` and Cell Editor Scene/Prefab integration tests.

Scene helpers project Point, Sun, Spot, Area and Camera shapes into the viewport
overlay, with bounded hit targets mapped back to exact author entities. The
Inspector's “从此相机查看” overrides only observation state; Orbit navigation exits it.
作者相机的矩阵、eye 和正交化 right/up 同时供 Mesh、FX 与 Gaussian 使用；
Inspector 未确认的类型化参数只覆盖一次预览投影，不修改已接受的 Scene 快照。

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
