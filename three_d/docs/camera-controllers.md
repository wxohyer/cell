# 相机控制器作者配置

Scene/Prefab 使用唯一 `cell-baseline-1`、明确格式身份、版本1。三个独立组件配置属于同一
作者格式，不再保存独立 Controller 文件版本。当前模块只定义纯配置与校验；运行驱动、
输入租约、Inspector 开放属于各自实施阶段，不由本模块的编解码测试证明。

```text
Entity
  Transform
  Camera
  OrbitCameraController | PlanarMoveCameraController | FlyCameraController
```

每实体恰好一个 Transform，Camera 最多一个，控制器最多一个；控制器依赖同实体 Camera。
Camera 移除级联控制器并清空对应 main 引用，全部属于同一作者候选；引用与事务由 Project
Adapter 再验证。Controller 配置不改变初始姿态权威：Transform 提供 eye/rotation，Camera
提供光学，Orbit 初始 focus_distance 推导 pivot。运行状态不进入这些可序列化结构。

运行视口聚焦时，PlanarMove 与 Fly 均支持 WASD、Q 下降、E 上升、Shift 加速及拖动转向。
PlanarMove 的 WASD 沿 world_up 的正交平面移动，Q/E 沿归一化 world_up 升降；Fly 的
三个方向沿相机局部 right/up/forward 移动。Orbit 不消费这些移动按键。松键后按配置平滑
减速；失焦、暂停、停止或取消清除输入，旧按键的 repeat 不能重新启动移动。

| 配置字段 | 默认 | 单位与约束 |
| --- | --- | --- |
| enabled | true | 禁用导航仍需配置合法 |
| Orbit focus_distance | 10 | 米，在 min/max_distance 内 |
| Orbit min/max_distance | 0.05 / 10000 | 米，0 < min < max ≤ 1e9 |
| Orbit rotation_sensitivity_deg | 0.25 | 度/逻辑像素，0–10 |
| Orbit pan/zoom_multiplier | 1 / 1 | 0 < value ≤ 100 |
| Orbit min/max_pitch_deg | -89 / 89 | -90 < min < max < 90 |
| Orbit inertia_enabled / inertia_decay | true / 12 | 衰减为每秒指数系数，0 < decay ≤ 1000 |
| Orbit min/max_orthographic_height | 0.05 / 10000 | 米，0 < min < max ≤ 1e9 |
| PlanarMove / Fly movement_speed | 3 / 5 | 米/秒，0–1e6 |
| PlanarMove / Fly boost_multiplier | 4 | 0 < value ≤ 100 |
| PlanarMove / Fly world_up | [0,1,0] | 有限可归一向量，长度 > 1e-12 |
| PlanarMove / Fly look_sensitivity_deg | 0.15 | 度/逻辑像素，0–10 |
| PlanarMove / Fly min/max_pitch_deg | -89 / 89 | -90 < min < max < 90 |
| PlanarMove / Fly smoothing_seconds | 0.1 | 秒，0–10 |

所有数值为 f64，拒绝 NaN/Infinity。字段严格解析：缺必填字段不通过 Rust Default 补齐，
未知字段（包括 pivot、velocity、按键与捕获）拒绝。配置 Default 仅供正式新对象创建。
初始姿态超出俯仰区间不是作者错误；运行实现应限制向外增量并允许连续回到范围，不能在
初次初始化或第一帧 Look 时突然夹紧作者朝向。

`CameraControllerKind` 提供稳定 type_id；`CameraControllerConfig` 是命令/运行便利枚举，
有 `from_component/into_component/kind/enabled/validate`，不提供作品写入或第二份状态权威。
新增组件必须经过同一 Scene/Prefab Project Command。替换应退休旧 Component 身份、分配
新身份并生成完整 Diff；该规则由上层 Adapter 执行。
