# 构建与测试

所有命令默认从工作区根目录执行；使用仓库 rust-toolchain.toml 和已跟踪 Cargo.lock。
浏览器 runner 版本由 `python3 scripts/wasm_runner_version.py` 读取，检查时增加 `--check`。
锁定依赖的公告与处置见[依赖安全检查](dependency-security.md)。

## 基线检查

```bash
cargo fmt --all -- --check
cargo test --locked --workspace --all-targets
git diff --check
```

## 聚焦检查

只修改单个 crate 时，优先运行对应包测试：

```bash
cargo test --locked -p math
cargo test --locked -p input
cargo test --locked -p editor -p cell_blueprint
```

严格 Clippy 应针对本次作用域执行；不要把未清理的历史建议误报为本次已经达到
全工作区零警告。

## Web 检查

已安装目标后运行：

```bash
cargo check --locked -p cell_blueprint --target wasm32-unknown-unknown
```

具体应用可能还需要 Trunk。参见[桌面与 Web](desktop-and-web.md)。

当前改进与验证入口见[系统改进计划](system-improvement-plan.md)和[验证矩阵](validation-matrix.md)。
历史 ProjectSession 实施计划用于追溯，不再作为新任务的停止规则。

## 结果报告

交付时分开列出：

1. 格式和静态检查；
2. 自动化测试；
3. 原生或 Web 编译；
4. GUI/浏览器实际运行；
5. 尚未执行或被环境阻止的验证。
