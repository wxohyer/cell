# 场景灯光、相机交互与渲染证据（2026-10-03）

基线为 `main@14892d8f`，本目录记录后续实现的实测结果。离屏截图来自真实 Cell Editor Workbench、临时 ProjectSession 和 Apple M4 Metal GPU；原生窗口验收另记于下文。

[环境/LFS 检查](environment.json) 无失败；工具链和 Cargo.lock 未升级。

[桌面程序构建](cell-scene-lights-desktop-build-2026-10-03.log)：`cargo build --locked -p cell_editor --bin cell_editor_desktop` 通过。

[隔离 macOS QA 包打包日志](cell-scene-lights-native-package-2026-10-03.log)：应用为 `/private/tmp/cell-scene-lights-camera-qa/Cell Editor.app`，Bundle ID `dev.cell.scene-lights-camera-qa`；测试工程为 `/private/tmp/scene-lights-native-qa-2026-10-03.cell`。原生窗口经 CUA 观察和操作：视口右键打开两级菜单并显示四种灯光；点击 Point 在光标处创建 Entity，Inspector 强度从 100 改为 150 cd，保存、关标签、重开后仍为 150；再右键创建 Camera，设为显式主相机，保存重开后仍显示“当前主相机”；Transform 的 Y 旋转输入 45° 后视锥方向同步改变；可启动并终止主相机场景预演；层级空白处右键也显示创建入口。预演场景没有 Mesh，黑色运行画面不能单独证明相机像素构图。Shift+右拖由真实输入收集器应用测试覆盖；CUA 没有保持 Shift 的拖动接口，未在窗口人工复测。

- [领域与导入测试](cell-scene-lights-domain-2026-10-03.log)：`cargo test --locked --no-fail-fast -p cell_3d -p cell_3d_tools -p scene_editor`，各目标零失败。包含 Model v4 Spot 导入、Scene/Prefab 命令、保存与身份回归。
- [EUI 与前端测试](cell-scene-lights-frontend-2026-10-03.log)：`cargo test --locked --no-fail-fast -p scene_view -p scene_editor_frontend -p editor_ui_shared -p eui_components -p eui --lib`，五包各目标零失败；覆盖菜单、视口输入、辅助图形和参数投影。
- [Renderer 单元测试](cell-scene-lights-render-lib-2026-10-03.log)：`cargo test --locked -p render --lib`，128 通过、15 项既有忽略。
- [Metal GPU 像素测试](cell-scene-lights-gpu-2026-10-03.log)：`cargo test --locked -p render --test static_scene_gpu -- --nocapture`，41/41 通过。包含 Spot/Area 正反朝向、临时灯光预览和其余静态场景回归。
- [wasm32 检查](cell-scene-lights-wasm-2026-10-03.log)：终态 `cargo check --locked -p cell_editor -p scene_view -p scene_editor_frontend -p render --target wasm32-unknown-unknown` 通过。
- [Web 构建服务日志](cell-scene-lights-web-server-2026-10-03.log)：匹配 Cargo.lock 的 [wasm-bindgen 0.2.128](cell-scene-lights-wasm-bindgen-install-2026-10-03.log) 安装于临时目录，`trunk serve --offline` 构建并提供本地页面。Chrome 打开 `http://127.0.0.1:18094/` 后在 “INITIALIZING GRAPHICS · SELECTING BROWSER GPU BACKEND…” 报 `RuntimeError: memory access out of bounds`，浏览器错误栈以 `core::cell::RefCell<T>::try_borrow_mut`、`__externref_table_alloc` 为前两帧。尚未进入项目界面，因此本轮 Web 实际交互未通过；wasm 编译通过不代表浏览器验收通过。
- [新增应用定向测试](cell-scene-lights-app-targeted-2026-10-03.log)、[旧回归修正复核](cell-scene-lights-fixed-regressions-2026-10-03.log)、[真实输入与保存重开测试](cell-scene-lights-app-interaction-2026-10-03.log)：三组各 5/5 通过；覆盖右键点击创建相机、Shift+右拖平移、参数拖动取消、精确身份与保存重开。
- [应用大范围测试原始日志](cell-scene-lights-ui-tests-2026-10-03.log)：测试执行当时 665 通过、7 失败、24 忽略。5 项为新增 schema 断言/零尺寸菜单工具区，修正后的定向复核见上；另外 2 项原有 macOS 菜单断言在本次基线已矛盾：注册表有 `file.new-prefab`，标题 XML 无该项，文件菜单实际 15 项而旧断言为 14。本轮未修改无关菜单。
- [离屏视觉与 GPU 验证日志](cell-scene-lights-visual-2026-10-03.log)：7 个工作区截图全部通过 GPU validation。可查看 [右键一级菜单](cell-scene-light-create-menu.png)、[四灯子菜单](cell-scene-light-submenu.png)、[Point Inspector](cell-scene-point-light-inspector.png)、[Sun Inspector](cell-scene-sun-inspector.png)、[Spot Inspector](cell-scene-spot-inspector.png)、[Area Inspector](cell-scene-area-inspector.png)、[Camera Inspector](cell-scene-camera-inspector.png)。

Chrome/WebGPU 页面已尝试启动但在浏览器图形初始化失败，场景右键操作无法继续验收。辅助线目前是有界屏幕叠加，尚无按场景深度遮挡的世界线通道；专用参数 Gizmo 手柄、相机“对齐到当前视图”和最大 Area 采样的目标帧率测量仍属于后续验收。Area 目前固定 4×4 样本，尚未接显示质量档；Spot/Area 无阴影是首版明确范围。
