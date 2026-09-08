# D2f：原生 Scene Workbench 接入

基线 `7c2bdc7`，分支 `codex/three-d-foundation`，日期 2026-09-08。
本增量接入原生导入、预览、Prefab 放置与平移编辑。最新应用的完整 GUI 验收待解锁后继续，
不将本增量等同于 D2 整体完成。

## 自动化与构建

| 验证 | 结果与范围 |
| --- | --- |
| [共享集成](native-integration.txt) | components 179、eui_project 4、eui_winit 15 通过；同日志 Workbench 10 项由后续最终日志替代 |
| [指针路由](pointer-routing.txt) | Scene 40 项，含按键归属、交错释放及 Escape 取消 |
| [观察相机](orbit.txt) | 3 项，含大原点、横纵视口适应、平移后旋转裁剪范围 |
| [输入集成](input-integration.txt) | clipboard 12、ordered input 5、state inheritance 3 通过；同日志 InputNumber 8 项由后续最终日志替代 |
| [数值控件既有回归](input-number-lib.txt) | 5 项通过 |
| [最终数值选区](input-selection.txt) | 10 项通过，含空选区退格、剪贴板、Undo 草稿和有序回调续拖 |
| [最终工作台](workbench.txt) | 12 项通过，含重复导入/保存重开、失效目标、属性事务与最小窗口布局 |
| [正式 CellEditor 调用方](cell-editor.txt) | 41 项通过，含项目浏览器、键盘归属、保存流程与真实 EUI 首帧布局 |
| [工程准备器](fixture.txt) | 两个保存的 Prefab 实例、4 draw、2 个共享 primitive；只读重开一致 |
| [原生构建](native-build.txt) | 最终 cell_scene_workbench 通过 |
| [共享/Web 编译](wasm.txt) | 最终 cell_scene_workbench、cell_editor 通过，无本批新增警告 |

```bash
python3 scripts/check_environment.py
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p cell_scene_workbench -p eui_components -p eui_project -p eui_winit --lib
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p eui --lib widgets::scene::tests
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p render --lib three_d::orbit
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p eui --test input_number_selection --test clipboard_transactions --test ordered_input --test state_inheritance
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p eui --lib widgets::input_number::
cargo build --locked -p cell_scene_workbench
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER=/private/tmp/cell-native-test-runner.sh cargo test --locked -p cell_editor --lib
cargo check --locked -p cell_scene_workbench -p cell_editor --target wasm32-unknown-unknown
```

临时 runner 复制本次编译的二进制到本机可执行临时目录，逐字节比较后执行；GPU 用例使用
正常本机 Metal 权限。构建维持 Rust 1.90.0 和锁定的第三方版本。

## 实际窗口

[运行记录](runtime.json)区分已观察画面与尚未完成的交互。原生窗口实际显示双色立方体，
选择后可读取作者坐标，Explorer 拖入增加第三个实例，拖动 Y 输入后第三个立方体上移。
实际输入发现 Cmd+A 与 Undo 草稿覆盖问题，随后在共享 InputNumber 修复并增加回归。

Mac 在后续保存验收时锁屏，工具无法解锁，已请求用户手动解锁。最新控件修复、最小窗口
工具栏、原生导入对话框以及交互后的保存重开尚未再次操作；不能据准备器重开或离屏像素
声称这些 GUI 验收已通过。此前一次退出应用的快捷键被自动审核拒绝，之后只关闭了已核实
未打开项目的空窗口；含交互修改的验收窗口保留。

## 行为边界

- 一个明确 Scene 和实体身份；多 Scene 不选第一项，删除已选 Scene 不切换目标。
- 同一 ProjectSession 完成导入、实例化、完整 TRS 事务及 Undo/Redo；失败保留此前成功快照，
  并禁止通过旧快照属性继续写入。重复同名导入使用不同 namespace 和候选目录前缀。
- 单个 Prefab 放置于世界原点；精确鼠标落点、材质覆盖与拾取/Gizmo 尚未接入。
- 基础颜色预览和相机复用正式渲染入口，UI 通过外部图像合成；未实现完整 PBR/光照。
- Web 应用仍未接入 Scene 写会话，本次 wasm 编译不能作为 Web 三维首帧验收。
  正式 CellEditor 仅适配新增共享 Action 枚举，三维视口整合属于后续工作。
- GLB 选择读取上限 64 MiB，同步有界转换期间界面等待；外部 URI 拒绝。
  Windows、峰值内存、GPU 时间和实际帧率未测。

[环境检查](environment.json)核对锁定工具链、工作区 metadata 与 Git LFS 实体。
最终候选通过 fmt、check_docs、[依赖政策及生成图检查](dependency-policy.txt)和 diff 检查。
