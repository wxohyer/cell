# Cell 标量 WASM 探针函数库

同一份 Rust 函数通过 `pure, call="task"` 标签和显式 `guest: true` 库表生成 guest ABI 与静态
编译记录。函数体执行真实算法；Native 向量程序调用原始 Rust 函数，给 Native/Web guest 提供
独立的预期结果。没有 Host 算法代理或运行时 describe 入口。

| entry_key | function_id | 输入 | 输出 |
| --- | --- | --- | --- |
| 0 | identity_i64 | value: integer | result: integer |
| 1 | lerp | a/b/t: number，t 默认 0.5 | result: number |
| 2 | concat | left/right: string | result: string |
| 3 | pair | value: integer | original/doubled: integer，溢出为声明错误 |
| 4 | fail | message: string | 声明的 org.cell.probe.rejected 错误 |
| 5 | invert_bool | value: boolean | result: boolean，返回逻辑取反 |
| 6 | unit | 无输入 | Rust `()`，成功响应为完整的空 outputs 对象 |

`not_exported` 虽有标签，也不会进入分派与静态库记录。整数、数值、文本、布尔与 tuple 返回包含
Rust 类型别名；metadata 的实际类型来自 sealed TYPE/TYPES，并与 Native 描述逐项比较。

直接 Rust 向量保留原来的 13 项成功/声明业务错误用例，追加 `bool-true`、`bool-false` 和
`unit-zero-outputs`，共 16 项；另有 1 项算法浮点溢出的受控协议失败。bool 用例分别传入 true
和 false 并验证反值，unit 用例验证零输入、零属性、零输出仍返回成功且 outputs 为 `{}`。
五种既有函数的 entry_key 保持 0–4，新增函数追加为 5–6；同一向量集用于实际 Native/Web 执行。

构建 guest 时选 `--lib --target wasm32-unknown-unknown`，使用仓库锁定工具链、panic=abort 和
32 MiB maximum memory。原始构建文件包含 `cell.blueprint.functions.raw.v1`，必须由正式 pack
工具转换成最终 canonical section 并通过 profile 验证后才能执行，不手改允许集迁就编译结果。
guest 必须以独立的 `-p cell_function_wasm_fixture` 构建选择运行；不要同一次选择启用 JS/系统 ID
生成能力的 Cell Web 应用，否则 Cargo feature 合并可能重新把宿主导入带进客体。最终 profile
检查仍是必要门禁，已有缓存或一次构建成功不能替代它。

```bash
cargo test --locked -p cell_function_wasm_fixture --lib
cargo run --locked -p cell_function_wasm_fixture --features vectors --bin cell-function-wasm-vectors
```

向量程序只向 stdout 输出 JSON；由任务配方保存到
`/Volumes/App/codex/cell/blueprint-function-library/m2/probe-vectors.json`。
WASM、包和 Native/Web 结果同样由配方保存到 M2 目录，源码目录不存放构建生成物。
这里的直接 Rust 测试不代替 Wasmtime、浏览器 Worker、异常模块或实际性能验收。
