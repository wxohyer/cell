# D2b 静态场景输入验证

基线 `1c1f205`。本批建立授权完整作者读取、f64 仿射数学、只读 Scene/Prefab 展开和固定版本
资源快照。实现细节与实际边界见[静态场景快照](../../../../editor/scene/docs/static-scene-snapshot.md)。

| 检查 | 结果与日志 |
| --- | --- |
| 原生作者读取 | [author-read](author-read.txt)：6 项 |
| 原生静态展开 | [projection](projection.txt)：13 项，包含 1000 实例共享 1 Primitive |
| 原生快照集成 | [snapshot](snapshot.txt)：6 项，真实导入、变换、保存及只读重开 |
| 数学内核 | [math](math.txt)：78 项，含 4 项新增 f64 仿射回归 |
| 既有作者读取 | [domain-read](domain-read.txt)：1 项，其余 84 项按过滤条件未执行 |
| 既有 Scene 调用方 | [scene-caller](scene-caller.txt)：4 单元 + 9 项目集成 |
| Chrome 作者读取 | [browser-author](browser-author.txt)：4 项，包含 Busy/取消/drop 归还 |
| Chrome 静态展开 | [browser-projection](browser-projection.txt)：13 项，与原生使用同一 fixture |
| 原生应用编译 | [callers](callers.txt)：cell_editor、cell_scene_workbench |
| Web 应用编译 | [wasm](wasm.txt)：scene_editor、cell_editor 及共享依赖 |
| 资源与基础门禁 | [environment](environment.txt)、[checks](checks.txt) |

合计 117 个原生与 17 个真实 Chrome 用例通过，不将同一数学用例的早期独立验证重复计数。
首轮快照测试缺少 trait import 的[编译错误](initial-snapshot-compile.txt)已保留；补测试 import 后
全部 6 项通过，没有修改生产逻辑来绕过断言。

原生命令使用 `CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER` 指定临时 runner：将 Cargo 已构建
二进制复制至临时目录，逐字节校验后执行，并清理自身临时文件；不改变测试/构建选项或系统配置。

```bash
cargo test --locked -p cell_project --test author_read
cargo test --locked -p cell_3d --test projection
cargo test --locked -p scene_editor --test resource_snapshot
cargo test --locked -p math --lib
cargo test --locked -p cell_project --lib document_reads_preserve_source_priority_permissions_and_blob_budgets
cargo test --locked -p scene_editor --lib --test project_session
cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_author_read
cargo test --locked -p cell_3d --target wasm32-unknown-unknown --test projection
cargo check --locked -p cell_editor -p cell_scene_workbench
cargo check --locked -p scene_editor -p cell_editor --target wasm32-unknown-unknown
```

浏览器通过 wasm-bindgen-test-runner 0.2.128 和匹配的 ChromeDriver 执行，测试服务只监听本机回环。
纯 CPU 展开确认 1000 个模型实例只共享一个 PrimitiveKey；这不是 GPU 上传或 draw-call 指标。
快照真实会话测试确认多次 Transform 修改均 `resource_bytes_read == 0` 且几何 Arc 指针相同。
复杂 pins/current、错误响应、权限拒绝/恢复采用转发真实会话的故障注入；没有把它写成实际修改权限策略。
公开 previous 块被同长度篡改时拒绝复用；多版 Material/Texture 仍精确命中浮动 current。

本批不改 Scene/Prefab v1 字节协议，不提供 Prefab 导入生成、稳定材质覆盖、GPU 绘制或 GUI 交互。
没有新三维视觉验收，Windows 未运行。快照的传输/驻留逻辑预算不等于总 CPU 工作集上限。
