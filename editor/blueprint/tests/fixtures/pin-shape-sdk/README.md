# PinShape 真实外部 SDK 样本

`pin-shape-sdk.cellfn` 是 2026-11-02 由正式 SDK 构建、封口并通过 pack／inspect 的原始
归档，供真实文件导入与 PinShape 模式变化验收保留来源。加入仓库时只复制原字节，没有
重建或重新打包。库不预置到节点、存储、预算或历史白名单；项目通过正式 `.cellfn`
文件导入取得其准确来源。

- 原归档大小：252722 bytes。
- 物理 SHA-256：`80030fe346b194686f5597356d0c25aec1c167cd1b23994e226f35410e6c04a0`。
- 逻辑 package digest：`sha256:3e20b827ce80a3f250e103c1a2b56f49166c1b4c4ea815be2dbf74c9618f82aa`。
- 模块：`code/pin-shape-sdk.wasm`，805236 bytes；SHA-256 为
  `6684332a3747d94faedfe470bd37e3e9bef2355b7857fce4290e7ca1cf6455d8`。
- 许可：[CC0-1.0](license.txt)；具体来源和复制校验见 [provenance.json](provenance.json)。

库身份为 `org.qa.pinshape.dynamic`，namespace 为
`96751325-0827-49a9-b9e6-b0880b0a1e45`，版本 `1.0.0`。`bounded` 是 compute Task，
输入 `value:Number` 默认 2，输出 `result:Number`；以 `OwnedTaskContext::finite_fold`
完成一次有限工作并返回输入值。函数声明业务错误 `org.qa.pinshape.dynamic.range`；
当前函数体正常返回，不据此宣称运行过该业务错误分支。真实运行默认输入的输出为 2。

归档使用正式 `cell.host.task.v1` profile，ABI 1，并显式声明唯一 capability
`cell.host.progress`。同阶段 [Native support 声明](../../support/pin_shape_sdk.rs)
保留相同 namespace、函数体、输入输出、业务错误及 `observations=true`，用于直接
`NativeLibrary` 注册；其 capability 列表为空。portable guest 为满足正式 profile
增加必需的 progress capability 和 guest/profile 导出标记，因此两者的准确 callable
contract／实现来源不能互换。真实归档的执行授权仍走项目原有的能力核验入口。

[guest 源码](guest/src/lib.rs)、[独立 manifest](guest/Cargo.toml) 和
[原锁文件](guest/Cargo.lock) 随归档保留。源码、锁文件和许可与归档中相应文件逐字一致；
仅仓库中的 `Cargo.toml` 将原构建机器的 SDK 绝对路径改为工作区相对依赖
`../../../../../../blueprint_function`。普通 Cargo 不需要本机任务目录，也没有新增测试
include 或重复 harness。归档内部的 `docs/source/cargo.toml` 和构建前 provenance 保留原始
内容；本目录的 provenance 另记录随后成功的构建、封口、封包、inspect 和复制收据。

原构建及 QA 收据位于本机任务目录
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g3-pinshape-20261102/main-integration/`，
实际归档是该目录的 `package/pin-shape-sdk.cellfn`。本阶段自动 Native／SDK、真实浏览器
及 GUI 文件导入、模式变化、保存与新进程范围由
[700 节点实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-storage-700-progress.md)
统一列出，源码或 pack／inspect 本身不代替这些运行收据。

需要重新生成时，在仓库根目录使用锁定的 Rust 1.100.1 和现有依赖，将所有运行生成物写入
独立任务目录。下面命令产生新的模块与归档；它们是新的准确实现，必须另记摘要和验证结果，
不能静默替换本目录的冻结归档，也不承诺二进制逐字复现：

```sh
fixture=editor/blueprint/tests/fixtures/pin-shape-sdk
out=/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g3-pinshape-20261102/main-integration/fixture-rebuild
mkdir -p "$out/tmp"
export TMPDIR="$out/tmp"
export CARGO_TARGET_DIR="$out/target"
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS='-C panic=abort -C link-arg=--max-memory=33554432'
cargo +1.100.1 build --locked --offline -j1 \
  --manifest-path "$fixture/guest/Cargo.toml" --lib --target wasm32-unknown-unknown --release
cargo +1.100.1 run --locked --offline -j1 -p cell_blueprint_function_wasm \
  --no-default-features --bin cell-function-pack -- \
  seal "$out/target/wasm32-unknown-unknown/release/cell_pin_shape_sdk_qa_fixture.wasm" \
  "$out/pin-shape-sdk-rebuilt.wasm"
cargo +1.100.1 run --locked --offline -j1 -p cell_blueprint_function_wasm \
  --no-default-features --bin cell-function-pack -- \
  pack "$out/pin-shape-sdk-rebuilt.cellfn" \
  --license "license.txt=$fixture/license.txt" \
  --module "code/pin-shape-sdk.wasm=$out/pin-shape-sdk-rebuilt.wasm" \
  --file "docs/source/lib.rs=$fixture/guest/src/lib.rs" \
  --file "docs/source/cargo.toml=$fixture/guest/Cargo.toml" \
  --file "docs/source/cargo.lock=$fixture/guest/Cargo.lock"
cargo +1.100.1 run --locked --offline -j1 -p cell_blueprint_function_wasm \
  --no-default-features --bin cell-function-pack -- inspect "$out/pin-shape-sdk-rebuilt.cellfn"
```
