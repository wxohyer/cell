# 新基线场景 Web 可视验收

日期：2026-10-04。代码基线 `main@b81e103d`。实际 Web 生成物来自附属工作树 `171111e6`，其源码树与该主分支提交相同；[本轮重新构建](continue-web-build.log)退出 0。测试访问 `http://127.0.0.1:8099/`，在 Codex IAB 通过真实菜单、键盘、指针操作完成，没有通过脚本改写作者状态。临时验收视口为 1280×900，便于操作完整 Inspector。

工程 `CameraBaselineQA-2026-10-04`，项目身份 `project:01a106ac-bd87-7921-8143-0bfc55ff779b`，资源 `Scenes/New Scene.scene`。工程通过 GUI 新建并保存到此浏览器的实际项目存储；未改用户原有工程。

## 已验证

| 操作 | 实际结果 | 证据 |
| --- | --- | --- |
| 文件菜单新建工程、创建 Scene、打开资源 | 项目目录和 Scene 可见，场景首帧有网格 | [刷新后注册表](web-reopen-project-picker.jpg) |
| 场景右键 → Mesh → Cube | 方盒、Transform 和参数化组件出现在层级与 Inspector | [重开后的网格](web-reopen-mesh.jpg) |
| 没有任何 Camera 时保存并预演 | 正常显示实际方盒，黑屏未复现 | [无相机预演](web-no-camera-preview.jpg) |
| Inspector 用 Ctrl+A、普通数字输入、Enter 确认 | 长度从 21 改为 1，几何同步更新；保存重开仍为长 1、宽 2、高 2 米 | [重开数值](web-reopen-mesh.jpg) |
| 右键相机组创建 Orbit、PlanarMove、Fly | 三个 Entity 各有 Transform、Camera 和对应控制器，图标不同，场景有 Camera frustum Gizmo | [主相机与层级](web-reopen-main-camera.jpg) |
| 编辑 Camera Transform、设置主相机、编辑 Orbit 焦点距离 | 相机位置 0,0,5；主引用有效；Orbit 焦点距离 5 米 | [重开主相机](web-reopen-main-camera.jpg)、[重开 Orbit](web-reopen-orbit-controller.jpg) |
| 滚动 Inspector | 控制器启用、类型替换、距离/速度/加速/上方向/观察灵敏度/平滑等实际字段可操作 | [Orbit](web-orbit-inspector.jpg)、[PlanarMove](web-planar-inspector.jpg)、[Fly](web-fly-inspector.jpg) |
| Orbit 实际拖动 | 平面正视图变为有侧面和顶面的透视图 | [拖动前](web-orbit-before.jpg)、[拖动后](web-orbit-after.jpg) |
| 暂停后再次拖动 | 场景画面不变化 | [暂停前](web-orbit-paused-before.jpg)、[暂停后](web-orbit-paused-after.jpg)、[像素比较](continue-visual-pixels.log) |
| PlanarMove 和 Fly 实际拖动 | 运行观察方向改变，物体在画面中移动 | [PlanarMove 前](web-planar-before.jpg)、[后](web-planar-after.jpg)、[Fly 前](web-fly-before.jpg)、[后](web-fly-after.jpg) |
| 停止运行 | 作者 Transform 仍为 0,0,5、旋转 0；场景仍为已保存 | [Orbit](web-orbit-author-after-stop.jpg)、[PlanarMove](web-planar-author-after-stop.jpg)、[Fly](web-fly-author-after-stop.jpg) |
| 刷新页面 → 打开同一工程 → 打开 Scene | 4 个作者 Entity 保留，未新增后备相机；主引用、1×2×2 网格、Orbit 距离和原始相机姿态保留 | [网格](web-reopen-mesh.jpg)、[主相机](web-reopen-main-camera.jpg)、[Orbit](web-reopen-orbit-controller.jpg) |
| 重开后再预演 | 从作者的正视姿态启动，没有恢复之前 Fly 运行时的转动 | [重开预演](web-reopen-preview.jpg) |

截图比较排除顶部 40 像素工具栏；比较的是真实浏览器 JPEG 的 RGB，不冒充 GPU 原始纹理或性能测量。Orbit 拖动后画面不同，暂停拖动前后 RGB 差为 0。

## 回归与未完成项

[相机创建菜单回归](continue-camera-menu-tests.log)按实际 Camera item 身份核对四个预设的归属和顺序，避免光源组恰巧也有四项导致假通过。
[参数化回归](continue-numeric-parametric-tests.log)6 项通过，新增完整 App Input → retained EUI → Project 的独立帧点击、选择、粘贴、确认、保存后再次编辑测试；[路由日志](continue-numeric-routing-tests.log)显示每次确认一笔历史、作者与控件值一致。

GUI 工具粘贴后曾观察到数值恢复到前值；同一流程的正式输入/异步剪贴板回归未重现。改用普通键盘输入后 GUI 修改与保存重开通过，未据此改生产实现或宣称修复了粘贴问题。

持续按住 WASD/QE 的移动尚未做 GUI 验收：公开浏览器按键接口只提供短按，本轮短按 W 没有观察到可辨识移动；raw CDP 输入命令被工具明确拒绝，没有使用页面事件注入或其它通道绕过。该部分既有意图、数学与 GPU 回归仍是独立自动证据。

Native 包已经按同一代码重新构建并签名验证通过：[构建日志](continue-native-package.log)。Native 电脑工具初始窗口可读，之后按路径、Bundle ID 绑定和窗口查询持续返回 `Computer Use server error -10005: timeoutReached`；重置会话后仍超时。旧阶段进程采样显示主线程在 AppKit 等待事件，尚无证据认定 Cell 崩溃或卡死。已请用户手动退出刚启动的空验收窗口；未完成新 Native 进程的交互或保存重开验证，也未改用其他 UI 控制通道绕过。

后续 Native 访问恢复，[Native 实际窗口记录](native-visual-acceptance.md)补齐新建、三种控制器运行、
持续 WASD/QE、数值粘贴确认、暂停恢复与正常退出重开。此处保留 Web 阶段当时的限制与结果；
Native 的通过不冒充 Web 工具 paste 或 Web 长按已经重新验收。
