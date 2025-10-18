# Arena 目录说明

`arena` 充当实验性功能与原型的集合地，用于验证渲染、输入、素材生成等方案，成熟后会再并入主应用。为了方便快速定位资料，本目录下的文档按照“概览 → 子项目 → 深入设计”的层级整理，并统一以 Markdown 命名。

## 快速上手

| 子项目 | 作用 | 运行命令 | 主要文档 |
| --- | --- | --- | --- |
| `console` | 纯终端版调试控制台，验证命令系统与日志/历史能力。 | `cargo run -p console` | [README](console/README.md) · [设计稿](console/doc/design.md) |
| `render_playground` | 基于 `wgpu`/`winit` 的交互式渲染沙盒，用于测试模型加载、相机控制与 UI。 | `cargo run -p render_playground` | [README](render_playground/README.md) |
| `sdf` | 使用 `wgpu` shader 绘制动态 SDF 图形的实验，探索着色器与时间驱动效果。 | `cargo run -p sdf` | [README](sdf/README.md) |
| `altas` | UI 素材批量生成工具，输出渐变与 SDF 纹理，并包含纹理图集方案。 | `cargo run -p altas` | [README](altas/README.md) · [图集设计](altas/doc/texture_atlas.md) |
| `render_demo` | 渲染模块的最小示例工程，目前仅保留 `Hello, world!` 模板。 | `cargo run -p render_demo` | — |

> 提示：所有命令均在仓库根目录执行。首次运行 `wgpu`/`winit` 项目时需要有效的图形环境；若在无图形环境的 Linux 服务器上运行，可关注 `render_playground` 和 `sdf` 中的环境变量检查与降级逻辑。

## 文档结构约定

- 统一使用小写 `.md` 作为 Markdown 后缀，方便跨平台 Git diff。
- 子项目内的 `README.md` 面向使用者，介绍目标、功能点与启动方式；更深入的设计说明放在 `doc/` 子目录。
- 若实验代码仅是占位（例如 `render_demo`），保持 README 精简，后续迭代时再补全设计文档。

## 后续维护建议

1. 新增实验项目时，按照上表样式补充一行，并创建对应 README。
2. 当实验毕业进入主工程，可在本表中标注迁移状态，或保留跳转链接指向正式模块的文档。
3. 若多个实验共享基础能力（输入、图集、渲染框架等），可在 `doc/` 下新增专题文档，并在各子项目 README 中交叉引用。
