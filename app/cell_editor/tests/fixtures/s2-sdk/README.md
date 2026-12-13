# S2 外部 SDK 输入回执样本

本目录保留实际 Rust SDK 构建的单函数 `concat.cellfn`，供 Native 正式导入、节点创建和
普通 String 输入的完整 Reference 回执验收。它没有预置到存储、预算或节点目录中；
测试通过 Controller、Project Command 和真实领域注册取得来源与身份。

- 库：`org.qa.s2.concat.qa20261102`，版本 `1.0.0`；独立命名空间
  `6b8320b5-bbfe-4736-bf63-e191db423dc5`。
- Task：`concat`；String 输入 `left`、`right` 各限 4096 字节，String 输出限 8192 字节。
- 原归档：158918 字节；SHA-256
  `a7bf1bfb6c659d4c2df82f7ce62e27fbff91388133ff82cafc88378936b04c5e`。
- 实际 SDK 源码、锁文件和 CC0-1.0 许可随包保留。完整来源摘要见
  [manifest.json](manifest.json)，源码见 [guest/src/lib.rs](guest/src/lib.rs)。

归档是独立 QA 实际完成 WASM Release 构建、seal、pack、inspect 后的原字节，没有重新
制作或编辑 ZIP。SDK 源码仅将 Cargo 依赖路径改为仓库相对路径；重建可产生新的精确
实现，不承诺跨构建目录逐字节相同，也不能静默替换已冻结归档。

## 重建

从仓库根目录执行，沿 [G2 样本](../../../../../editor/blueprint/tests/fixtures/g2-sdk/README.md)
相同配方，使用当前工具链及锁文件。输出名必须尚不存在；重建结果保留为新候选。

```sh
out=/Volumes/App/codex/cell-s2-sdk-rebuild
mkdir -p "$out"
export CARGO_TARGET_DIR="$out/target"
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS='-C panic=abort -C link-arg=--max-memory=33554432'
env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS cargo +1.100.1 build --locked --offline -j1 \
  --manifest-path app/cell_editor/tests/fixtures/s2-sdk/guest/Cargo.toml \
  --lib --target wasm32-unknown-unknown --release
cargo +1.100.1 run --locked --offline -p cell_blueprint_function_wasm --bin cell-function-pack -- \
  seal "$out/target/wasm32-unknown-unknown/release/cell_s2_concat_sdk_qa.wasm" "$out/concat.sealed.wasm"
cargo +1.100.1 run --locked --offline -p cell_blueprint_function_wasm --bin cell-function-pack -- \
  pack "$out/concat.cellfn" \
  --license license.txt=app/cell_editor/tests/fixtures/s2-sdk/license.txt \
  --module "code/concat.wasm=$out/concat.sealed.wasm"
cargo +1.100.1 run --locked --offline -p cell_blueprint_function_wasm --bin cell-function-pack -- \
  inspect "$out/concat.cellfn"
```

## 两个不同的验收入口

先按[验证矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/validation-matrix.md)确认 Native/EUI 资源。
所有本机输出与专用构建缓存使用 `/Volumes/App/codex` 下的实际任务目录。

String 用例自行正式创建隔离项目，导入本目录归档、保存精确来源，再正式创建 concat。
它没有外部运行归档或 seed 依赖，可直接运行：

```sh
cargo +1.100.1 test --locked -j1 -p cell_editor --features memory-first-authoring --lib \
  sdk_string_input_reference_nonhot_ack_preserves_the_next_real_field_draft \
  -- --nocapture --test-threads=1
```

该用例范围是 **String 输入**，不是 callable 参数。2048 字节合法转义字符串 N/M 必须
自然产生 Reference，经过原 CID/source 分页、完整交付及 ACK；保留 M Draft，忙确认零
命令，原 ACK 后确认一次，再核 Core 值、cursor、历史、控件身份和错误终态。
2026-11-02 r11 实测 N 回执 19002 字节、M 前 NodeData 5378 字节，两次接受使 cursor
4→6，最终错误为空。编译、GUI、慢盘和持久恢复仍是独立验收门。

gain 用例保留原 Saved35 长历史 SDK 项目的专用回归，显式 `#[ignore]`，普通测试不会
访问外置 seed。必须提供已正常关闭的原冻结样本（1094 个文件、原 Blueprint 资产和
gain override）；缺失或不匹配会明确失败，不能静默跳过。测试只写隔离副本，始终核对
seed 账本；可额外提供原项目，要求其与 seed 相同并核对运行前后账本。
本轮实际路径与入口如下：

```sh
export CELL_S2_SDK_SEED=/Volumes/App/codex/cell-blueprint-storage-700-20261030/s2-20261101/sdk-parameter-reference/seed/sdk.cell
export CELL_S2_SDK_ORIGINAL=/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g3-20261102/gui/native-menu-repro/qa-private/sdk.cell
cargo +1.100.1 test --locked -j1 -p cell_editor --features memory-first-authoring --lib \
  sdk_gain_inline_nonhot_ack_preserves_the_next_real_field_draft \
  -- --ignored --nocapture --test-threads=1
```

`CELL_S2_SDK_ORIGINAL` 是可选的额外源审计，未提供时日志明确为 `None`；seed 校验不可省。
gain 是实际 Number 参数，回执自然为 Inline。原 root-read 一次 Busy 只稳定只读投影窗口，
不持有 writer，也不改变接受语义或模拟慢磁盘。本轮 r11 回执 3882 字节、两次接受使
cursor 36→38、Core gain=4、错误为空，资格失配负例通过。

## 保留的失败边界

此前七函数 scalar 包在正式导入时触发原预算拒绝；本单函数样本不关闭那个包的导入
成本问题，也没有提高或更改预算。

r9 的 4000 字节转义 String N 完成了真实 Reference 和精确 ACK，后继 M 被 Core 的
topology fallback 以“该字段尚未接入普通蓝图节点参数持久编辑”拒绝。该大载荷边界及
错误诊断仍未关闭。当前收据未暴露原 delta 和 reverse Diff 长度，究竟触发哪一道大小门
尚未实测；2048 字节用例通过不能覆盖或抹去这一失败。
