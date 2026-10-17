# M6E2 Native 实例资格组件记录

Main 基线 `bbf37707f47a3b29b3731fce5220b4c46187130d`，仅接入 E2 六路径及本版文档。
实际 Wasmtime `sync_reuse` 14 项、Engine feature 闭集 1 项通过，共 **15/0/0**；共享
wasm32 lib 静态检查 exit0。首门 `-vv` 编译出处为 Main09ff；每门 source/index 相等，
测试后仅整理文档，受测 Rust、manifest 与 lock 字节保持。

- [实际命令、环境、计数与原日志 SHA](gates.json)
- [受测源码与基线](source.json)
- 原日志：[Native14](01-native14.log.gz)、[Engine1](02-engine1.log.gz)、[共享 wasm 静态检查](03-wasm-common.log.gz)，gzip 无损归档。

本版默认 Fresh，只有正式 D2 无状态数值证书可显式使用 Native 单槽复用；测试含真实
Wasmtime 运行、取消/预算/撤权、完整身份与异常退池。fixture 的授权不替代正式 App 权威。
本阶段没有 Editor 行为变化，既有 C3/C4 GUI 保留原验收身份；共享 wasm 检查没有执行
Chrome，新 Web 同步属于 D3/E3。没有本版成本收益或 Main App 池启用结论。
