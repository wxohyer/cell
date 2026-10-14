# Numeric Rust guest

M3A 数值边界 fixture，独立于 M2 已验收的七函数 guest。源函数使用真实 Rust 的 i8/i16/i32、
u8/u16/u32 与 f32，并经函数标签、sealed trait 和显式 guest 库表生成静态描述及实际 WASM ABI。
别名 Signed8、Unsigned32、Binary32 与 NodeResult tuple 的类型取自 trait，宏不按别名拼写猜测。

| entry | 函数 | 契约与验证目的 |
| --- | --- | --- |
| 0 | integers | 六种窄整数的 checked 输入与真实 tuple 输出；固有 min/max 进入合同 |
| 1 | round32 | Number32 接收 Number(f64)，binary32 舍入后仍以 Number 传输 |
| 2 | sum32 | 实际 f32 算术；有限输入导致真实算法溢出时受控失败 |
| 3 | default32 | 默认值及输入先舍入再验证范围；1.00000001 → 1.0 |
| 4 | bounded_u8 | 输入显式范围与 u8 固有范围取交集；输出超声明范围拒绝 |

`--features vectors` 的直接 Rust 程序产生 15 项成功向量和 16 项拒绝/客体输出失败向量。
成功预期来自直接调用上述 Rust 函数；Web/Native 必须执行同一份已 seal 的 WASM，不能用 JS/Host
重新实现算法。i64 Wire 字符串保持不变，Number32 的 Wire 值仍为 `kind=number`，只有合同类型
声明为 `number32`。覆盖六种整数两端及外侧、负零、十进制舍入、ties-to-even、subnormal、
负值下溢、f32 极值、整数精度边界、默认值和舍入后约束，以及实际 f32 输出溢出。

构建遵循锁定工具链与 `--locked --offline`，所有产物放
`/Volumes/App/codex/cell/blueprint-function-library/m3/numeric`。guest 独立按包构建，使用
`CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS='-C panic=abort -C link-arg=--max-memory=33554432'`；
构建原件必须通过正式 `cell-function-pack seal`，不放宽 Core WASM/profile 门禁。

```bash
cargo test --locked --offline -p cell_function_numeric_fixture --features vectors
cargo run --locked --offline -p cell_function_numeric_fixture --features vectors --bin cell-function-numeric-vectors
cargo build --locked --offline --release -p cell_function_numeric_fixture --lib --target wasm32-unknown-unknown
```

将 direct vectors 加入精确 module digest 后，正式 `native_vector_probe` 与现有浏览器 runner/
Worker 共用同一计划。`cell_blueprint_function_wasm` 的 ignored `numeric_web` 测试是显式本地
QA 入口：构建时提供 `CELL_NUMERIC_WEB_PROBE_URL` 与 `CELL_NUMERIC_MODULE_DIGEST`，本地页面
运行当前 Rust validator 和生产 Worker，并通过受 origin/source 检查的消息回传结果；实际
Chrome 由 wasm-bindgen-test-runner 管理，不操作编辑器界面。测试默认标记 ignored，不能把未
配置探针的普通测试运行当成 Web 向量通过。显式运行使用 `-- --include-ignored`；
探针服务还须发送 COEP `require-corp` 和 CORP `cross-origin`，以便测试宿主加载跨端口 iframe。

执行结果与实际模块摘要见本次 `m3/numeric` 证据；本 README 的入口说明不替代实际运行报告。
