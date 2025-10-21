# eui_test

`eui_test` 提供了一组用于验证 [EUI](../../eui) 控件的独立示例程序。

## 可执行程序

仓库目前提供三个独立的二进制入口：

- `cargo run -p eui_test`：运行传统的控件演示，涵盖基础部件。
- `cargo run -p eui_test --bin dock_tab`：启动 Dock Panel + TabView 组合界面，展示分割布局、标签页增删与状态提示等交互。
- `cargo run -p eui_test --bin retainer_capture`：加载 RetainerPanel 缓存测试界面，可导出当前缓存内容为 PNG 文件用于回归验证。

> 提示：在无图形环境的机器上运行这些示例会因为缺少 `DISPLAY`/`WAYLAND_DISPLAY` 环境变量而失败。
