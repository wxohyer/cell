# 空 SaveAll 版本一致性回归

日期：2026-09-28。源码基线：`e564b5df`，本次仅增加两个回归测试，未修改生产版本或保存逻辑。

## 问题与审计边界

早先 Web 人工验收曾观察到保存后 UI 显示 Revision 18、重载后显示 Revision 17，内容保留。
随后 GUI 在同一验收项目复核 clean SaveAll，返回“无变化”，重开前后均为 Revision 17。
这次观察未复现；不能据此推断第一次观察的根因，也不将新增内核回归当作 GUI 字段失焦时序的证明。
GUI 原始与复核证据见[Web 验收记录](../editor-authoring-stage8-web-20260928/README.md)。

代码审计发现：

- `project/src/history.rs::apply_prepared` 在空 SaveAll 时提前返回 `validated`；不发布新 Head。
- `validated` 返回当前 `self.revision` 及同版本空 Diff，未把准备阶段候选版本返回为发布版本。
- Web 直接和 prepared 执行均保留 Kernel 回执；只有 Applied 才广播版本。
- Web Explorer 的 generation 取自实际 ResourceSession revision。

## 新增测试

- `project/src/save_all_tests.rs::repeated_clean_save_all_receipts_match_live_kernel_head_and_reopened_revision`
- `project/tests/web_save_all_noop.rs::clean_save_all_receipts_equal_web_kernel_head_and_cold_reopen`

测试先确认作者修改并保存，再交替四次直接执行与 prepare/apply 空 SaveAll。
逐次检查 Validated 回执版本、Diff 两端版本、Kernel 版本、历史和实际 `.cell/HEAD.json` 字节均不变。
Web 还检查 Explorer generation；释放 Session/Registry 后重新打开同一项目，核对版本、Head、clean 状态与作者正文。
Web fixture 使用独立项目和简单 Binary Adapter，将正文 `20` 改为 `22`；它不模拟 GUI 字段控件。

## 执行与结果

Native 回归通过：1 passed，0 failed。

```sh
cargo test --locked --offline -p cell_project --lib repeated_clean_save_all
cargo check --locked --offline -p cell_project --test web_save_all_noop --target wasm32-unknown-unknown
cargo test --locked --offline -p cell_project --test web_save_all_noop --target wasm32-unknown-unknown --no-run --message-format=json
```

Web check 与测试 WASM 构建通过。Chrome 在独立 origin 实际执行通过：官方输出
`1 passed; 0 failed; 0 ignored; 0 filtered out; finished in 0.27s`，harness 最终为 `RESULT: PASS`。
见[浏览器原文](../editor-authoring-stage8-web-20260928/no-op-harness-final-output.txt)和
[通过截图](../editor-authoring-stage8-web-20260928/24-no-op-web-pass.png)。

环境未安装 `wasm-bindgen-test-runner`。使用已锁定的 Trunk 缓存 CLI `wasm-bindgen 0.2.128`
生成 `--target web` 胶水，再用锁定 `wasm-bindgen-test 0.3.78` 的官方
`WasmBindgenTestContext(false).run(test_exports)` 执行唯一测试。
官方 Browser formatter 将测试结果写入 `#output`，harness 将 Promise 的布尔结果写入 `#result`。
这不是仅检查编译，也未自行重写 Rust 测试逻辑。

第一次页面执行缺少 runtime 的 JS extern `__wbg_test_invoke`，出现 ReferenceError；
尚未执行项目断言。补齐调用回调和日志桥后，重载同一页面执行通过，Rust 源码和 WASM 不变。
保留[首次 setup 错误原文](../editor-authoring-stage8-web-20260928/no-op-harness-first-output.txt)和
[首次截图](../editor-authoring-stage8-web-20260928/23-no-op-harness-glue-error.png)。

测试页面位于 `/private/tmp/cell-web-noop-harness`，独立 origin 为 `http://127.0.0.1:18889/`；
不使用 GUI QA 的 `18882` origin，未读取或修改用户项目。
子代理启动 HTTP listener 受到 sandbox 限制，原始错误为 `PermissionError: [Errno 1] Operation not permitted`；
主代理随后成功启动相同只读静态文件服务，未改变测试源码或依赖。

生成的 WASM SHA-256：`3682892bd8f4eade25ee4dd0cd17ccaa0b51ca67004c6e1027114620aac14fce`。
测试源 SHA-256：`f54db8985b9040889e1ab5e159dda7f46caf639c1a4e9ef3c47aac37ad83417b`。

本次回归不覆盖跨标签并发、未知写结果恢复或完整 GUI Ctrl+S／菜单／字段失焦事件排序。
既有相关测试和实际应用验收仍分别报告，不把本测试范围外风险计为通过。
