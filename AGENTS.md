# Cell 项目指引

## 作用范围

这些说明适用于整个工作区。将详细的设计知识保存在仓库文档中，本文件仅限于应适用于每个任务的规则。

## 在修改代码之前

- 运行 `git status --short` 并保留现有的用户更改，包括未跟踪的文件。
- 阅读根目录的 `README.md`，然后参考最近的模块 `README.md` 和相关的 `docs/` 链接以了解要更改的区域。
- 将 `Cargo.toml` 和源代码视为当前 API 和依赖版本的权威。文档不得声称计划中的行为已被实现。
- 对于崩溃，在修改看起来可能导致 panic 的位置之前，应先获取堆栈跟踪、日志、转储或可复现的用例。

## 架构边界

- `math` 和 `core` 是基础 crates，不能依赖 UI、渲染或应用程序。
- `cell_id` 是最低层 ID 基础 crate，不依赖其它 Cell crate；持久化业务对象使用其
  类型化 ID，运行时密集对象仍可使用紧凑 Handle。
- `cell_permission` 是独立权限基础 crate，只允许依赖 `cell_id`；`core`、`db` 和需要
  授权判定的领域模块可以依赖它。权限内核不得包含
  Blueprint、场景、文档存储、登录、网络或 UI 语义。
- `cell_storage` 只负责跨平台字节存储与虚拟路径；资源、版本、权限和领域格式属于
  `db` 或更高层。桌面、内存、只读包和 IndexedDB Web 后端共享异步契约。
- `eui` UI的基础库，所有的 ui 组件都封装在此，其他的项目ui 界面都已此为基础
- `blueprint` 负责运行时图的语义；`editor` 可以依赖 `blueprint`，但绝不应反向依赖。
- `app/*` 包是组合根。正式的 crates 不应依赖 `app/*` ，`arena/*`,`examples/*`。
- `arena/*` 包含实验和验证程序。在将实验行为用于生产路径之前，应将成熟的行为提升为正式 crate。
- `examples/*` 包含整个项目的测试，有测试，还有使用向导的作用。
- 将编辑器状态、运行时执行、渲染形状和平台事件循环放在不同的模块中。
- 保持桌面和 `wasm32` 的兼容性，除非任务明确缩小了适用范围。

## 依赖项

- 在根目录的 `[workspace.dependencies]` 表中声明共享的第三方版本。
- 子 crate 使用 `{ workspace = true }` 继承共享依赖，并仅在本地保留 crate 特有的特性。
- 记录可选的内部依赖以及启用每条依赖边的特性（feature）。
- 不要仅为共享一个小类型而引入新的跨 crate 依赖；应先考虑使用专用的基础类型或应用层适配器。

## 验证

- 仅文档变更：运行 `python3 scripts/check_docs.py` 和 `git diff --check`。
- 针对性 Rust 变更：运行 `cargo fmt --all -- --check` 和受影响包的测试。
- 跨 crate 更改：在可行时运行 `cargo test --workspace --all-targets`。
- Web 更改：还需运行相关的 `wasm32-unknown-unknown` 检查。
- GUI 行为不能仅通过编译来验证；当期望结果是视觉或交互相关时，需要运行并检查相关的应用程序。
- 将编译、自动化测试、运行时检查和生成的产物作为独立的声明进行报告。

## 文档

- `README.md` 是导航和快速上手材料，不是变更日志或待办清单。
- `docs/architecture/` 负责跨 crate 的架构；crate 本地的 `docs/` 负责详细的模块设计和使用说明。
- 在 `docs/adr/` 中记录持久的架构决策。将未完成的工作记录在 issue 或 milestone 中，而不是写在权威的架构文档里。
- 优先使用相对链接，每个概念保持单一事实来源（one source of truth），并使用 kebab-case 的文件名。
- 当公共行为、命令、边界或支持的平台发生变化时，请在同一次变更中更新文档。
``` ````
