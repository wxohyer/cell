# 编辑器平移惯性与缓动

日期：2026-09-12。适用范围：UI 编辑器、Blueprint 编辑器和 3D Scene 视口。

## 调研结论

Cell 已有的缩放和控件状态动画使用可反向的 `animation::Transition`。画布平移是直接修改
瞬时 `pan` 或相机 `focus`，因此拖动结束后没有连续帧，也没有速度衰减。Ant Design 的 Motion
原则强调自然、连续和性能优先，并将中等交互时长控制在约 0.2 秒量级；Cell 采用相同方向，
但不照搬 Web 组件 API（[Ant Design Motion](https://ant.design/docs/spec/motion/)）。

## 当前实现

`math::PanInertia` 是三个编辑器共享的无分配速度积分器：

- 输入位移按 60 Hz 采样并与上一速度平滑混合，最大速度为 8,000 logical px/s；
- 释放后使用 140 ms 半衰期的指数衰减，积分结果与帧率无关；
- 单帧时间最多积分 100 ms，异常时间和非有限输入直接忽略；
- 缩放、旋转、适应场景、切换 UI 设计/预览和文档重绑会取消当前平移尾迹；
- 平移只改变临时视图/相机状态，不写入 UI、Blueprint 或 Scene 作者文档；
- `needs_continuous_redraw` 会在尾迹存在时保持宿主逐帧更新。

接入点是 UI Author 的 `pan`、Blueprint Canvas 的 `pan`，以及 3D `OrbitCamera::focus`。三者
都保留原有直接操控方向；惯性只在输入停止后继续一小段距离，避免拖动与编辑提交发生混淆。

## 验收

自动化覆盖共享积分器、UI Canvas、Blueprint Canvas 和 3D OrbitCamera 的释放后继续运动与
最终静止。原生视觉验收应在 macOS 触控板上检查 60 Hz 与 ProMotion 下的释放距离、停止时间、
缩放中断和切换文档清理；reduced-motion 偏好的宿主开关仍需单独接入。
