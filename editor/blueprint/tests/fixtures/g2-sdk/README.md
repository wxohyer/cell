# G2 外部 SDK 回归样本

`affine.cellfn` 是 2026-11-01 G1 实际外部 Rust SDK 样本的原归档，供 Native 与浏览器
Reference 创建测试使用。库没有预置到节点、费用或存储目录；通过正式包导入取得完整
Project/Asset/Revision，再在空普通 Blueprint 上调用 `blueprint.library_call_create`。

- 归档：159792 bytes。
- SHA-256：`9475756ccfd1c1dc0fcb56a09dfabddd86f62747b89bc4002df31ae9bcf4c730`。
- 许可：[CC0-1.0](license.txt)。
- SDK 源码：[guest/src/lib.rs](guest/src/lib.rs)，[独立 manifest](guest/Cargo.toml) 和
  [原锁文件](guest/Cargo.lock)；只使用相对工作区依赖。
- 库：`org.qa.generic.affine.qa20261101`；命名空间
  `a71fd8d2-5b41-4cc1-93f8-1a635f68f0ae`；Task `affine_mix`。
- 输入：left、right、weight；参数：gain；输出：result。
  `(2, 10, 0.25, gain=1)` 输出 4，gain=2 输出 8。

原生成源与构建/封包/静态检查收据位于本机任务目录
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1c-20261101/generic-redesign/sdk-fixture/`。
归档在加入本目录时未重新生成；正式测试同时核对长度与摘要。源码格式化与本地路径不
作为二进制逐字节复现承诺，重建所得归档应作为新的精确实现，不能静默替换此已冻结样本。

可在仓库根目录按当前 Rust 1.100.1 和锁文件重建，所有构建输出留在任务生成物目录：

```sh
out=/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g2-20261101/fixture-rebuild
mkdir -p "$out"
export CARGO_TARGET_DIR="$out/target"
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS='-C panic=abort -C link-arg=--max-memory=33554432'
cargo build --locked --offline \
  --manifest-path editor/blueprint/tests/fixtures/g2-sdk/guest/Cargo.toml \
  --lib --target wasm32-unknown-unknown --release
cargo run --locked -p cell_blueprint_function_wasm --bin cell-function-pack -- \
  seal "$out/target/wasm32-unknown-unknown/release/cell_generic_sdk_qa_fixture.wasm" "$out/affine.sealed.wasm"
cargo run --locked -p cell_blueprint_function_wasm --bin cell-function-pack -- \
  pack "$out/affine.cellfn" \
  --license license.txt=editor/blueprint/tests/fixtures/g2-sdk/license.txt \
  --module "code/affine.wasm=$out/affine.sealed.wasm"
```

Native 正式入口是 `generic_sdk_reference::g2_formal_sdk_create_save_new_process`；
真实浏览器入口是 `reference_sdk_creation::browser_real_sdk_first_repeat_save_reconnect_and_continue`。
前者另起 OS 进程，后者是同浏览器环境重新建立 Provider，不混称浏览器冷启动。
