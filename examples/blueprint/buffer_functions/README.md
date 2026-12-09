# Buffer Rust guest

M3C 的真实受控字节流 fixture。同一带标签 Rust 函数、resolved sealed trait 和静态描述同时供
直接 SDK 对照、Native WASM 与 Web Worker 执行。压缩/解压业务使用工作区锁定的
`flate2=1.1.10`、`rust_backend`；Host shim 只传输有限控制消息和字节片段，不实现 gzip 算法。

| entry | 函数 | 实际行为 |
| --- | --- | --- |
| 0 | gzip | 流式编码确定性 gzip，mtime=0，检查 level 和输出容量 |
| 1 | gunzip | 流式解码单个 gzip，检查 header、CRC、截断、尾随数据和解压上限 |
| 2 | byte_info | 复制只读输入到自有输出，返回 Bytes/u32/f32 混合 tuple |
| 3 | from_utf8 | 将有限作者文本转换为本调用的自有 Bytes；GUI 可编辑 String 输入 |
| 4 | to_utf8 | 将有限 Bytes 转回文本，拒绝非法 UTF-8 |

`Binary=Bytes`、`SmallUnsigned=u32`、`Binary32=f32` 都由 Rust trait 解析。Bytes 没有作者默认值、
持久 ScalarValue、Runtime 句柄或自由 token 构造器。文本来源默认是合法 String；转换结果由运行
调用创建，不能保存在作品正文中冒充 Bytes 默认。两个 UTF-8 Task 的 String/Bytes 上限为8KiB，
避免最坏 JSON 转义超过64KiB控制预算。

`buffer=true` 明确要求首个 `&mut BufferContext`；库表选择 `profile:"cell.buffer.v1"`。
SDK const table 生成独立 `cell.blueprint.functions.raw.buffer.v1` 记录，seal后执行器核对
精确 profile/import/export/合同和模块摘要。scalar profile、旧 Wire 与原始 guest 的拒绝边界保持。

直接对照程序生成25项实际向量及原始 input/output 文件：空、二进制、重复数据、固定随机数据、
1MiB输入、gzip header/CRC/截断/尾随失败、解压输出上限、零容量、混合f32 tuple、Unicode/空文本、
非法UTF-8与提交前类型拒绝。所有预期字节和摘要均来自实际带标签 Rust 算法。

```bash
cargo test --locked --offline -p blueprint_buffer_functions
cargo run --locked --offline -p blueprint_buffer_functions --features vectors --bin cell-function-buffer-vectors -- /Volumes/App/codex/cell/blueprint-function-library/m3/buffer/sdk
```

生成物遵循本机目录约定。guest使用实际目标配置构建并由正式seal门验收，例如：

```bash
RUSTFLAGS='-C debuginfo=0 -C opt-level=3 -C panic=abort -C link-arg=--max-memory=33554432' cargo build --locked --offline --target wasm32-unknown-unknown -p blueprint_buffer_functions --lib
```

将seal后的原始SHA-256补入 `probe-vectors.json.module_digest`，Native/Web共用同一份计划与文件。
入口说明不替代实际模块、执行、取消/预算与GUI冷重开报告。当前阶段验收见
[函数库进展](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-function-library-progress.md)。

SDK本地输出超限会受控返回buffer ABI2；该终态表示系统拒绝，不能据此伪归Host实际预算故障。
共享向量的 `expected_protocol_failure` 要求拒绝且没有成功输出；已声明codec错误用ABI1并保留
业务code/message/field。实际Host容量、调用、fuel/deadline失败由宿主自身观察分类。
