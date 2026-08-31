# 构建与测试

所有命令默认从工作区根目录执行。

## 基线检查

```bash
cargo fmt --all -- --check
cargo test --workspace --all-targets
git diff --check
```

## 聚焦检查

只修改单个 crate 时，优先运行对应包测试：

```bash
cargo test -p math
cargo test -p input
cargo test -p editor -p cell_blueprint
```

严格 Clippy 应针对本次作用域执行；不要把未清理的历史建议误报为本次已经达到
全工作区零警告。

## Web 检查

已安装目标后运行：

```bash
cargo check -p cell_blueprint --target wasm32-unknown-unknown
```

具体应用可能还需要 Trunk。参见[桌面与 Web](desktop-and-web.md)。

项目会话、单一 Explorer、统一事务和三个编辑器接入的阶段性命令、Stop Gate 与运行验收见
[项目会话与 Explorer 实施计划](project-session-explorer-implementation-plan.md)。该计划要求每个
里程碑独立测试、实际运行和提交，不能直接跳到统一应用。

## 结果报告

交付时分开列出：

1. 格式和静态检查；
2. 自动化测试；
3. 原生或 Web 编译；
4. GUI/浏览器实际运行；
5. 尚未执行或被环境阻止的验证。
