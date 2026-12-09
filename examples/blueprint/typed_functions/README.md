# Typed 函数与复合作者值示例

这个真实Rust guest从同一类型/函数表导出Native SDK、typed raw和零imports WASM ABI。
`Sample`是有u8/f32合同的Record，`Samples`是有限List，`State`是无payload Enum，
`Settings`是含scale、String、Vector、Color与State的复合parameter。

- `transform(samples, scale)`保留原数值/来源回归算法，结果gain超过2返回声明业务错误。
- `author_demo(samples, settings)`以同一`StaticAuthorValue`声明整个输入List与Settings默认，
  复用transform后平移position、替换accent、返回mode与caption。Color仅要求有限f32，
  默认包含1.5的HDR分量；不会隐式限幅到0–1。

`default_value = DEFAULT_SAMPLES/DEFAULT_SETTINGS`是显式静态常量路径；没有Rust Default
隐式回退。库表包含全部实际类型，Native与guest raw使用相同稳定key和Definition ID helper。
直接Rust/SDK/WASM的数值规则、完整tuple、声明错误与有限预算相同。新增Settings会改变
整个类型闭包和本库精确合同摘要，旧冻结包保留旧字节，不视作运行时热升级。

从仓库根目录构建（使用本机约定的专用CARGO_HOME/TARGET_DIR/TMPDIR）：

```bash
cargo run --locked --offline -p cell_function_typed_fixture --features vectors --bin cell-function-typed-vectors
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS='-C panic=abort -C link-arg=--max-memory=33554432' cargo build --locked --offline -p cell_function_typed_fixture --target wasm32-unknown-unknown --release --lib
```

vectors入口产生9个实际Rust对照向量与热调用配置。运行前通过正式`cell-function-pack seal`
写到新的输出路径，并将封口模块SHA填入plan的module_digest；打包器不覆盖已有文件。
再用`native_vector_probe`与[Web Worker探针](../../../blueprint_function_wasm/web/README.md)
执行同一模块字节。原始未封口WASM不能替代封口模块或完整plan。

示例和SDK/隔离后端运行不等于Editor的正式Command、Inspector、RunSession、保存或冷重开
已验收；这些分别记录于[阶段进度](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)。
