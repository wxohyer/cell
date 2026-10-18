# E5 世界坐标一致的有限阴影：独立 CPU 与共享编译报告

本报告绑定生产负责人宣布冻结的 world-forward 实现。验证时分支为 `codex/pathtrace-audit-fixes`，HEAD 为 `7e7d795cd49e97ce897fc60388110d9d5ece2456`，world-forward 生产修改当时尚未提交；以下源码 SHA256 是本次验证的身份依据。验证代理没有修改源码、测试、文档或依赖，没有执行 GPU。

## 最终验证结果

| 门 | 实际结果 | runner 时间 | 收据 / 原始日志 |
| --- | --- | --- | --- |
| 完整 pathtrace 库 CPU/Naga | 246 passed / 0 failed / 20 ignored；252 filtered out | 24.53 秒；测试主体 24.33 秒 | `e5-cpu.json` / `e5-cpu.log` |
| feature-off 库与 examples 编译 | exit 0 | 0.30 秒 | `e5-feature-off.json` / `e5-feature-off.log` |
| wasm32 pathtrace 库编译 | exit 0 | 1.98 秒 | `e5-wasm.json` / `e5-wasm.log` |

收据和日志位于本报告所在任务目录。新增 `ordinary_rotated_shared_endpoint_actual_preparation_and_probe_validate_without_gpu` 已实际执行并通过，包含实际 PreparedScene 准备、独立 f64 资格和双 ABI probe Naga 验证。20 项 ignored 没有执行，不计为 GPU 通过。

```sh
cargo test --locked --offline -p render --features pathtrace --lib pathtrace:: -- --test-threads=1
cargo check --locked --offline -p render --no-default-features --lib --examples
env CARGO_TARGET_DIR=/Volumes/App/codex/Cell-raytrace-wasm-target cargo check --locked --offline -p render --features pathtrace --target wasm32-unknown-unknown --lib
```

命令经任务 `run.py` 以新 label 执行并生成日志收据。Native Cargo 缓存为 `/Volumes/App/codex/cell/build-cache`。wasm 子命令显式覆盖缓存为 `/Volumes/App/codex/Cell-raytrace-wasm-target`；收据 `target` 字段仍是 runner 默认环境，应以 `command` 的显式 `env` 判断实际 wasm 缓存。

## 冻结源码身份

验证前后两个生产源码 SHA256 完全一致：

```text
render/src/pathtrace/shaders/trace.wgsl
1a9bc6b262d24d27f5a0b3bf39ac9fc2062779b384cb6f1b45c8c84dfe1839e1

render/src/pathtrace/shaders/solid_integrate.wgsl
35034780536dc2ca33000dd0debc1852e88d969b7587195e098d19ba86fced8e
```

## 只读语义复核

- 有限 ray 的两个 q 端点保持世界坐标；进入 BLAS 后设置该实例的 packed forward rows，不再将两端点乘近似 inverse。TLAS/default ray 的 forward 为 identity。
- primitive 和 crossing/adjacency 使用同一 forward 世界几何。镜像实例依据 `header.z` 同时翻 plane numerator/denominator，保持原局部 cull/outward/entering 约定；adjacent crossing sign 同步翻转。该翻转不改变 tau 比值。
- BLAS box 按 forward 系数符号选择局部 min/max，逐个乘加利用 q residual 形成向外的 f32 包络。此包络与 world-near 下包络只用于 broadphase 和遍历排序，不扩大 primitive，不缩短 endpoint 或 maximum。
- primitive 继续在 q 中检查严格上端点 tau<1，零距离只按既有 qualified Solid mesh 边界合同允许；返回 world t=tau*worldDistance。rectangle 的 world 查询沿 identity rows 进入相同有限段逻辑。
- SSS boundary reconnect 保持同一个实际 LightSample endpoint；有限 crossing 使用相同世界几何与镜像约定。NONE、primary、continuation、无限光保持原入口。没有改变 proposal、原采样点表达式、BRDF/phase/PDF/MIS 或 storage ABI。

上述静态复核未发现新的阻断。世界 forward q 几何与实际 rounded sample endpoint 的数值关系仍须由实际 GPU 反例和近端挡板门检验，不能仅由 CPU/Naga 通过授予任意变换的完备几何正确性。

## 范围与交付限制

本报告仅证明列出的 CPU/Naga、feature-off 和 wasm 编译门。实际旋转/平移反例、1 ULP 挡板、Metal 执行、Native 新包与最终共享运输由主代理及独立 GPU/Native QA 分别归档，不计入本代理结果。wasm 编译不代表 Web 应用实际运行。本次按授权补报告，没有重跑测试、修改生产或扩大验证范围。E4 的独立报告继续保留为其版本历史，不能替代 E5 源码身份。
