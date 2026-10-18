# E4 最终独立 CPU、Naga 与共享编译审计

本报告由独立验证代理编写，验证对象为生产负责人完成 `ShadowQPoint` canonical alias 修复后宣布冻结的源码。验证时工作区分支为 `codex/pathtrace-audit-fixes`，HEAD 为 `536a59ebbb8e9d4c6dea67ea94df8518717c81b4`，本次生产改动当时尚未提交；最终绑定使用下列源码 SHA256。没有修改源码、测试、文档、依赖，也没有执行 GPU。

## 最终结果

| 验证 | 结果 | 执行时间 | 收据与原始日志 |
| --- | --- | --- | --- |
| 完整 pathtrace 库 CPU/Naga | 245 passed / 0 failed / 19 ignored；252 filtered out | runner 27.61 秒；测试主体 23.36 秒 | `e4-final-cpu.json` / `e4-final-cpu.log` |
| feature-off 库及 examples 编译 | exit 0 | 0.22 秒 | `e4-final-feature-off.json` / `e4-final-feature-off.log` |
| wasm32 pathtrace 共享库编译 | exit 0 | 1.66 秒 | `e4-final-wasm.json` / `e4-final-wasm.log` |

收据及日志均位于本报告所在目录。最终 CPU 门包含两个 ABI 的 source clone Naga 验证，以及四项 `shadow_endpoint_diagnostic` CPU 门。19 项 ignored 没有执行，不计为 GPU 通过。

执行命令：

```sh
cargo test --locked --offline -p render --features pathtrace --lib pathtrace:: -- --test-threads=1
cargo check --locked --offline -p render --no-default-features --lib --examples
env CARGO_TARGET_DIR=/Volumes/App/codex/Cell-raytrace-wasm-target cargo check --locked --offline -p render --features pathtrace --target wasm32-unknown-unknown --lib
```

均通过任务 `run.py` 执行并生成收据。Native Cargo 缓存使用 `/Volumes/App/codex/cell/build-cache`；wasm 子命令显式覆盖为 `/Volumes/App/codex/Cell-raytrace-wasm-target`。wasm 收据 `target` 字段记录 runner 默认环境，实际缓存应以其中 `command` 的显式 `env` 为准。

## 最终源码绑定

三个最终门执行前后，以下生产源码 SHA256 一致：

```text
trace.wgsl
f57dca61945d577c5efe40ac37c22207d05efa3391ad6550afa5dfaf07b7fdce

solid_integrate.wgsl
6c465fe1aefec87e95eb86b3ace984237e07dff5b6c544562f80a71e89412ea9
```

静态复核未发现阻断：有限连接保存实际端点和偏移起点；local ray q 仿射保留 low part；有限 primitive 使用严格端点参数，world t 映射继续提供距离；AABB 下包络仅用于遍历排序；closed zero、邻接和 SSS crossing 使用对应 q 方向；精确 selected primitive 排除与 sibling 候选资格保持；NONE、primary、continuation、无限光入口及 storage ABI 边界保持。

## 首轮与最终验证的区别

canonical alias 修复前的首轮 CPU/Naga 确实通过，但随后独立实际 Metal 编译暴露匿名 array 与 named `ShadowQPoint` 生成的 MSL wrapper 类型不兼容。生产负责人统一 Ray 字段、factory、helper 参数与返回的 canonical 类型后重新冻结，本报告的三个最终门均在该修复后的源码上执行。首轮结果作为历史记录保留，不能当作 Metal 已通过的依据。

## 验证范围

本报告证明最终冻结源码的 CPU、Naga 与两项编译门。实际 GPU、严格近端挡板、seed88、radiometry、Native 运行及视觉验收由另一位独立 QA 执行并单独归档，本代理没有将其结果计入自己的测试数量。wasm 编译不代表 Web 应用实际运行；q 运算扩展精度，也不构成任意实数或指数范围的精确性证明。本次按授权只补报告，没有重跑测试或扩大验证范围。
