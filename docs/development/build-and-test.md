# 构建与验证

从仓库根目录运行。工具链以 [rust-toolchain.toml](../../rust-toolchain.toml) 为准，依赖以 [Cargo.lock](../../Cargo.lock) 为准；不要为了跑检查顺带升级。先完成 Git LFS checkout，再做环境检查：

```sh
python3 scripts/check_environment.py
```

## 验证矩阵

| 改动 | 证据与建议入口 |
| --- | --- |
| 仅文档 | `python3 scripts/check_docs.py`、`git diff --check`。前者检查 workspace README、相对链接、Mermaid 围栏和生成的设计资源；不检查网页可用性、Markdown 锚点或业务正确性。 |
| Rust 与依赖边界 | `cargo fmt --all -- --check`；受影响包跑 `cargo test --locked -p <crate>`；依赖改动跑 `python3 scripts/workspace_dependencies.py --check`。 |
| 蓝图 | 按改动覆盖 `blueprint_definition`、`blueprint_compiler`、`blueprint`、`blueprint_program_codec`、`blueprint_editor_frontend`；涉及作者行为另验命令、保存重开和撤销。 |
| 项目与存储 | `cargo test --locked -p db -p cell_storage -p cell_project`；另外覆盖相应 Host、平台和恢复用例。Accepted、RecoverySynced 与 Saved 分开核对。 |
| Web 共享层 | `cargo check --locked -p cell_storage -p cell_project -p cell_editor --target wasm32-unknown-unknown`。真实 IndexedDB 与 WebGPU 行为要用 CI 配置中的浏览器测试另验。 |
| 交互、视觉、GPU | 运行 [实际应用](desktop-and-web.md)，走用户入口并记平台、构建配置、动作和结果；编译或无窗口测试不能证明画面与操作正确。 |

[工作流](../../.github/workflows/rust.yml)给出 CI 的完整环境和目标，不把历史验收当做本次结果。
Python 工具变更可用 `python3 -m unittest discover -s scripts -p 'test_*.py' -v`。
讨论性能或排障时见[现场证据](debugging-and-performance.md)。
