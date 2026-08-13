# eui_test

`eui_test` 提供了一组用于验证 [EUI](../../eui/README.md) 控件的独立示例程序。

## 可执行程序

仓库目前提供两个独立的二进制入口：

- `cargo run -p eui_test --bin eui_test`：运行完整控件演示，涵盖基础部件、布局、文本与滚动。窗口尺寸使用逻辑像素，因此在 Retina/高 DPI 屏幕上与普通屏幕保持一致。
- `cargo run -p eui_test --bin antd_widgets`：运行包含 Switch 的 Ant Design 风格控件演示；窗口 DPI 会同步到 EUI，用于检查字体和圆角边缘的物理像素表现。
- `cargo run -p eui_test --bin dock_tab`：启动 Dock Panel + TabView 组合界面，展示分割布局、标签页增删与状态提示等交互。

> 提示：在无图形环境的机器上运行这些示例会因为缺少 `DISPLAY`/`WAYLAND_DISPLAY` 环境变量而失败。

主示例支持滚轮/触控板按逻辑像素滚动；拖动滚动条时即使指针离开滑块，仍会保持捕获直到抬起。可重点检查中英文混排、按钮状态、滑杆拖动、文本框点击定位以及纵向长内容滚动。
