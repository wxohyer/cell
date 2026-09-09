# EUI 布局实施验收记录

日期：2026-09-09。基线：`b92ba915`。分支：`codex/eui-layout-foundation`。
范围与剩余边界见[实施方案](eui-layout-implementation-plan.md)。

## 自动验证

| 检查 | 结果 |
| --- | --- |
| 受影响七包全部 targets | 1053 passed，2 ignored；26 个基准冒烟用例通过 |
| workspace 全部 targets 编译 | 通过 |
| Cell Editor / Showcase 及依赖 wasm32 | 通过 |
| workspace Rust 格式、文档、差异空白 | 通过 |

```bash
cargo test --locked -p cell_graphics -p eui -p eui_components -p eui_winit -p ui_editor -p cell_editor -p ui_showcase --all-targets --no-fail-fast
cargo check --locked --workspace --all-targets
cargo check --locked -p cell_editor -p ui_showcase --target wasm32-unknown-unknown
cargo fmt --all -- --check
python3 scripts/check_docs.py
git diff --check
```

两个忽略项是既有的 release-only 字体缓存策略实验和千图标手工性能基线。
完整环境脚本仍因其他历史证据/图片 LFS 指针退出 1；运行所需字体和图标已实体化。
本机原始日志在 `target/layout-validation/2026-09-09`，不作为源文件提交。

## 实际运行

- Desktop Showcase：实际按钮尺寸、右上锚点与半宽工具绘制；工具层空白点击进入场景，
  工具自身独立获得焦点。旧的自动宽度示例已改为显式父 Slot。
- Desktop Editor：独立测试工程中的浮动工具拖动成功，场景图像保持不变。用户继续操作的
  现有窗口和草稿保留，没有关闭或覆盖。
- Web Showcase：WebGPU 首帧、布局页、实际点击穿透已观察。独立 Slot 页使用真正隐藏的页签栏，
  避免隐藏标签仍以固有宽度撑开宿主；两种尺寸的几何回归同时检查真正可见宿主边界。
- Web Editor：创建 `New UI.eui`，添加默认按钮，通过真实键盘输入把文字改为 `confirm`，
  宽度设为 `35%`。保存后去掉创建参数并重载应用，从项目列表重开同一工程和 UI 文件，
  文字及 `35%` 保留且状态为已保存。预览从 800×600 切到 1024×768 后，按钮随比例变宽，
  文档没有因此变脏。

批量操作、迁移双镜像、失败原子性、只读、旧请求拒绝和 Clipboard/IME 协议由回归覆盖。
真实系统 IME 候选窗和辅助技术操作未在本次人工验收中完成，不以编译或单测代替。

## 性能记录

本机 Debug 构建、Criterion 20 samples。稳定 Showcase 帧约 12.26µs，完全静置帧约 0.55µs。
冷态 Drawer 十二帧约 1.05s，包含首次布局/字体等工作；该用例改用按引用批处理，
不把宿主销毁计入帧段。此处记录 Debug 成本，不声明 Release 帧率或大型作者文档性能达标。

## 基线兼容

Breadcrumb 的原异键释放测试在 `b92ba915` 独立复现失败；同基线捕获合同测试明确要求
另一按键 Down 先 Cancel 旧捕获。现将“仅异键 Up”和“异键 Down 交接”拆开验证，
未改变捕获规则。声明式 10,000 节点基准现在把根也计入总数，符合明确的文档预算。
